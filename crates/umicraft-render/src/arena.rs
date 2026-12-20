// SPDX-License-Identifier: MIT OR Apache-2.0

//! The vertex arena of the chunk meshes (perf 3, P3-2b, ADR-0104).
//!
//! Every chunk pass used to own a vertex buffer, so a frame bound one buffer
//! and issued one draw per chunk. Here the passes share a few large *pages*:
//! a pass is a range of vertices in a page, and a frame binds each page once
//! and draws every visible range of it with one indirect multi-draw, whose
//! `base_vertex` points at the range. That removes the per-draw cost wgpu
//! pays in `CommandEncoder::finish`, the largest part of the render thread's
//! CPU at high render distance on a machine with a dedicated GPU.
//!
//! Ranges are rounded up to [`GRAIN`] vertices, so freed space is reused
//! without fragmenting into slivers; free ranges merge with their
//! neighbours. Pages are never returned: a world uses its peak.
//!
//! The design follows Horizon's `gfx/arena.rs` documentation
//! (`docs/sources.md`); the code is our own.

use std::ops::Range;

use umicraft_mesh::Vertex;

use crate::chunk_vertex::{pack_chunk_vertices, CHUNK_VERTEX_BYTES};

/// The allocation unit, in vertices.
const GRAIN: u32 = 256;
/// Bytes of one stored vertex: the packed [`crate::chunk_vertex::ChunkVertex`].
const VERTEX_BYTES: u64 = CHUNK_VERTEX_BYTES;

/// A range of vertices in a page of the arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArenaRange {
    /// The page.
    pub(crate) page: u32,
    /// The first vertex, the `base_vertex` of the pass's draws.
    pub(crate) first: u32,
    /// Vertices reserved (a multiple of [`GRAIN`]).
    reserved: u32,
}

#[cfg(test)]
impl ArenaRange {
    /// A range at `first` of `page`, for tests of what draws it.
    pub(crate) fn for_test(page: u32, first: u32) -> Self {
        Self {
            page,
            first,
            reserved: GRAIN,
        }
    }
}

/// First-fit allocation of ranges of one page, with merging frees.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Ranges {
    /// Free ranges, sorted and never touching each other.
    free: Vec<Range<u32>>,
}

impl Ranges {
    fn new(len: u32) -> Self {
        Self {
            free: vec![Range { start: 0, end: len }],
        }
    }

    /// The start of the first free range that holds `len`, now taken.
    fn take(&mut self, len: u32) -> Option<u32> {
        let index = self
            .free
            .iter()
            .position(|range| range.len() >= len as usize)?;
        let range = &mut self.free[index];
        let start = range.start;
        range.start += len;
        if range.start == range.end {
            self.free.remove(index);
        }
        Some(start)
    }

    /// Gives `range` back, merged with the free ranges it touches.
    fn give(&mut self, range: Range<u32>) {
        let index = self.free.partition_point(|free| free.start < range.start);
        let joins_before = index > 0 && self.free[index - 1].end == range.start;
        let joins_after = index < self.free.len() && self.free[index].start == range.end;
        match (joins_before, joins_after) {
            (true, true) => {
                self.free[index - 1].end = self.free[index].end;
                self.free.remove(index);
            }
            (true, false) => self.free[index - 1].end = range.end,
            (false, true) => self.free[index].start = range.start,
            (false, false) => self.free.insert(index, range),
        }
    }
}

struct Page {
    buffer: wgpu::Buffer,
    ranges: Ranges,
}

/// Large vertex buffers shared by the chunk passes.
pub(crate) struct VertexArena {
    device: wgpu::Device,
    pages: Vec<Page>,
    /// Vertices of a new page; a pass larger than that gets a page of its own.
    page_vertices: u32,
}

impl VertexArena {
    /// An empty arena whose pages hold `page_bytes` (bounded by the device's
    /// largest buffer).
    pub(crate) fn new(device: &wgpu::Device, page_bytes: u64) -> Self {
        let bytes = page_bytes.min(device.limits().max_buffer_size);
        let vertices = (bytes / VERTEX_BYTES) as u32 / GRAIN * GRAIN;
        Self {
            device: device.clone(),
            pages: Vec::new(),
            page_vertices: vertices.max(GRAIN),
        }
    }

    /// Reserves room for `vertices` vertices, adding a page when no page has
    /// a free range large enough.
    pub(crate) fn alloc(&mut self, vertices: u32) -> ArenaRange {
        let reserved = vertices.div_ceil(GRAIN).max(1) * GRAIN;
        for (index, page) in self.pages.iter_mut().enumerate() {
            if let Some(first) = page.ranges.take(reserved) {
                return ArenaRange {
                    page: index as u32,
                    first,
                    reserved,
                };
            }
        }
        let len = self.page_vertices.max(reserved);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("chunk vertex arena page"),
            size: u64::from(len) * VERTEX_BYTES,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut ranges = Ranges::new(len);
        let first = ranges.take(reserved).unwrap_or(0);
        self.pages.push(Page { buffer, ranges });
        ArenaRange {
            page: self.pages.len() as u32 - 1,
            first,
            reserved,
        }
    }

    /// Gives `range` back to its page.
    pub(crate) fn free(&mut self, range: ArenaRange) {
        if let Some(page) = self.pages.get_mut(range.page as usize) {
            page.ranges.give(range.first..range.first + range.reserved);
        }
    }

    /// Writes `vertices` at the start of `range`, packed into the compact
    /// chunk layout straight in the queue's staging memory.
    pub(crate) fn write(&self, queue: &wgpu::Queue, range: ArenaRange, vertices: &[Vertex]) {
        let Some(page) = self.pages.get(range.page as usize) else {
            return;
        };
        let Some(size) = wgpu::BufferSize::new(vertices.len() as u64 * VERTEX_BYTES) else {
            return;
        };
        let offset = u64::from(range.first) * VERTEX_BYTES;
        if let Some(mut staging) = queue.write_buffer_with(&page.buffer, offset, size) {
            pack_chunk_vertices(vertices, |at, bytes| {
                staging.slice(at..at + bytes.len()).copy_from_slice(bytes);
            });
        }
    }

    /// The vertex buffer of `page`.
    pub(crate) fn buffer(&self, page: u32) -> Option<&wgpu::Buffer> {
        self.pages.get(page as usize).map(|page| &page.buffer)
    }

    /// Bytes of all pages.
    pub(crate) fn bytes(&self) -> u64 {
        self.pages.iter().map(|page| page.buffer.size()).sum()
    }

    /// Frees every range; the pages stay for the next world.
    pub(crate) fn clear(&mut self) {
        for page in &mut self.pages {
            page.ranges = Ranges::new((page.buffer.size() / VERTEX_BYTES) as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_taken_first_fit() {
        let mut ranges = Ranges::new(1000);
        assert_eq!(ranges.take(300), Some(0));
        assert_eq!(ranges.take(300), Some(300));
        assert_eq!(ranges.take(500), None);
        assert_eq!(ranges.take(400), Some(600));
        assert_eq!(ranges.take(1), None);
    }

    #[test]
    fn freed_ranges_merge_with_their_neighbours() {
        let mut ranges = Ranges::new(900);
        let [a, b, c] = [0, 1, 2].map(|_| ranges.take(300).expect("room"));
        ranges.give(a..a + 300);
        ranges.give(c..c + 300);
        assert_eq!(ranges.free, [0..300, 600..900]);
        ranges.give(b..b + 300);
        assert_eq!(
            ranges.free,
            [Range { start: 0, end: 900 }],
            "merged back into one"
        );
        assert_eq!(ranges.take(900), Some(0));
    }

    #[test]
    fn a_hole_is_reused_before_the_end() {
        let mut ranges = Ranges::new(1000);
        let a = ranges.take(200).expect("room");
        ranges.take(200).expect("room");
        ranges.give(a..a + 200);
        assert_eq!(ranges.take(100), Some(0));
        assert_eq!(ranges.take(100), Some(100));
        assert_eq!(ranges.take(100), Some(400));
    }

    #[test]
    fn many_allocations_and_frees_end_whole() {
        let mut seed = 0xA5A5_0101_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut ranges = Ranges::new(1 << 16);
        let mut held: Vec<Range<u32>> = Vec::new();
        for _ in 0..2000 {
            if held.is_empty() || next() % 3 != 0 {
                let len = (next() % 40 + 1) * GRAIN;
                if let Some(start) = ranges.take(len) {
                    let range = start..start + len;
                    assert!(
                        held.iter()
                            .all(|other| other.end <= range.start || range.end <= other.start),
                        "{range:?} overlaps a held range"
                    );
                    held.push(range);
                }
            } else {
                let index = next() as usize % held.len();
                ranges.give(held.swap_remove(index));
            }
        }
        for range in held.drain(..) {
            ranges.give(range);
        }
        assert_eq!(
            ranges.free,
            [Range {
                start: 0,
                end: 1 << 16
            }]
        );
    }
}
