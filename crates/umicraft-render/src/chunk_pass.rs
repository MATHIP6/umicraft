// SPDX-License-Identifier: MIT OR Apache-2.0

//! The GPU side of a chunk mesh pass: vertices only, solid quads first, drawn
//! with one shared quad index buffer (F2-2a, F2-2d).
//!
//! Every quad the mesher emits has the same index pattern
//! `[0, 1, 2, 0, 2, 3] + 4 * quad`, so one static index buffer serves every
//! chunk and a mesh uploads vertices only. The opaque pass is also split in two
//! ranges: quads whose texture has no texel the cutout test could discard
//! (SOLID) come first and are drawn by a pipeline without `discard`, which
//! keeps early depth rejection on; the rest (CUTOUT) follow.
//!
//! Inside each of the two groups the quads are ordered by *facing* (perf 3,
//! P3-2f): the six axis faces, then those that face no axis, each in section
//! order. A section then draws only the facings whose quads can face the eye:
//! the integrated GPU is bound by the vertices it shades, and it would shade
//! the quads turned away before culling their triangles. Each quad's facing
//! comes from its winding and its plane, not from the `normal` attribute, and
//! the per-section plane limits make the skip exact: a facing is dropped only
//! when the eye is behind the plane of every quad in it.

use std::ops::Range;

use umicraft_mesh::{Vertex, VertexSpan};
use wgpu::util::DeviceExt;

use crate::arena::{ArenaRange, VertexArena};

/// Indices per quad.
const INDICES_PER_QUAD: u32 = 6;
/// Vertices per quad.
const VERTICES_PER_QUAD: usize = 4;
/// The alpha below which the terrain shader discards a texel (0.5 in 0..=255).
const CUTOUT_ALPHA: u8 = 128;
/// Quads the shared index buffer starts with; it doubles when a mesh needs more.
const MIN_QUADS: u32 = 4096;

/// Sections per column.
pub(crate) const SECTIONS: usize = 16;

/// A run of quads of a pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct QuadRange {
    pub(crate) start: u32,
    pub(crate) len: u32,
}

/// Facings: the six faces in `Face` order (west, east, down, up, north,
/// south), then the quads that face no axis.
pub(crate) const FACINGS: usize = 7;
/// The facing of quads that are not on an axis plane: always drawn.
const ANY_FACING: usize = 6;

/// Where the quads of an uploaded pass are, by group, facing and section.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PassQuads {
    /// `quads[group][facing][section]`, group 0 solid, 1 cutout.
    quads: [[[QuadRange; SECTIONS]; FACINGS]; 2],
    /// The sections with quads, a bit per section, by group and facing: the
    /// walk visits only those.
    filled: [[u16; FACINGS]; 2],
    /// For each axis facing and section, the plane the eye must be past for
    /// any quad of it to face the eye: the lowest plane of an east, up or
    /// south facing, the highest of a west, down or north one.
    limits: [[f32; SECTIONS]; 6],
}

impl PassQuads {
    fn empty() -> Box<Self> {
        Box::new(Self {
            quads: [[[QuadRange::default(); SECTIONS]; FACINGS]; 2],
            filled: [[0; FACINGS]; 2],
            limits: [[0.0; SECTIONS]; 6],
        })
    }

    /// Whether some quad of `facing` in `section` can face an eye somewhere
    /// in `eye`; always for [`ANY_FACING`].
    fn faces(&self, facing: usize, section: usize, eye: &EyeBox) -> bool {
        if facing == ANY_FACING {
            return true;
        }
        let limit = f64::from(self.limits[facing][section]);
        let axis = facing / 2;
        // Odd facings (east, up, south) point to +axis: seen from above the plane.
        if facing % 2 == 1 {
            eye.max[axis] > limit
        } else {
            eye.min[axis] < limit
        }
    }
}

/// Where the eye may be, in world coordinates: a point, or the box of a cell
/// so that runs computed once stay right while the eye stays inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EyeBox {
    pub(crate) min: [f64; 3],
    pub(crate) max: [f64; 3],
}

impl EyeBox {
    /// An eye at one point.
    #[cfg(test)]
    pub(crate) fn point(eye: [f64; 3]) -> Self {
        Self { min: eye, max: eye }
    }
}

/// Which quads of a section to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// The quads with no alpha test. A pass that is not split (the blended
    /// one) keeps all its quads here.
    Solid,
    /// The quads that discard texels.
    Cutout,
}

/// One uploaded pass of a chunk mesh.
pub(crate) struct ChunkPass {
    /// Where the vertices are in the [`VertexArena`]: the renderer gives the
    /// range back when the pass is replaced or dropped.
    pub(crate) range: ArenaRange,
    /// Quads at the start of the buffer that need no alpha test.
    pub(crate) solid_quads: u32,
    /// All quads of the buffer.
    pub(crate) quads: u32,
    /// The cutout flags this pass was sorted with: [`Renderer`](crate::Renderer)
    /// bumps its epoch when the block array changes, which makes the sort
    /// stale until the mesh is uploaded again.
    pub(crate) epoch: u32,
    /// The quads of each group, facing and section, when the mesh came with
    /// its spans; `None` draws the pass whole.
    pub(crate) sections: Option<Box<PassQuads>>,
}

impl ChunkPass {
    /// Calls `draw` with the index range of every run of the sections in
    /// `mask` (bit `s` = section `s`) for `group`, leaving out the facings
    /// that cannot face an eye in `eye` when it is given; touching
    /// ranges are merged into one run. A pass without spans is drawn whole
    /// whenever the mask is not empty.
    pub(crate) fn visible_runs(
        &self,
        mask: u16,
        group: Group,
        eye: Option<&EyeBox>,
        mut draw: impl FnMut(Range<u32>),
    ) {
        let whole = match group {
            Group::Solid => self.solid_indices(),
            Group::Cutout => self.cutout_indices(),
        };
        if whole.is_empty() || mask == 0 {
            return;
        }
        match &self.sections {
            Some(sections) if mask != 0xFFFF || eye.is_some() => {
                collect_runs(sections, mask, group, eye, &mut draw);
            }
            _ => draw(whole),
        }
    }

    /// The indices of the SOLID quads.
    pub(crate) fn solid_indices(&self) -> Range<u32> {
        0..self.solid_quads * INDICES_PER_QUAD
    }

    /// The indices of the CUTOUT quads.
    pub(crate) fn cutout_indices(&self) -> Range<u32> {
        self.solid_quads * INDICES_PER_QUAD..self.quads * INDICES_PER_QUAD
    }
}

/// The walk of [`ChunkPass::visible_runs`] over the facings and sections of
/// a pass.
fn collect_runs(
    sections: &PassQuads,
    mask: u16,
    group: Group,
    eye: Option<&EyeBox>,
    draw: &mut impl FnMut(Range<u32>),
) {
    let group = group as usize;
    let mut run: Option<QuadRange> = None;
    for (facing, per_section) in sections.quads[group].iter().enumerate() {
        // Sections without quads neither join nor break a run: skip them.
        let mut left = sections.filled[group][facing];
        while left != 0 {
            let index = left.trailing_zeros() as usize;
            left &= left - 1;
            let quads = per_section[index];
            let seen =
                mask >> index & 1 != 0 && eye.is_none_or(|eye| sections.faces(facing, index, eye));
            run = if seen {
                match run {
                    Some(open) if open.start + open.len == quads.start => Some(QuadRange {
                        start: open.start,
                        len: open.len + quads.len,
                    }),
                    open => {
                        flush(open, draw);
                        Some(quads)
                    }
                }
            } else {
                flush(run, draw);
                None
            };
        }
    }
    flush(run, draw);
}

/// Draws the run, if any, as indices.
fn flush(run: Option<QuadRange>, draw: &mut impl FnMut(Range<u32>)) {
    if let Some(run) = run {
        draw(run.start * INDICES_PER_QUAD..(run.start + run.len) * INDICES_PER_QUAD);
    }
}

/// Uploads one pass into `arena`, or returns `None` when it has no whole
/// quad.
///
/// With `cutout` (one flag per texture layer, and the epoch of the flags) the quads are reordered, solid
/// first, through `scratch`, which keeps its capacity across calls. Without
/// it all quads count as solid (the blended pass, which is not split).
/// `facings` are the mesher's facing of each quad, used by the split.
pub(crate) fn create_chunk_pass(
    arena: &mut VertexArena,
    queue: &wgpu::Queue,
    vertices: &[Vertex],
    spans: Option<&[VertexSpan]>,
    facings: Option<&[u8]>,
    cutout: Option<(&[bool], u32)>,
    scratch: &mut Vec<Vertex>,
) -> Option<ChunkPass> {
    let quads = (vertices.len() / VERTICES_PER_QUAD) as u32;
    if quads == 0 {
        return None;
    }
    let vertices = &vertices[..quads as usize * VERTICES_PER_QUAD];
    let spans = spans.filter(|spans| spans_tile(spans, vertices.len()));
    let (contents, solid_quads, epoch, sections) = match (cutout, spans) {
        (Some((flags, epoch)), Some(spans)) => {
            let (solid, sections) = split_sections(vertices, spans, facings, flags, scratch);
            (scratch.as_slice(), solid, epoch, Some(sections))
        }
        (Some((flags, epoch)), None) => {
            let solid = split_solid_cutout(vertices, flags, scratch);
            (scratch.as_slice(), solid, epoch, None)
        }
        (None, Some(spans)) => (vertices, quads, 0, Some(unsplit_sections(spans))),
        (None, None) => (vertices, quads, 0, None),
    };
    let range = arena.alloc(contents.len() as u32);
    arena.write(queue, range, contents);
    Some(ChunkPass {
        range,
        solid_quads,
        quads,
        epoch,
        sections,
    })
}

/// Whether `spans` are one per section and tile `vertices` end to end in
/// whole quads (what the mesher produces); anything else is ignored.
fn spans_tile(spans: &[VertexSpan], vertices: usize) -> bool {
    let mut next = 0_usize;
    let tiles = spans.len() == SECTIONS
        && spans.iter().all(|span| {
            let aligned = (span.len as usize).is_multiple_of(VERTICES_PER_QUAD);
            let contiguous = span.start as usize == next;
            next += span.len as usize;
            aligned && contiguous
        });
    tiles && next == vertices
}

/// The sections of a pass that is not split (the blended one): every quad is
/// "solid" and of no facing, so its order, which the blending relies on, stays.
fn unsplit_sections(spans: &[VertexSpan]) -> Box<PassQuads> {
    let mut sections = PassQuads::empty();
    for (index, span) in spans.iter().enumerate() {
        let len = span.len / VERTICES_PER_QUAD as u32;
        sections.quads[0][ANY_FACING][index] = QuadRange {
            start: span.start / VERTICES_PER_QUAD as u32,
            len,
        };
        if len > 0 {
            sections.filled[0][ANY_FACING] |= 1 << index;
        }
    }
    sections
}

/// The facing of `quad` and the coordinate of its plane (0 for
/// [`ANY_FACING`]). `known` is the facing the mesher found, if any.
fn facing_and_plane(quad: &[Vertex], known: Option<u8>) -> (usize, f32) {
    let facing = match (known, <&[Vertex; 4]>::try_from(quad)) {
        (Some(facing), _) => facing.min(ANY_FACING as u8),
        (None, Ok(corners)) => umicraft_mesh::facing::quad_facing(corners),
        (None, Err(_)) => ANY_FACING as u8,
    } as usize;
    if facing == ANY_FACING {
        (ANY_FACING, 0.0)
    } else {
        (facing, quad[0].position[facing / 2])
    }
}

/// Like [`split_solid_cutout`], section by section and facing by facing: the
/// solid quads first, then the cutout ones; in each group the facings in
/// order, and in each facing the sections in order. Returns the number of
/// solid quads and where each group, facing and section went.
///
/// A counting sort that allocates nothing beyond `out`, which keeps its
/// capacity. `facings` are the mesher's, one per quad; without them (a
/// hand-built mesh) each quad is classified here, twice.
pub(crate) fn split_sections(
    vertices: &[Vertex],
    spans: &[VertexSpan],
    facings: Option<&[u8]>,
    cutout: &[bool],
    out: &mut Vec<Vertex>,
) -> (u32, Box<PassQuads>) {
    // The mesher's facings, one per quad, when they match the vertices.
    let facings = facings.filter(|facings| facings.len() * VERTICES_PER_QUAD == vertices.len());
    let facing_of = |span: &VertexSpan, nth: usize, quad: &[Vertex]| {
        let index = span.start as usize / VERTICES_PER_QUAD + nth;
        facing_and_plane(quad, facings.map(|facings| facings[index]))
    };
    let is_cutout = |quad: &[Vertex]| cutout.get(quad[0].layer as usize).copied().unwrap_or(true);
    let quads_of = |span: &VertexSpan| {
        vertices[span.start as usize..(span.start + span.len) as usize]
            .chunks_exact(VERTICES_PER_QUAD)
    };
    let mut sections = PassQuads::empty();
    for (facing, limits) in sections.limits.iter_mut().enumerate() {
        let start = if facing % 2 == 1 {
            f32::INFINITY
        } else {
            f32::NEG_INFINITY
        };
        limits.fill(start);
    }
    // Count, and find each facing's limit plane per section.
    let mut counts = [[[0_u32; SECTIONS]; FACINGS]; 2];
    for (section, span) in spans.iter().enumerate() {
        for (nth, quad) in quads_of(span).enumerate() {
            let (facing, plane) = facing_of(span, nth, quad);
            counts[usize::from(is_cutout(quad))][facing][section] += 1;
            if facing != ANY_FACING {
                let limit = &mut sections.limits[facing][section];
                *limit = if facing % 2 == 1 {
                    limit.min(plane)
                } else {
                    limit.max(plane)
                };
            }
        }
    }
    let mut next = 0_u32;
    for (group, per_facing) in counts.iter().enumerate() {
        for (facing, per_section) in per_facing.iter().enumerate() {
            for (section, &len) in per_section.iter().enumerate() {
                sections.quads[group][facing][section] = QuadRange { start: next, len };
                if len > 0 {
                    sections.filled[group][facing] |= 1 << section;
                }
                next += len;
            }
        }
    }
    // Place every quad at the next free slot of its group, facing and section.
    let mut cursor = sections
        .quads
        .map(|per_facing| per_facing.map(|per_section| per_section.map(|range| range.start)));
    out.clear();
    out.resize(vertices.len(), bytemuck::Zeroable::zeroed());
    for (section, span) in spans.iter().enumerate() {
        for (nth, quad) in quads_of(span).enumerate() {
            let facing = facing_of(span, nth, quad).0;
            let slot = &mut cursor[usize::from(is_cutout(quad))][facing][section];
            let at = *slot as usize * VERTICES_PER_QUAD;
            out[at..at + VERTICES_PER_QUAD].copy_from_slice(quad);
            *slot += 1;
        }
    }
    let solid = counts[0].iter().flatten().sum();
    (solid, sections)
}

/// Copies the quads of `vertices` into `out`, solid ones first (in their
/// order), and returns how many are solid.
///
/// A quad is cutout when the layer of its first vertex is flagged, or is
/// unknown: the safe side is the pipeline that discards.
pub(crate) fn split_solid_cutout(
    vertices: &[Vertex],
    cutout: &[bool],
    out: &mut Vec<Vertex>,
) -> u32 {
    let is_cutout = |quad: &[Vertex]| cutout.get(quad[0].layer as usize).copied().unwrap_or(true);
    out.clear();
    out.reserve(vertices.len());
    for quad in vertices.chunks_exact(VERTICES_PER_QUAD) {
        if !is_cutout(quad) {
            out.extend_from_slice(quad);
        }
    }
    let solid = (out.len() / VERTICES_PER_QUAD) as u32;
    for quad in vertices.chunks_exact(VERTICES_PER_QUAD) {
        if is_cutout(quad) {
            out.extend_from_slice(quad);
        }
    }
    solid
}

/// Which layers of a texture array have a texel the cutout test discards.
///
/// `pixels` is layer-major RGBA8, `layer_bytes` the size of one layer.
pub(crate) fn cutout_layers(pixels: &[u8], layer_bytes: usize) -> Vec<bool> {
    if layer_bytes == 0 {
        return Vec::new();
    }
    pixels
        .chunks_exact(layer_bytes)
        .map(|layer| layer.chunks_exact(4).any(|texel| texel[3] < CUTOUT_ALPHA))
        .collect()
}

/// The index pattern of `quads` quads.
fn quad_index_pattern(quads: u32) -> Vec<u32> {
    (0..quads)
        .flat_map(|quad| {
            let base = quad * VERTICES_PER_QUAD as u32;
            [base, base + 1, base + 2, base, base + 2, base + 3]
        })
        .collect()
}

/// The index buffer shared by every chunk pass.
pub(crate) struct QuadIndices {
    buffer: wgpu::Buffer,
    quads: u32,
}

impl QuadIndices {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: Self::create(device, MIN_QUADS),
            quads: MIN_QUADS,
        }
    }

    fn create(device: &wgpu::Device, quads: u32) -> wgpu::Buffer {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("shared quad indices"),
            contents: bytemuck::cast_slice(&quad_index_pattern(quads)),
            usage: wgpu::BufferUsages::INDEX,
        })
    }

    /// Makes sure the buffer covers a mesh of `quads` quads, doubling it as
    /// needed.
    pub(crate) fn ensure(&mut self, device: &wgpu::Device, quads: u32) {
        if quads > self.quads {
            self.quads = quads.next_power_of_two();
            self.buffer = Self::create(device, self.quads);
        }
    }

    /// Binds the buffer for the draws that follow.
    pub(crate) fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_index_buffer(self.buffer.slice(..), wgpu::IndexFormat::Uint32);
    }

    /// Size of the shared quad index buffer in bytes.
    pub(crate) fn byte_size(&self) -> u64 {
        self.buffer.size()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(layer: u32, x: f32) -> [Vertex; 4] {
        let vertex = |corner: f32| Vertex {
            position: [x, corner, 0.0],
            normal: [0.0, 1.0, 0.0],
            uv: [0.0, 0.0],
            layer,
            light: 0,
            tint: 0,
        };
        [vertex(0.0), vertex(1.0), vertex(2.0), vertex(3.0)]
    }

    #[test]
    fn solid_quads_come_first_and_keep_their_order() {
        let flags = [false, true, false];
        // Layers: solid, cutout, solid, cutout, solid.
        let input: Vec<Vertex> = [(0, 0.0), (1, 1.0), (2, 2.0), (1, 3.0), (0, 4.0)]
            .iter()
            .flat_map(|&(layer, x)| quad(layer, x))
            .collect();
        let mut out = Vec::new();
        let solid = split_solid_cutout(&input, &flags, &mut out);
        assert_eq!(solid, 3);
        assert_eq!(out.len(), input.len());
        let xs: Vec<f32> = out.chunks(4).map(|q| q[0].position[0]).collect();
        assert_eq!(xs, [0.0, 2.0, 4.0, 1.0, 3.0]);
    }

    #[test]
    fn an_unknown_layer_is_cutout() {
        let input: Vec<Vertex> = quad(9, 0.0).to_vec();
        let mut out = Vec::new();
        assert_eq!(split_solid_cutout(&input, &[false], &mut out), 0);
    }

    #[test]
    fn a_layer_with_a_hole_is_cutout_and_a_full_one_is_solid() {
        let mut pixels = vec![255_u8; 2 * 16];
        // Layer 1 (second 16 bytes): one texel with alpha 127 < 128.
        pixels[16 + 7] = 127;
        // Layer 0: alpha exactly at the threshold stays solid.
        pixels[3] = 128;
        assert_eq!(cutout_layers(&pixels, 16), [false, true]);
        assert!(cutout_layers(&pixels, 0).is_empty());
    }

    fn spans_of(counts: [u32; 3]) -> Vec<VertexSpan> {
        let mut start = 0;
        let mut spans: Vec<VertexSpan> = counts
            .iter()
            .map(|quads| {
                let span = VertexSpan {
                    start,
                    len: quads * 4,
                };
                start += quads * 4;
                span
            })
            .collect();
        spans.resize(SECTIONS, VertexSpan { start, len: 0 });
        spans
    }

    #[test]
    fn sections_are_split_solid_first_then_cutout_each_in_section_order() {
        let flags = [false, true];
        // Section 0: solid, cutout. Section 1: cutout. Section 2: solid, solid.
        // The test quads lie on a line: no facing, so the facing order keeps
        // the section order.
        let layers = [0, 1, 1, 0, 0];
        let input: Vec<Vertex> = layers
            .iter()
            .enumerate()
            .flat_map(|(i, &layer)| quad(layer, i as f32))
            .collect();
        let spans = spans_of([2, 1, 2]);
        let mut out = Vec::new();
        let (solid, sections) = split_sections(&input, &spans, None, &flags, &mut out);
        assert_eq!(solid, 3);
        let xs: Vec<f32> = out.chunks(4).map(|q| q[0].position[0]).collect();
        assert_eq!(xs, [0.0, 3.0, 4.0, 1.0, 2.0]);
        let any = |group: usize, section: usize| sections.quads[group][ANY_FACING][section];
        assert_eq!(any(0, 0), QuadRange { start: 0, len: 1 });
        assert_eq!(any(0, 2), QuadRange { start: 1, len: 2 });
        assert_eq!(any(1, 0), QuadRange { start: 3, len: 1 });
        assert_eq!(any(1, 1), QuadRange { start: 4, len: 1 });
    }

    /// An axis quad of `facing` on the plane `plane`, wound so its front is
    /// on the facing's side (counter-clockwise seen from there).
    fn faced_quad(facing: usize, plane: f32, layer: u32) -> [Vertex; 4] {
        let axis = facing / 2;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let corner = |a: f32, b: f32| {
            let mut position = [0.0; 3];
            position[axis] = plane;
            position[u] = a;
            position[v] = b;
            Vertex {
                position,
                normal: [0.0; 3],
                uv: [0.0, 0.0],
                layer,
                light: 0,
                tint: 0,
            }
        };
        // u x v points to +axis: this order faces +axis, the reverse -axis.
        let quad = [
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        ];
        if facing % 2 == 1 {
            quad
        } else {
            [quad[0], quad[3], quad[2], quad[1]]
        }
    }

    #[test]
    fn a_quad_facing_comes_from_its_winding_and_plane() {
        for facing in 0..6 {
            assert_eq!(
                facing_and_plane(&faced_quad(facing, 5.0, 0), None),
                (facing, 5.0)
            );
        }
        // A quad off every axis plane (a plant's diagonal) faces no axis.
        let mut diagonal = faced_quad(1, 0.0, 0);
        diagonal[1].position[0] = 1.0;
        diagonal[2].position[0] = 1.0;
        assert_eq!(facing_and_plane(&diagonal, None).0, ANY_FACING);
    }

    #[test]
    fn the_mesher_winding_agrees_with_its_normals() {
        use umicraft_mesh::{mesh_chunk, ChunkSnapshot};
        use umicraft_world::{BlockState, ChunkColumn, ChunkPos};
        let pos = ChunkPos::new(0, 0);
        let mut column = ChunkColumn::new(pos);
        // A stone block, a cross plant and a torch, apart from each other.
        column.set_block(2, 64, 2, BlockState::new(1, 0));
        column.set_block(8, 64, 8, BlockState::new(31, 1));
        column.set_block(12, 64, 12, BlockState::new(50, 5));
        let snapshot = ChunkSnapshot::from_columns(pos, [std::sync::Arc::new(column)]);
        let mesh = mesh_chunk(pos, &snapshot);
        assert_eq!(mesh.opaque_facings.len(), mesh.opaque_face_count());
        let mut on_axis = 0;
        for (quad, &known) in mesh.vertices.chunks_exact(4).zip(&mesh.opaque_facings) {
            let (found, _) = facing_and_plane(quad, None);
            assert_eq!(
                found,
                usize::from(known),
                "the mesher found the same facing"
            );
            if found == ANY_FACING {
                continue;
            }
            on_axis += 1;
            let sign = if found % 2 == 1 { 1.0 } else { -1.0 };
            assert_eq!(quad[0].normal[found / 2], sign, "quad {quad:?}");
        }
        assert!(on_axis >= 6, "the stone block alone has six faces");
    }

    fn drawn(sections: &PassQuads, group: Group, eye: [f64; 3]) -> Vec<Range<u32>> {
        let mut runs = Vec::new();
        collect_runs(
            sections,
            0xFFFF,
            group,
            Some(&EyeBox::point(eye)),
            &mut |run| runs.push(run),
        );
        runs
    }

    #[test]
    fn a_facing_is_drawn_only_from_the_side_it_faces() {
        // Section 0: an east quad at x = 10 and a west quad at x = 3.
        let input: Vec<Vertex> = [faced_quad(1, 10.0, 0), faced_quad(0, 3.0, 0)].concat();
        let mut out = Vec::new();
        let (_, sections) = split_sections(&input, &spans_of([2, 0, 0]), None, &[false], &mut out);
        let none = Vec::<Range<u32>>::new();
        // West (facing 0) comes first in the buffer, then east (1).
        assert_eq!(drawn(&sections, Group::Solid, [5.0, 0.0, 0.0]), none);
        assert_eq!(
            drawn(&sections, Group::Solid, [15.0, 0.0, 0.0]),
            [Range { start: 6, end: 12 }]
        );
        assert_eq!(
            drawn(&sections, Group::Solid, [1.0, 0.0, 0.0]),
            [Range { start: 0, end: 6 }]
        );
        // On the plane itself the quad is edge-on.
        assert_eq!(drawn(&sections, Group::Solid, [10.0, 0.0, 0.0]), none);
    }

    #[test]
    fn every_quad_facing_the_eye_is_drawn() {
        let mut seed = 0x51ED_2701_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut input = Vec::new();
        for section in 0..3 {
            for _ in 0..40 {
                let facing = (next() % 6) as usize;
                let plane = (section * 16) as f32 + (next() % 17) as f32;
                input.extend_from_slice(&faced_quad(facing, plane, next() % 2));
            }
        }
        let mut out = Vec::new();
        let (_, sections) = split_sections(
            &input,
            &spans_of([40, 40, 40]),
            None,
            &[false, true],
            &mut out,
        );
        for _ in 0..200 {
            let eye = [0, 1, 2].map(|_| f64::from(next() % 64) - 8.0 + 0.5);
            let mut runs = drawn(&sections, Group::Solid, eye);
            runs.extend(drawn(&sections, Group::Cutout, eye));
            for (index, quad) in out.chunks_exact(4).enumerate() {
                let (facing, plane) = facing_and_plane(quad, None);
                let toward = eye[facing / 2] - f64::from(plane);
                let ahead = if facing % 2 == 1 {
                    toward > 0.0
                } else {
                    toward < 0.0
                };
                let first = index as u32 * INDICES_PER_QUAD;
                assert!(
                    !ahead || runs.iter().any(|run| run.contains(&first)),
                    "quad {index} faces the eye {eye:?} and is not drawn"
                );
            }
        }
    }

    #[test]
    fn every_quad_facing_some_point_of_the_eye_cell_is_drawn() {
        let mut seed = 0x0DD_BA11_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut input = Vec::new();
        for section in 0..3 {
            for _ in 0..40 {
                let facing = (next() % 6) as usize;
                let plane = (section * 16) as f32 + (next() % 17) as f32;
                input.extend_from_slice(&faced_quad(facing, plane, 0));
            }
        }
        let mut out = Vec::new();
        let (_, sections) =
            split_sections(&input, &spans_of([40, 40, 40]), None, &[false], &mut out);
        for _ in 0..100 {
            let min = [0, 1, 2].map(|_| f64::from(next() % 4) * 16.0 - 16.0);
            let cell = EyeBox {
                min,
                max: min.map(|value| value + 16.0),
            };
            let mut runs = Vec::new();
            collect_runs(&sections, 0xFFFF, Group::Solid, Some(&cell), &mut |run| {
                runs.push(run);
            });
            for (index, quad) in out.chunks_exact(4).enumerate() {
                let (facing, plane) = facing_and_plane(quad, None);
                let axis = facing / 2;
                let plane = f64::from(plane);
                let seen = if facing % 2 == 1 {
                    cell.max[axis] > plane
                } else {
                    cell.min[axis] < plane
                };
                let first = index as u32 * INDICES_PER_QUAD;
                assert!(
                    !seen || runs.iter().any(|run| run.contains(&first)),
                    "quad {index} can face a point of {cell:?} and is not drawn"
                );
            }
        }
    }

    fn all_runs(sections: &PassQuads, mask: u16) -> Vec<Range<u32>> {
        let mut runs = Vec::new();
        collect_runs(sections, mask, Group::Solid, None, &mut |run| {
            runs.push(run)
        });
        runs
    }

    #[test]
    fn touching_visible_sections_merge_into_one_run() {
        let mut sections = PassQuads::empty();
        let any = &mut sections.quads[0][ANY_FACING];
        any[0] = QuadRange { start: 0, len: 2 };
        any[1] = QuadRange { start: 2, len: 3 };
        any[3] = QuadRange { start: 5, len: 1 };
        sections.filled[0][ANY_FACING] = 0b1011;
        // Section 2 is empty: it must not split 1 and 3.
        let runs = all_runs(&sections, 0xFFFF);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0], 0..36);
    }

    #[test]
    fn a_hidden_section_splits_the_runs() {
        let mut sections = PassQuads::empty();
        let any = &mut sections.quads[0][ANY_FACING];
        any[0] = QuadRange { start: 0, len: 2 };
        any[1] = QuadRange { start: 2, len: 3 };
        any[2] = QuadRange { start: 5, len: 1 };
        sections.filled[0][ANY_FACING] = 0b111;
        assert_eq!(all_runs(&sections, 0b101), [0..12, 30..36]);
        assert!(all_runs(&sections, 0).is_empty());
    }

    #[test]
    fn spans_must_tile_the_vertices() {
        assert!(spans_tile(&spans_of([2, 1, 2]), 20));
        assert!(!spans_tile(&spans_of([2, 1, 2]), 24));
        assert!(!spans_tile(&spans_of([2, 1, 2])[..3], 20));
    }

    #[test]
    fn the_pattern_is_six_indices_per_quad() {
        assert_eq!(quad_index_pattern(2), [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]);
    }
}
