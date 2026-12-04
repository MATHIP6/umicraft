// SPDX-License-Identifier: MIT OR Apache-2.0

//! A selection as world-space line segments. Built when the selection or the
//! grid changes, not every frame.
//!
//! A selected block `b` covers `b..b + 1`; the vertices and centres of the round
//! shapes are in the middle of their block.

use std::f64::consts::TAU;

use super::Selection;

/// The most segments of one selection; the outline comes first, so what is cut
/// is grid.
pub const MAX_SEGMENTS: usize = 16_384;

/// The most grid lines along one extent; a larger selection spaces them out.
const MAX_GRID_STEPS: f64 = 128.0;
/// The most grid segments of a polygon prism, whose rings grow with its points.
const MAX_POLYGON_GRID: usize = 8192;
/// Segments of a full ring.
const RING: usize = 64;
/// Vertical lines of a cylinder.
const CYLINDER_UPRIGHTS: usize = 16;
/// How far a point marker stands out of its block, so it does not hide under
/// the outline of the selection.
const MARKER_GROWTH: f64 = 0.03;

/// Which element of the selection a segment draws, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The edges of the shape.
    Outline,
    /// The grid on its faces.
    Grid,
    /// The first corner.
    First,
    /// The second corner.
    Second,
    /// A vertex of a polygon or convex selection.
    Point,
}

/// One line in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// The first end.
    pub from: [f32; 3],
    /// The second end.
    pub to: [f32; 3],
    /// What it draws.
    pub part: Part,
}

/// The lines of `selection`. `grid` is the grid spacing in blocks, `None` for
/// no grid.
#[must_use]
pub fn segments(selection: &Selection, grid: Option<f64>) -> Vec<Segment> {
    let mut out = Lines(Vec::new());
    let grid = grid.filter(|spacing| spacing.is_finite() && *spacing >= 1.0);
    match selection {
        Selection::None => {}
        Selection::Cuboid(corners) => cuboid(&mut out, corners, grid),
        Selection::Polygon { points, heights } => polygon(&mut out, points, *heights, grid),
        Selection::Ellipsoid { centre, radii } => {
            if let (Some(centre), Some(radii)) = (centre, radii) {
                ellipsoid(&mut out, middle(*centre), radii.map(|r| r + 0.5), grid);
            }
        }
        Selection::Cylinder { base, heights } => {
            if let Some((centre, radii)) = base {
                let [low, high] = heights.unwrap_or([centre[1]; 2]);
                let axis = middle(*centre);
                cylinder(
                    &mut out,
                    [axis[0], axis[2]],
                    radii.map(|r| r + 0.5),
                    [low, high + 1.0],
                    grid,
                );
            }
        }
        Selection::Convex { points, faces } => convex(&mut out, points, faces),
    }
    out.0.truncate(MAX_SEGMENTS);
    out.0
}

struct Lines(Vec<Segment>);

impl Lines {
    fn push(&mut self, from: [f64; 3], to: [f64; 3], part: Part) {
        if self.0.len() < MAX_SEGMENTS {
            self.0.push(Segment {
                from: from.map(|v| v as f32),
                to: to.map(|v| v as f32),
                part,
            });
        }
    }

    /// A closed line through `corners`.
    fn closed(&mut self, corners: &[[f64; 3]], part: Part) {
        for (i, from) in corners.iter().enumerate() {
            self.push(*from, corners[(i + 1) % corners.len()], part);
        }
    }

    /// The twelve edges of a box.
    fn boxed(&mut self, min: [f64; 3], max: [f64; 3], part: Part) {
        for corner in 0..8usize {
            let at = |bits: usize| -> [f64; 3] {
                std::array::from_fn(|axis| {
                    if bits >> axis & 1 == 1 {
                        max[axis]
                    } else {
                        min[axis]
                    }
                })
            };
            for axis in 0..3 {
                if corner >> axis & 1 == 0 {
                    self.push(at(corner), at(corner | 1 << axis), part);
                }
            }
        }
    }

    /// The box around one block.
    fn marker(&mut self, block: [f64; 3], part: Part) {
        self.boxed(
            block.map(|v| v - MARKER_GROWTH),
            block.map(|v| v + 1.0 + MARKER_GROWTH),
            part,
        );
    }
}

fn middle(block: [f64; 3]) -> [f64; 3] {
    block.map(|v| v + 0.5)
}

/// The positions of the grid lines strictly between `low` and `high`.
fn grid_steps(low: f64, high: f64, spacing: f64) -> impl Iterator<Item = f64> {
    let step = spacing * ((high - low) / (spacing * MAX_GRID_STEPS)).ceil().max(1.0);
    (1..)
        .map(move |k| low + f64::from(k) * step)
        .take_while(move |at| *at < high)
}

fn cuboid(out: &mut Lines, corners: &[Option<[f64; 3]>; 2], grid: Option<f64>) {
    for (corner, part) in corners.iter().zip([Part::First, Part::Second]) {
        if let Some(block) = corner {
            out.marker(*block, part);
        }
    }
    let [Some(a), Some(b)] = corners else {
        return;
    };
    let min: [f64; 3] = std::array::from_fn(|i| a[i].min(b[i]));
    let max: [f64; 3] = std::array::from_fn(|i| a[i].max(b[i]) + 1.0);
    out.boxed(min, max, Part::Outline);
    let Some(spacing) = grid else {
        return;
    };
    // A loop around the box at each step of each axis draws the grid of every face.
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for at in grid_steps(min[axis], max[axis], spacing) {
            let corner = |high_u: bool, high_v: bool| {
                let mut point = [0.0; 3];
                point[axis] = at;
                point[u] = if high_u { max[u] } else { min[u] };
                point[v] = if high_v { max[v] } else { min[v] };
                point
            };
            out.closed(
                &[
                    corner(false, false),
                    corner(true, false),
                    corner(true, true),
                    corner(false, true),
                ],
                Part::Grid,
            );
        }
    }
}

fn polygon(
    out: &mut Lines,
    points: &[Option<[f64; 2]>],
    heights: Option<[f64; 2]>,
    grid: Option<f64>,
) {
    let columns: Vec<[f64; 2]> = points.iter().flatten().copied().collect();
    let Some([low, high]) = heights else {
        return;
    };
    for [x, z] in &columns {
        out.marker([*x, low, *z], Part::Point);
    }
    let high = high + 1.0;
    let ring =
        |y: f64| -> Vec<[f64; 3]> { columns.iter().map(|[x, z]| [x + 0.5, y, z + 0.5]).collect() };
    let (bottom, top) = (ring(low), ring(high));
    for (from, to) in bottom.iter().zip(&top) {
        out.push(*from, *to, Part::Outline);
    }
    out.closed(&bottom, Part::Outline);
    out.closed(&top, Part::Outline);
    if let Some(spacing) = grid {
        let rings = MAX_POLYGON_GRID / columns.len().max(1);
        for y in grid_steps(low, high, spacing).take(rings) {
            out.closed(&ring(y), Part::Grid);
        }
    }
}

/// A ring around `centre` in the plane of the axes `u` and `v`.
fn ellipse(out: &mut Lines, centre: [f64; 3], u: (usize, f64), v: (usize, f64), part: Part) {
    let corners: [[f64; 3]; RING] = std::array::from_fn(|i| {
        let (sin, cos) = (TAU * i as f64 / RING as f64).sin_cos();
        let mut point = centre;
        point[u.0] += u.1 * cos;
        point[v.0] += v.1 * sin;
        point
    });
    out.closed(&corners, part);
}

fn ellipsoid(out: &mut Lines, centre: [f64; 3], radii: [f64; 3], grid: Option<f64>) {
    out.marker(centre.map(|v| v - 0.5), Part::First);
    for (u, v) in [(0, 1), (0, 2), (2, 1)] {
        ellipse(out, centre, (u, radii[u]), (v, radii[v]), Part::Outline);
    }
    let Some(spacing) = grid else {
        return;
    };
    // Horizontal rings above and below the equator, shrinking towards the poles.
    let [rx, ry, rz] = radii;
    for height in grid_steps(0.0, ry, spacing).take(MAX_GRID_STEPS as usize) {
        let shrink = (1.0 - (height / ry).powi(2)).sqrt();
        for sign in [1.0, -1.0] {
            let at = [centre[0], centre[1] + sign * height, centre[2]];
            ellipse(out, at, (0, rx * shrink), (2, rz * shrink), Part::Grid);
        }
    }
}

fn cylinder(
    out: &mut Lines,
    [x, z]: [f64; 2],
    [rx, rz]: [f64; 2],
    [low, high]: [f64; 2],
    grid: Option<f64>,
) {
    out.marker([x - 0.5, low, z - 0.5], Part::First);
    for y in [low, high] {
        ellipse(out, [x, y, z], (0, rx), (2, rz), Part::Outline);
    }
    for i in 0..CYLINDER_UPRIGHTS {
        let (sin, cos) = (TAU * i as f64 / CYLINDER_UPRIGHTS as f64).sin_cos();
        let (px, pz) = (x + rx * cos, z + rz * sin);
        out.push([px, low, pz], [px, high, pz], Part::Outline);
    }
    if let Some(spacing) = grid {
        for y in grid_steps(low, high, spacing) {
            ellipse(out, [x, y, z], (0, rx), (2, rz), Part::Grid);
        }
    }
}

fn convex(out: &mut Lines, points: &[Option<[f64; 3]>], faces: &[Vec<usize>]) {
    for block in points.iter().flatten() {
        out.marker(*block, Part::Point);
    }
    // Neighbouring faces share their edges: each is drawn once.
    let mut edges: Vec<(usize, usize)> = faces
        .iter()
        .flat_map(|face| {
            face.iter().enumerate().map(|(i, a)| {
                let b = face[(i + 1) % face.len()];
                (b.min(*a), b.max(*a))
            })
        })
        .filter(|(a, b)| a != b)
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let at = |i: usize| points.get(i).copied().flatten().map(middle);
    for (a, b) in edges {
        if let (Some(from), Some(to)) = (at(a), at(b)) {
            out.push(from, to, Part::Outline);
        }
    }
}
