// SPDX-License-Identifier: MIT OR Apache-2.0

//! The terrain drawn with one indirect multi-draw per arena page and list
//! (perf 3, P3-2c, ADR-0104).
//!
//! wgpu validates and encodes each draw call in `CommandEncoder::finish`: with
//! 6 300 terrain draws a frame at render distance 32, that was the largest
//! part of the render thread's CPU. Here every visible run becomes a
//! [`IndirectArgs`] in one buffer, written when the visible lists change, and
//! a list (solid, cutout, translucent) is drawn with one
//! `multi_draw_indexed_indirect` per page.
//!
//! The opaque lists are grouped by page, near to far within a page. The
//! translucent list must keep its far-to-near order, so it is cut into a new
//! batch wherever the page changes; the near chunks load first and fill the
//! first page, so that happens a few times only.

use bytemuck::{Pod, Zeroable};

/// The environment variable that turns the terrain multi-draw off with `0`,
/// for a driver that draws it wrong; the terrain then uses one draw per run.
pub(crate) const MULTI_DRAW_VAR: &str = "UMICRAFT_MULTI_DRAW";

/// Whether a value of [`MULTI_DRAW_VAR`] leaves the multi-draw on.
fn multi_draw_from_setting(value: Option<&str>) -> bool {
    value.is_none_or(|value| value.trim() != "0")
}

/// Whether the environment leaves the terrain multi-draw on (the default).
pub(super) fn multi_draw_from_env() -> bool {
    multi_draw_from_setting(std::env::var(MULTI_DRAW_VAR).ok().as_deref())
}

use super::terrain::ChunkRuns;
use crate::arena::ArenaRange;

/// The draw lists, in the order of [`IndirectDraws::batches`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum List {
    Solid = 0,
    Cutout = 1,
    Translucent = 2,
}

/// One draw as the GPU reads it (`DrawIndexedIndirectArgs`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Pod, Zeroable)]
pub(super) struct IndirectArgs {
    index_count: u32,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
}

/// Bytes of one [`IndirectArgs`].
const ARGS_BYTES: u64 = std::mem::size_of::<IndirectArgs>() as u64;

/// One multi-draw: `count` arguments from `first`, all in `page`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Batch {
    pub(super) page: u32,
    first: u32,
    pub(super) count: u32,
}

/// The arguments of the visible runs and how they are batched.
#[derive(Default)]
pub(super) struct IndirectDraws {
    args: Vec<IndirectArgs>,
    batches: [Vec<Batch>; 3],
    /// Draws of one list waiting to be grouped by page.
    pending: Vec<(u32, IndirectArgs)>,
    /// Where each page's draws start while a list is grouped.
    page_starts: Vec<u32>,
    buffer: Option<wgpu::Buffer>,
    /// The arguments changed since they were last written.
    dirty: bool,
}

impl IndirectDraws {
    /// Forgets the arguments of the last visible lists.
    pub(super) fn clear(&mut self) {
        self.args.clear();
        self.batches.iter_mut().for_each(Vec::clear);
        self.dirty = true;
    }

    /// Adds the runs of one chunk pass at `range` to `list`, in order.
    pub(super) fn push(&mut self, range: ArenaRange, runs: &ChunkRuns) {
        for indices in runs.as_slice() {
            let args = IndirectArgs {
                index_count: indices.end - indices.start,
                instance_count: 1,
                first_index: indices.start,
                base_vertex: range.first as i32,
                first_instance: 0,
            };
            self.pending.push((range.page, args));
        }
    }

    /// Closes `list`: its pending draws become batches, grouped by page for
    /// the opaque lists, cut at each page change for the translucent one.
    pub(super) fn finish(&mut self, list: List) {
        let batches = &mut self.batches[list as usize];
        let mut add = |page: u32, args: IndirectArgs, args_list: &mut Vec<IndirectArgs>| {
            let index = args_list.len() as u32;
            args_list.push(args);
            match batches.last_mut() {
                Some(batch) if batch.page == page && batch.first + batch.count == index => {
                    batch.count += 1;
                }
                _ => batches.push(Batch {
                    page,
                    first: index,
                    count: 1,
                }),
            }
        };
        if list == List::Translucent {
            for &(page, args) in &self.pending {
                add(page, args, &mut self.args);
            }
        } else {
            // A counting sort by page: one pass to count, one to place.
            let pages = self
                .pending
                .iter()
                .map(|&(page, _)| page as usize + 1)
                .max();
            self.page_starts.clear();
            self.page_starts.resize(pages.unwrap_or(0) + 1, 0);
            for &(page, _) in &self.pending {
                self.page_starts[page as usize + 1] += 1;
            }
            for page in 1..self.page_starts.len() {
                self.page_starts[page] += self.page_starts[page - 1];
            }
            let base = self.args.len();
            self.args
                .resize(base + self.pending.len(), IndirectArgs::zeroed());
            for page in 0..self.page_starts.len() - 1 {
                let (start, end) = (self.page_starts[page], self.page_starts[page + 1]);
                if end > start {
                    batches.push(Batch {
                        page: page as u32,
                        first: (base + start as usize) as u32,
                        count: end - start,
                    });
                }
            }
            for &(page, args) in &self.pending {
                let slot = &mut self.page_starts[page as usize];
                self.args[base + *slot as usize] = args;
                *slot += 1;
            }
        }
        self.pending.clear();
    }

    /// The batches of `list`.
    pub(super) fn batches(&self, list: List) -> &[Batch] {
        &self.batches[list as usize]
    }

    /// Writes the arguments when they changed, growing the buffer as needed.
    pub(super) fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if !self.dirty || self.args.is_empty() {
            return;
        }
        let bytes = self.args.len() as u64 * ARGS_BYTES;
        if self
            .buffer
            .as_ref()
            .is_none_or(|buffer| buffer.size() < bytes)
        {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("terrain indirect draws"),
                size: bytes.next_power_of_two(),
                usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = &self.buffer {
            queue.write_buffer(buffer, 0, bytemuck::cast_slice(&self.args));
            self.dirty = false;
        }
    }

    /// Issues `batch` on `pass`, whose page is bound by the caller.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, batch: Batch) {
        if let Some(buffer) = &self.buffer {
            pass.multi_draw_indexed_indirect(
                buffer,
                u64::from(batch.first) * ARGS_BYTES,
                batch.count,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(ranges: &[(u32, u32)]) -> ChunkRuns {
        let mut runs = ChunkRuns::empty();
        for &(start, end) in ranges {
            runs.push(start..end);
        }
        runs
    }

    fn range(page: u32, first: u32) -> ArenaRange {
        ArenaRange::for_test(page, first)
    }

    #[test]
    fn only_zero_turns_the_multi_draw_off() {
        assert!(multi_draw_from_setting(None));
        assert!(multi_draw_from_setting(Some("1")));
        assert!(!multi_draw_from_setting(Some(" 0 ")));
    }

    #[test]
    fn opaque_draws_are_grouped_by_page_in_order() {
        let mut draws = IndirectDraws::default();
        draws.push(range(1, 0), &runs(&[(0, 6)]));
        draws.push(range(0, 256), &runs(&[(0, 12), (18, 24)]));
        draws.push(range(1, 512), &runs(&[(6, 12)]));
        draws.finish(List::Solid);
        let batches = draws.batches(List::Solid);
        assert_eq!(batches.len(), 2, "{batches:?}");
        assert_eq!((batches[0].page, batches[0].count), (0, 2));
        assert_eq!((batches[1].page, batches[1].count), (1, 2));
        let bases: Vec<i32> = draws.args.iter().map(|args| args.base_vertex).collect();
        assert_eq!(bases, [256, 256, 0, 512]);
        assert_eq!(draws.args[1].first_index, 18);
        assert_eq!(draws.args[1].index_count, 6);
    }

    #[test]
    fn translucent_draws_keep_their_order_across_pages() {
        let mut draws = IndirectDraws::default();
        for (page, first) in [(1, 0), (1, 256), (0, 0), (1, 512)] {
            draws.push(range(page, first), &runs(&[(0, 6)]));
        }
        draws.finish(List::Translucent);
        let pages: Vec<(u32, u32)> = draws
            .batches(List::Translucent)
            .iter()
            .map(|batch| (batch.page, batch.count))
            .collect();
        assert_eq!(pages, [(1, 2), (0, 1), (1, 1)]);
        let bases: Vec<i32> = draws.args.iter().map(|args| args.base_vertex).collect();
        assert_eq!(bases, [0, 256, 0, 512]);
    }

    #[test]
    fn the_lists_share_one_argument_buffer() {
        let mut draws = IndirectDraws::default();
        draws.push(range(0, 0), &runs(&[(0, 6)]));
        draws.finish(List::Solid);
        draws.push(range(0, 256), &runs(&[(0, 6)]));
        draws.finish(List::Cutout);
        assert_eq!(draws.batches(List::Cutout)[0].first, 1);
        draws.clear();
        assert!(draws.args.is_empty());
        assert!(draws.batches(List::Solid).is_empty());
    }
}
