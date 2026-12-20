// SPDX-License-Identifier: MIT OR Apache-2.0

//! A full 16×256×16 chunk column.

use crate::block::BlockState;
use crate::error::WorldError;
use crate::light::LightLevel;
use crate::pos::ChunkPos;
use crate::section::{Section, BLOCKS_PER_SECTION, LIGHT_BYTES, SECTION_SIZE};

/// Sections in a 1.8 chunk column (256 blocks / 16).
pub const SECTION_COUNT: usize = 16;
/// World height in blocks (1.8).
pub const WORLD_HEIGHT: usize = 256;
/// Biome bytes per column.
const BIOME_COUNT: usize = 256;

/// One chunk column payload in the 1.8 layout, as the server sends it.
///
/// The layout, for each section of `primary_bit_mask` in ascending order: the
/// 4096 little-endian block states of every section, then their block-light
/// nibbles, then their sky-light nibbles when the dimension has a sky, then the
/// 256 biome bytes when `ground_up` is set. Source: docs/sources.md,
/// "M2 / Chunk Data 0x21".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkPayload<'a> {
    /// The sections present in `data`, bit `n` for section `n`.
    pub primary_bit_mask: u16,
    /// Whether the payload replaces the whole column (and carries biomes).
    pub ground_up: bool,
    /// The raw payload bytes.
    pub data: &'a [u8],
}

impl ChunkPayload<'_> {
    /// Checks that `data` holds at least the length the mask and flags
    /// announce; bytes after it are ignored, as MCP `Chunk.fillChunk` reads
    /// only what the mask names.
    ///
    /// # Errors
    /// [`WorldError::ChunkPayloadLength`] when `data` is shorter.
    pub fn check_len(&self, has_sky_light: bool) -> Result<(), WorldError> {
        check_payload_len(
            self.primary_bit_mask,
            self.ground_up,
            has_sky_light,
            self.data.len(),
        )
    }
}

/// Byte length of a 1.8 chunk payload for a section mask and its flags.
///
/// ```
/// use umicraft_world::chunk::payload_len;
///
/// // One section with both light arrays, plus the biomes.
/// assert_eq!(payload_len(0b1, true, true), 12_544);
/// ```
#[must_use]
pub const fn payload_len(primary_bit_mask: u16, has_sky_light: bool, ground_up: bool) -> usize {
    let sky = if has_sky_light { LIGHT_BYTES } else { 0 };
    let per_section = BLOCKS_PER_SECTION * 2 + LIGHT_BYTES + sky;
    let biomes = if ground_up { BIOME_COUNT } else { 0 };
    primary_bit_mask.count_ones() as usize * per_section + biomes
}

fn check_payload_len(
    primary_bit_mask: u16,
    ground_up: bool,
    has_sky_light: bool,
    actual: usize,
) -> Result<(), WorldError> {
    let expected = payload_len(primary_bit_mask, has_sky_light, ground_up);
    if actual >= expected {
        Ok(())
    } else {
        Err(WorldError::ChunkPayloadLength {
            expected,
            actual,
            primary_bit_mask,
            sky_light: has_sky_light,
            ground_up,
        })
    }
}

/// One chunk column: up to 16 sections plus the 256-biome array.
#[derive(Debug, Clone)]
pub struct ChunkColumn {
    pos: ChunkPos,
    sections: [Option<Section>; SECTION_COUNT],
    biomes: [u8; BIOME_COUNT],
}

impl ChunkColumn {
    /// Creates an empty (all-air) column.
    #[must_use]
    pub fn new(pos: ChunkPos) -> Self {
        Self {
            pos,
            sections: std::array::from_fn(|_| None),
            biomes: [0; BIOME_COUNT],
        }
    }

    /// Chunk column coordinates.
    #[must_use]
    pub const fn pos(&self) -> ChunkPos {
        self.pos
    }

    /// Raw 256-byte biome array (index `z << 4 | x`).
    #[must_use]
    pub const fn biomes(&self) -> &[u8; BIOME_COUNT] {
        &self.biomes
    }

    /// Writes one biome id at column-local coordinates.
    ///
    /// Out-of-range X/Z coordinates are ignored, matching [`set_block`].
    /// The biome only affects the terrain tint; no light or geometry changes.
    ///
    /// [`set_block`]: Self::set_block
    pub fn set_biome(&mut self, x: usize, z: usize, id: u8) {
        if x >= SECTION_SIZE || z >= SECTION_SIZE {
            return;
        }
        self.biomes[z << 4 | x] = id;
    }

    /// Fills all 256 biome cells with `id`.
    ///
    /// The synthetic demo and tests use this to give a whole column a single
    /// biome; real servers always send the full array in a ground-up chunk.
    pub fn fill_biomes(&mut self, id: u8) {
        self.biomes.fill(id);
    }

    /// Section at a Y index (`0..16`), or `None` when the server did not send
    /// it (an all-air section).
    #[must_use]
    pub fn section(&self, index: usize) -> Option<&Section> {
        self.sections.get(index).and_then(Option::as_ref)
    }

    /// Block at column-local coordinates; out-of-range reads air.
    #[must_use]
    #[inline]
    pub fn block(&self, x: usize, y: usize, z: usize) -> BlockState {
        if x >= SECTION_SIZE || z >= SECTION_SIZE || y >= WORLD_HEIGHT {
            return BlockState::AIR;
        }
        self.sections[y / SECTION_SIZE]
            .as_ref()
            .map_or(BlockState::AIR, |section| {
                section.block(x, y % SECTION_SIZE, z)
            })
    }

    /// Combined light at column-local coordinates.
    ///
    /// A section the server did not send is all air. Vanilla treats that as
    /// full sky light above the terrain, which is also the safe default for
    /// columns whose empty sections were elided. A present section without a
    /// sky array reports zero sky light (the Nether/End case).
    #[must_use]
    #[inline]
    pub fn light(&self, x: usize, y: usize, z: usize) -> LightLevel {
        if x >= SECTION_SIZE || z >= SECTION_SIZE || y >= WORLD_HEIGHT {
            return LightLevel::DARK;
        }
        self.sections[y / SECTION_SIZE]
            .as_ref()
            .map_or(LightLevel::FULL_SKY, |section| {
                LightLevel::new(
                    section.block_light(x, y % SECTION_SIZE, z),
                    section.sky_light(x, y % SECTION_SIZE, z).unwrap_or(0),
                )
            })
    }

    /// Materialises the section holding height `y` as air under open sky when
    /// the server elided it.
    ///
    /// A missing section reads as full sky light, so a light or block write
    /// into one must first give it real nibbles at that value; otherwise the
    /// untouched rest of the section would turn black. A no-op for a present
    /// section or an out-of-range `y`.
    pub(crate) fn ensure_open_sky_section(&mut self, y: usize) {
        if let Some(slot) = self.sections.get_mut(y / SECTION_SIZE) {
            slot.get_or_insert_with(Section::open_sky);
        }
    }

    /// Writes block light at column-local coordinates.
    ///
    /// Out-of-range coordinates are ignored. Values above 15 are clamped.
    pub fn set_block_light(&mut self, x: usize, y: usize, z: usize, level: u8) {
        if x >= SECTION_SIZE || z >= SECTION_SIZE || y >= WORLD_HEIGHT {
            return;
        }
        let section = self.sections[y / SECTION_SIZE].get_or_insert_with(Section::empty);
        section.set_block_light(x, y % SECTION_SIZE, z, level);
    }

    /// Writes sky light at column-local coordinates.
    ///
    /// Out-of-range coordinates are ignored. Values above 15 are clamped.
    /// A section created by this method starts with no blocks.
    pub fn set_sky_light(&mut self, x: usize, y: usize, z: usize, level: u8) {
        if x >= SECTION_SIZE || z >= SECTION_SIZE || y >= WORLD_HEIGHT {
            return;
        }
        let section = self.sections[y / SECTION_SIZE].get_or_insert_with(Section::empty);
        section.set_sky_light(x, y % SECTION_SIZE, z, level);
    }

    /// Writes a block at column-local coordinates.
    ///
    /// Returns `true` when the state changed. Out-of-range Y or X/Z coordinates
    /// are ignored.
    pub fn set_block(&mut self, x: usize, y: usize, z: usize, state: BlockState) -> bool {
        if x >= SECTION_SIZE || z >= SECTION_SIZE || y >= WORLD_HEIGHT {
            return false;
        }
        let section_index = y / SECTION_SIZE;
        let section = self.sections[section_index].get_or_insert_with(Section::empty);
        let changed = section.set_block(x, y % SECTION_SIZE, z, state);
        if changed && section.is_empty() && !section.has_light() {
            // Air-only sections are not sent by the server either; dropping
            // them keeps memory proportional to visible geometry. A section
            // that still carries light is retained: M6 writes light into air
            // sections for the cave scene, and a block update must not erase
            // it (ADR-0008 §1).
            self.sections[section_index] = None;
        }
        changed
    }

    /// Applies one `Chunk Data` / `Map Chunk Bulk` payload.
    ///
    /// `has_sky_light` comes from the packet (bulk) or the Join Game
    /// dimension (single chunk). `ground_up` payloads replace the whole
    /// column, including the biome array; partial payloads update only the
    /// sections present in `primary_bit_mask`.
    ///
    /// # Errors
    /// [`WorldError::ChunkPayloadLength`] when `data` is shorter than the
    /// layout derived from the mask and flags (trailing bytes are ignored).
    /// The column is not modified in that case.
    pub fn apply_payload(
        &mut self,
        primary_bit_mask: u16,
        ground_up: bool,
        has_sky_light: bool,
        data: &[u8],
    ) -> Result<(), WorldError> {
        check_payload_len(primary_bit_mask, ground_up, has_sky_light, data.len())?;

        let section_indices: Vec<usize> = (0..SECTION_COUNT)
            .filter(|index| primary_bit_mask & (1 << index) != 0)
            .collect();
        let block_len = section_indices.len() * BLOCKS_PER_SECTION * 2;
        let light_len = section_indices.len() * LIGHT_BYTES;
        let sky_len = if has_sky_light { light_len } else { 0 };
        let biome_offset = block_len + light_len + sky_len;

        let blocks = &data[..block_len];
        let block_light = &data[block_len..block_len + light_len];
        let sky_light = if has_sky_light {
            Some(&data[block_len + light_len..biome_offset])
        } else {
            None
        };

        for (position, &section_index) in section_indices.iter().enumerate() {
            let block_start = position * BLOCKS_PER_SECTION * 2;
            let light_start = position * LIGHT_BYTES;
            self.sections[section_index] = Some(Section::from_wire(
                &blocks[block_start..block_start + BLOCKS_PER_SECTION * 2],
                &block_light[light_start..light_start + LIGHT_BYTES],
                sky_light.map(|array| &array[light_start..light_start + LIGHT_BYTES]),
            ));
        }

        if ground_up {
            for (index, section) in self.sections.iter_mut().enumerate() {
                if primary_bit_mask & (1 << index) == 0 {
                    *section = None;
                }
            }
            if let Some(bytes) = data.get(biome_offset..biome_offset + BIOME_COUNT) {
                self.biomes.copy_from_slice(bytes);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_section_payload(fill: u16) -> Vec<u8> {
        let mut data = vec![0u8; BLOCKS_PER_SECTION * 2 + LIGHT_BYTES * 2 + BIOME_COUNT];
        for chunk in data[..BLOCKS_PER_SECTION * 2].chunks_exact_mut(2) {
            chunk.copy_from_slice(&fill.to_le_bytes());
        }
        data[BLOCKS_PER_SECTION * 2 + LIGHT_BYTES] = 0xFF; // sky light all 15
        data[BLOCKS_PER_SECTION * 2 + LIGHT_BYTES * 2..].fill(1);
        data
    }

    #[test]
    fn applies_full_and_partial_payloads() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        column
            .apply_payload(1, true, true, &one_section_payload(0x30))
            .unwrap();
        assert_eq!(column.block(0, 0, 0), BlockState::new(3, 0));
        assert_eq!(column.block(15, 15, 15), BlockState::new(3, 0));
        assert_eq!(column.biomes()[0], 1);
        assert_eq!(column.section(0).unwrap().sky_light(0, 0, 0), Some(15));

        // Partial update with only one section and no biome array.
        let mut partial = vec![0u8; BLOCKS_PER_SECTION * 2 + LIGHT_BYTES * 2];
        partial[..BLOCKS_PER_SECTION * 2].fill(0);
        partial[0] = 0x70; // bedrock at (0,0,0)
        column.apply_payload(1, false, true, &partial).unwrap();
        assert_eq!(column.block(0, 0, 0), BlockState::new(7, 0));
        assert_eq!(column.block(0, 1, 0), BlockState::AIR);
        assert_eq!(column.biomes()[0], 1, "partial updates keep biomes");
        assert_eq!(column.section(0).unwrap().sky_light(0, 0, 0), Some(0));
    }

    #[test]
    fn light_reads_nibbles_and_defaults_elided_sections_to_sky() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        column
            .apply_payload(1, true, true, &one_section_payload(0x30))
            .unwrap();
        assert_eq!(column.light(0, 0, 0), LightLevel { block: 0, sky: 15 });
        column.set_block_light(0, 0, 0, 7);
        column.set_sky_light(0, 0, 0, 3);
        assert_eq!(column.light(0, 0, 0), LightLevel { block: 7, sky: 3 });

        // y=20 is an elided all-air section.
        assert_eq!(column.light(0, 20, 0), LightLevel::FULL_SKY);
        assert_eq!(column.light(16, 0, 0), LightLevel::DARK);
    }

    #[test]
    fn full_update_clears_unlisted_sections() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        column
            .apply_payload(1, true, true, &one_section_payload(0x10))
            .unwrap();
        column.set_block(0, 20, 0, BlockState::new(1, 0));
        assert!(column.section(1).is_some());

        let mut empty = vec![0u8; BIOME_COUNT];
        empty.fill(2);
        column.apply_payload(0, true, true, &empty).unwrap();
        assert!(column.section(0).is_none());
        assert!(column.section(1).is_none());
        assert_eq!(column.biomes()[0], 2);
    }

    #[test]
    fn wrong_payload_length_is_rejected_without_mutation() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        let err = column.apply_payload(1, true, true, &[0; 5]).unwrap_err();
        assert!(matches!(
            err,
            WorldError::ChunkPayloadLength {
                expected: 12_544,
                actual: 5,
                ..
            }
        ));
        assert!(column.section(0).is_none());
    }

    #[test]
    fn trailing_payload_bytes_are_ignored() {
        // Regression: a payload longer than its mask announces was refused,
        // while 1.8.9 reads only what the mask names (`Chunk.fillChunk`).
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        let mut data = vec![3u8; BIOME_COUNT];
        data.extend_from_slice(&[0xFF; 7]);
        column.apply_payload(0, true, true, &data).unwrap();
        assert_eq!(column.biomes()[BIOME_COUNT - 1], 3);
    }

    #[test]
    fn setting_blocks_out_of_range_is_ignored() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        assert!(!column.set_block(0, 256, 0, BlockState::new(1, 0)));
        assert!(!column.set_block(16, 0, 0, BlockState::new(1, 0)));
        assert_eq!(column.block(0, 256, 0), BlockState::AIR);
    }

    #[test]
    fn created_sections_are_dropped_when_they_become_empty() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        assert!(column.set_block(0, 0, 0, BlockState::new(1, 0)));
        assert!(column.section(0).is_some());
        assert!(column.set_block(0, 0, 0, BlockState::AIR));
        assert!(column.section(0).is_none());
    }

    #[test]
    fn light_only_sections_survive_an_air_update() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        assert!(column.set_block(0, 0, 0, BlockState::new(1, 0)));
        column.set_block_light(1, 0, 0, 9);
        column.set_sky_light(0, 0, 0, 7);

        // Removing the last block must not discard the light the M6 cave
        // scene wrote into the section (ADR-0008 §1).
        assert!(column.set_block(0, 0, 0, BlockState::AIR));

        assert!(
            column.section(0).is_some(),
            "the light-only section must be kept"
        );
        assert_eq!(column.light(0, 0, 0), LightLevel::new(0, 7));
        assert_eq!(column.light(1, 0, 0), LightLevel::new(9, 0));
        assert_eq!(column.light(0, 0, 1), LightLevel::DARK);
    }

    #[test]
    fn present_sections_without_sky_read_zero_and_elided_sections_read_daylight() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        assert!(column.set_block(0, 0, 0, BlockState::new(1, 0)));
        assert_eq!(column.light(0, 0, 0), LightLevel::DARK);
        // Section 1 is elided, so its air reads as daylight above the terrain.
        assert_eq!(column.light(0, 20, 0), LightLevel::FULL_SKY);
    }

    #[test]
    fn set_light_creates_a_section_and_ignores_out_of_range() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        column.set_sky_light(0, 0, 0, 7);
        assert!(column.section(0).is_some());
        assert_eq!(column.light(0, 0, 0), LightLevel::new(0, 7));
        column.set_block_light(0, 0, 0, 9);
        assert_eq!(column.light(0, 0, 0), LightLevel::new(9, 7));

        // Out-of-range writes are ignored and never create a section.
        column.set_block_light(0, 256, 0, 15);
        column.set_sky_light(16, 0, 0, 15);
        assert_eq!(column.light(0, 0, 0), LightLevel::new(9, 7));
        assert!(column.section(8).is_none());
    }

    #[test]
    fn biomes_are_written_per_cell_and_out_of_range_is_ignored() {
        let mut column = ChunkColumn::new(ChunkPos::new(0, 0));
        column.fill_biomes(4);
        assert!(column.biomes().iter().all(|&id| id == 4));

        column.set_biome(15, 4, 21);
        assert_eq!(column.biomes()[(4 << 4) | 15], 21);
        column.set_biome(3, 9, 6);
        assert_eq!(column.biomes()[(9 << 4) | 3], 6);

        column.set_biome(16, 0, 9);
        column.set_biome(0, 16, 9);
        assert!(column.biomes().iter().all(|&id| id != 9));
    }
}
