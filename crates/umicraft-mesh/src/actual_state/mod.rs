// SPDX-License-Identifier: MIT OR Apache-2.0

//! Neighbour-dependent block states (`Block.getActualState`, P7).
//!
//! A wire state is `id << 4 | metadata` and metadata has four bits, so it
//! cannot say that a fence touches its eastern neighbour or that a stair turns
//! a corner. The 1.8 client computes those properties from the surroundings
//! right before it picks the model; this module does the same.
//!
//! One submodule per block family computes [`Overrides`]: the blockstate
//! properties that differ from the metadata-derived key of
//! `umicraft_model::registry`. [`model_for`] merges them into that key and asks
//! [`BlockModelSet::model_by_key`] for the baked model. A block with no
//! override returns `None` and the mesher keeps the plain wire-state lookup, so
//! the common case costs one `match` on the block id.
//!
//! The allocation (one `String` for the merged key) only happens for blocks
//! that really depend on their neighbours.
//!
//! References (ADR-0001): each `Block*.getActualState` and the shared helpers
//! `BlockFence.canConnectTo` / `BlockPane.canPaneConnectToBlock`; see
//! `docs/sources.md`.

mod connect;
mod door;
mod double_plant;
mod fence;
mod gate;
mod pane;
mod redstone;
mod snowy;
mod stairs;
#[cfg(test)]
mod test_support;
mod tripwire;
mod vine;
mod wall;

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use umicraft_model::{definition, BlockModel, BlockModelSet};
use umicraft_world::BlockState;

use crate::BlockSource;

/// Properties of the registry key, by name (`facing` -> `north`).
pub(crate) type Props<'a> = BTreeMap<&'a str, &'a str>;

/// The most properties one block family overrides (a redstone wire has four
/// sides and a power level).
const MAX_OVERRIDES: usize = 5;

/// Blockstate properties computed from the neighbours.
#[derive(Debug, Default, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Overrides {
    items: [(&'static str, &'static str); MAX_OVERRIDES],
    len: usize,
    document: Option<&'static str>,
}

impl Overrides {
    /// Sets `name` to `value`.
    pub(crate) fn set(&mut self, name: &'static str, value: &'static str) {
        debug_assert!(self.len < MAX_OVERRIDES, "too many overridden properties");
        self.items[self.len] = (name, value);
        self.len += 1;
    }

    /// Sets a boolean property.
    pub(crate) fn set_flag(&mut self, name: &'static str, value: bool) {
        self.set(name, if value { "true" } else { "false" });
    }

    /// Takes the model from another blockstate document than the registry's.
    ///
    /// Needed when the document itself encodes the neighbour-dependent part,
    /// like the double plants (one document per species).
    pub(crate) fn set_document(&mut self, document: &'static str) {
        self.document = Some(document);
    }

    /// The overridden `(name, value)` pairs.
    pub(crate) fn as_slice(&self) -> &[(&'static str, &'static str)] {
        &self.items[..self.len]
    }
}

/// The models already found while meshing one chunk, by wire state and
/// neighbour-dependent properties.
///
/// A chunk holds a few kinds of grass, dirt, fences or stairs many times
/// over, and each lookup used to build, sort and parse its key as strings
/// (a dozen allocations for every grass block): with the memo a chunk pays
/// that once per distinct block look.
#[derive(Debug, Default)]
pub(crate) struct ModelMemo<'a> {
    models: HashMap<(BlockState, Overrides), Option<&'a BlockModel>>,
}

/// The baked model of `state` at `position` with its neighbour-dependent
/// properties applied.
///
/// `None` when the block does not depend on its neighbours, or when the
/// computed key names no variant: the caller then falls back to the wire-state
/// model, which is the default look of the block.
pub(crate) fn model_for<'a>(
    models: &'a BlockModelSet,
    source: &dyn BlockSource,
    position: [i32; 3],
    state: BlockState,
) -> Option<&'a BlockModel> {
    model_for_memo(models, &mut ModelMemo::default(), source, position, state)
}

/// [`model_for`] that remembers its answers in `memo`, which must only ever
/// be used with the same `models`.
pub(crate) fn model_for_memo<'a>(
    models: &'a BlockModelSet,
    memo: &mut ModelMemo<'a>,
    source: &dyn BlockSource,
    position: [i32; 3],
    state: BlockState,
) -> Option<&'a BlockModel> {
    let family = family_of(state)?;
    let rule = definition(state.id())?.state(state.metadata())?;
    let context = Context {
        source,
        position,
        state,
        variant: rule.variant,
    };
    let overrides = (family.overrides)(&context)?;
    *memo
        .models
        .entry((state, overrides))
        .or_insert_with_key(|(_, overrides)| {
            let key = merge_key(&parse_key(rule.variant), overrides.as_slice());
            let document = overrides.document.unwrap_or(rule.blockstate);
            models.model_by_key(document, &key)
        })
}

/// The neighbour-dependent properties of `state` at `position`, as
/// `(name, value)` pairs (`north` -> `true`).
///
/// The same computation as [`model_for`], without the model lookup, so the F3
/// screen can print `getActualState` for fences, panes, walls, stairs, redstone
/// and the like. Empty when the block does not depend on its neighbours.
#[must_use]
pub fn properties_for(
    source: &dyn BlockSource,
    position: [i32; 3],
    state: BlockState,
) -> Vec<(&'static str, &'static str)> {
    let Some(family) = family_of(state) else {
        return Vec::new();
    };
    let Some(rule) =
        definition(state.id()).and_then(|definition| definition.state(state.metadata()))
    else {
        return Vec::new();
    };
    let context = Context {
        source,
        position,
        state,
        variant: rule.variant,
    };
    (family.overrides)(&context)
        .map(|overrides| overrides.as_slice().to_vec())
        .unwrap_or_default()
}

/// What a family needs to compute the properties of one block.
pub(crate) struct Context<'a> {
    /// The surroundings.
    pub(crate) source: &'a dyn BlockSource,
    /// World position of the block.
    pub(crate) position: [i32; 3],
    /// The wire state of the block.
    pub(crate) state: BlockState,
    /// The metadata-derived registry key (`facing=north,half=top`).
    pub(crate) variant: &'static str,
}

impl Context<'_> {
    /// The property `name` of the registry key, read without allocating.
    pub(crate) fn base(&self, name: &str) -> Option<&'static str> {
        self.variant
            .split(',')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    }
}

/// One block family: which ids it owns and how it reads the neighbours.
struct Family {
    handles: fn(u16) -> bool,
    overrides: fn(&Context<'_>) -> Option<Overrides>,
}

/// Every family. Adding a block family is one module and one line here.
const FAMILIES: &[Family] = &[
    Family {
        handles: fence::handles,
        overrides: |c| Some(fence::overrides(c.source, c.position, c.state.id())),
    },
    Family {
        handles: pane::handles,
        overrides: |c| Some(pane::overrides(c.source, c.position)),
    },
    Family {
        handles: wall::handles,
        overrides: |c| Some(wall::overrides(c.source, c.position)),
    },
    Family {
        handles: gate::handles,
        overrides: |c| gate::overrides(c.source, c.position, c.base("facing")?),
    },
    Family {
        handles: door::handles,
        overrides: |c| door::overrides(c.source, c.position, c.state),
    },
    Family {
        handles: double_plant::handles,
        overrides: |c| double_plant::overrides(c.source, c.position, c.state),
    },
    Family {
        handles: snowy::handles,
        overrides: |c| snowy::overrides(c.source, c.position, c.state),
    },
    Family {
        handles: stairs::handles,
        overrides: |c| Some(stairs::overrides(c.source, c.position, c.state)),
    },
    Family {
        handles: vine::handles,
        overrides: |c| Some(vine::overrides(c.source, c.position)),
    },
    Family {
        handles: redstone::handles,
        overrides: |c| Some(redstone::overrides(c.source, c.position)),
    },
    Family {
        handles: tripwire::handles,
        overrides: |c| Some(tripwire::overrides(c.source, c.position, c.state)),
    },
];

/// Block ids a wire state can name (12 bits).
const ID_COUNT: u16 = 4096;

/// The family owning `state`, if its look depends on the neighbours.
fn family_of(state: BlockState) -> Option<&'static Family> {
    FAMILIES.get(family_index(state.id())?)
}

/// The index in [`FAMILIES`] of the family owning block `id`.
///
/// Every solid block of a chunk asks, so the answer comes from a table built
/// once instead of eleven `handles` calls.
fn family_index(id: u16) -> Option<usize> {
    static TABLE: OnceLock<Box<[u8]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        (0..ID_COUNT)
            .map(|id| {
                FAMILIES
                    .iter()
                    .position(|family| (family.handles)(id))
                    .map_or(0, |index| index as u8 + 1)
            })
            .collect()
    });
    usize::from(*table.get(usize::from(id))?).checked_sub(1)
}

/// Splits a registry key (`facing=north,half=top`) into its properties.
fn parse_key(key: &str) -> Props<'_> {
    key.split(',')
        .filter_map(|pair| pair.split_once('='))
        .collect()
}

/// Canonical key (properties sorted by name) of `base` with `overrides`
/// applied.
fn merge_key(base: &Props<'_>, overrides: &[(&str, &str)]) -> String {
    let mut merged = base.clone();
    merged.extend(overrides.iter().copied());
    let pairs: Vec<String> = merged
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    pairs.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_replace_the_base_and_the_key_is_sorted() {
        let base = parse_key("south=false,east=false,north=false,west=false");
        let key = merge_key(&base, &[("north", "true"), ("west", "true")]);
        assert_eq!(key, "east=false,north=true,south=false,west=true");
    }

    #[test]
    fn overrides_may_add_a_property_the_base_lacks() {
        let base = parse_key("facing=south,open=false");
        let key = merge_key(&base, &[("in_wall", "true")]);
        assert_eq!(key, "facing=south,in_wall=true,open=false");
    }

    #[test]
    fn properties_for_reports_the_fence_connections() {
        let source = test_support::Grid::default().with([1, 0, 0], 1, 0);
        let properties = properties_for(&source, [0, 0, 0], BlockState::new(85, 0));
        assert!(properties.contains(&("east", "true")));
        assert!(properties.contains(&("west", "false")));
    }

    #[test]
    fn properties_for_is_empty_without_a_family() {
        let source = test_support::Grid::default();
        assert!(properties_for(&source, [0, 0, 0], BlockState::new(1, 0)).is_empty());
    }

    #[test]
    fn the_family_table_agrees_with_every_family_test() {
        for id in 0..ID_COUNT {
            let linear = FAMILIES.iter().position(|family| (family.handles)(id));
            assert_eq!(family_index(id), linear, "block id {id}");
        }
    }

    #[test]
    fn a_block_without_a_family_has_no_override() {
        let models = BlockModelSet::default();
        let source = test_support::Grid::default();
        assert!(model_for(&models, &source, [0, 0, 0], BlockState::new(1, 0)).is_none());
    }
}
