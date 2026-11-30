// SPDX-License-Identifier: MIT OR Apache-2.0

//! Cave culling: which 16³ sections the camera can possibly see (F2-3d,
//! ADR-0062).
//!
//! A flood fill from the camera section. It crosses a face of a section only if
//! the section's [`Connectivity`] joins the face the fill entered by to that face
//! (the camera section may be left through any face). Each face of a section is
//! crossed once, whichever entry opened it, so a section visible through a side
//! door is not lost because a first path was closed, and an open section is not
//! walked again for every face it is entered by. Missing chunks are open.
//!
//! The fill is not limited by the frustum, which is more conservative than
//! vanilla's `RenderGlobal.setupTerrain`, and does not forbid turning back, which
//! only reveals more.
//!
//! A full fill runs when the camera changes section or the reach changes. A
//! chunk meshed, re-meshed or removed in between is *patched* in (perf 3,
//! P3-1d): what is reached only grows when a path opens, so the fill goes on
//! from the sections of that chunk it had entered, which gives exactly what a
//! new fill would. A path that closes (most often a chunk arriving where a
//! missing, open one was assumed) leaves the larger set in place, which only
//! draws more; after [`REFILL_AFTER_CLOSINGS`] such chunks a full fill tightens
//! it again, so a player who stands still while the world loads keeps the cull.

use umicraft_mesh::visibility::Connectivity;
use umicraft_world::ChunkPos;

use crate::chunk_pass::SECTIONS;

/// The six faces as steps: west, east, down, up, north, south (the order of
/// [`Connectivity`]).
const STEPS: [(i32, i32, i32); 6] = [
    (-1, 0, 0),
    (1, 0, 0),
    (0, -1, 0),
    (0, 1, 0),
    (0, 0, -1),
    (0, 0, 1),
];
/// Every face (a bit per face).
const ALL_FACES: u8 = 0b11_1111;
/// The bit of [`CaveGraph::entered`] for the camera section, entered from
/// nowhere and left through any face.
const FROM_CAMERA: u8 = 1 << 6;
/// Chunks whose new connectivity closed a path, patched in since the last full
/// fill, after which the next update fills again. At one chunk meshed per frame
/// that is a full fill every 32 frames or so while the world loads, instead of
/// one every frame.
pub const REFILL_AFTER_CLOSINGS: u32 = 32;

/// What the last full fill was computed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    camera: (i32, i32, i32),
    reach: i32,
}

/// The cached result of the fill: a mask of visible sections per chunk of the
/// square of `2 * reach + 1` chunks around the camera.
#[derive(Default)]
pub struct CaveGraph {
    /// The visible sections of each chunk of the square, row by row.
    visible: Vec<u16>,
    /// The south-west chunk of the square.
    corner: (i32, i32),
    side: i32,
    key: Option<Key>,
    /// Chunks patched in since the last full fill that closed a path.
    closings: u32,
    /// Faces each section was entered by (a bit per face, [`FROM_CAMERA`] for
    /// the camera section), to know where it leads when its chunk changes;
    /// indexed column, then section.
    entered: Vec<u8>,
    /// Faces each section was already left by (a bit per face), so each face
    /// of a section is crossed once; indexed like `entered`.
    taken: Vec<u8>,
    /// Sections to leave, by grid cell `(dx, section, dz)`, and the faces to
    /// leave them by. A stack: what is reached does not depend on the order.
    pending: Vec<((i32, i32, i32), u8)>,
    /// The connectivity of each section (`None`: its chunk has no mesh),
    /// indexed like `entered`; kept so a fill does not allocate.
    known: Vec<Option<Connectivity>>,
}

impl CaveGraph {
    /// Brings the visible sections up to date for a camera at block `camera`
    /// and `reach` (in chunks). Fills again when the camera section or `reach`
    /// changed, after [`Self::invalidate`], or after [`REFILL_AFTER_CLOSINGS`]
    /// closing changes; otherwise patches in each chunk of `changed` (meshed,
    /// re-meshed or removed since the last update). `connectivity` answers for
    /// a chunk, or `None` when it has no mesh (treated as open).
    pub fn update<'a>(
        &mut self,
        camera: (f64, f64, f64),
        reach: i32,
        changed: &[ChunkPos],
        connectivity: impl Fn(ChunkPos) -> Option<&'a [Connectivity; SECTIONS]>,
    ) {
        let section_of = |value: f64| (value / 16.0).floor() as i32;
        let start = (
            section_of(camera.0),
            section_of(camera.1).clamp(0, SECTIONS as i32 - 1),
            section_of(camera.2),
        );
        let key = Key {
            camera: start,
            reach,
        };
        if self.key != Some(key) || self.closings >= REFILL_AFTER_CLOSINGS {
            self.fill(start, reach, &connectivity);
            self.key = Some(key);
            return;
        }
        for &pos in changed {
            self.patch(pos, connectivity(pos));
        }
    }

    /// Makes the next [`Self::update`] fill from scratch: for changes it will
    /// not be told about, such as every mesh dropped at once.
    pub fn invalidate(&mut self) {
        self.key = None;
    }

    /// The visible sections of chunk `pos` (bit `s` = section `s`); `0` outside
    /// the square or when nothing of it can be seen.
    pub fn mask(&self, pos: ChunkPos) -> u16 {
        self.column(pos).map_or(0, |column| self.visible[column])
    }

    /// The index of chunk `pos` in the square, if it is inside.
    fn column(&self, pos: ChunkPos) -> Option<usize> {
        let (dx, dz) = (pos.x - self.corner.0, pos.z - self.corner.1);
        let inside = (0..self.side).contains(&dx) && (0..self.side).contains(&dz);
        inside.then_some((dz * self.side + dx) as usize)
    }

    fn fill<'a>(
        &mut self,
        start: (i32, i32, i32),
        reach: i32,
        connectivity: &impl Fn(ChunkPos) -> Option<&'a [Connectivity; SECTIONS]>,
    ) {
        self.side = 2 * reach + 1;
        self.corner = (start.0 - reach, start.2 - reach);
        self.closings = 0;
        let columns = (self.side * self.side) as usize;
        self.visible.clear();
        self.visible.resize(columns, 0);
        self.entered.clear();
        self.entered.resize(columns * SECTIONS, 0);
        self.taken.clear();
        self.taken.resize(columns * SECTIONS, 0);
        self.pending.clear();
        // One lookup per chunk, not per section.
        self.known.clear();
        for index in 0..self.side * self.side {
            let (dx, dz) = (index % self.side, index / self.side);
            match connectivity(ChunkPos::new(self.corner.0 + dx, self.corner.1 + dz)) {
                Some(all) => self.known.extend(all.iter().copied().map(Some)),
                None => self.known.extend([None; SECTIONS]),
            }
        }
        self.enter((reach, start.1, reach), FROM_CAMERA);
        self.spread();
    }

    /// Replaces the connectivity of chunk `pos` and goes on with the fill from
    /// its sections that were entered, through the faces the new connectivity
    /// opens. Faces the old one opened stay taken (see the module overview).
    fn patch(&mut self, pos: ChunkPos, now: Option<&[Connectivity; SECTIONS]>) {
        let Some(column) = self.column(pos) else {
            return;
        };
        let (dx, dz) = ((column as i32) % self.side, (column as i32) / self.side);
        let mut closed = false;
        for section in 0..SECTIONS {
            let index = column * SECTIONS + section;
            let (before, after) = (self.known[index], now.map(|all| all[section]));
            if before == after {
                continue;
            }
            closed |= closes(before, after);
            self.known[index] = after;
            if self.entered[index] == 0 {
                continue;
            }
            match after {
                Some(_) => self.visible[column] |= 1 << section,
                None => self.visible[column] &= !(1 << section),
            }
            let exits = exits(after, self.entered[index]);
            self.leave((dx, section as i32, dz), index, exits);
        }
        if closed {
            self.closings += 1;
        }
        self.spread();
    }

    /// Enters the section at grid cell `at` by `entry` (a face bit, or
    /// [`FROM_CAMERA`]). Marks it visible and queues the faces this entry
    /// opens that no earlier entry took: a fully open section is queued once,
    /// not once per face it is entered by.
    fn enter(&mut self, at: (i32, i32, i32), entry: u8) {
        let column = (at.2 * self.side + at.0) as usize;
        let index = column * SECTIONS + at.1 as usize;
        self.entered[index] |= entry;
        let here = self.known[index];
        if here.is_some() {
            self.visible[column] |= 1 << at.1;
        }
        // Earlier entries already queued their exits: only this one's count.
        self.leave(at, index, exits(here, entry));
    }

    /// Queues the faces of `exits` that section `index` (at grid cell `at`)
    /// was not left by yet.
    fn leave(&mut self, at: (i32, i32, i32), index: usize, exits: u8) {
        let new = exits & !self.taken[index];
        if new != 0 {
            self.taken[index] |= new;
            self.pending.push((at, new));
        }
    }

    /// Crosses the queued faces until nothing new is reached.
    fn spread(&mut self) {
        while let Some((at, exits)) = self.pending.pop() {
            for (face, step) in STEPS.iter().enumerate() {
                if exits >> face & 1 == 0 {
                    continue;
                }
                let next = (at.0 + step.0, at.1 + step.1, at.2 + step.2);
                let inside = (0..SECTIONS as i32).contains(&next.1)
                    && (0..self.side).contains(&next.0)
                    && (0..self.side).contains(&next.2);
                if inside {
                    self.enter(next, 1 << (face ^ 1));
                }
            }
        }
    }
}

/// The faces a section with connectivity `here` (`None`: missing, open) can
/// be left by when it was entered by the faces of `entered`.
fn exits(here: Option<Connectivity>, entered: u8) -> u8 {
    match here {
        Some(conn) if entered & FROM_CAMERA == 0 => {
            let (mut all, mut faces) = (0, entered);
            while faces != 0 {
                all |= conn.exits(faces.trailing_zeros() as usize);
                faces &= faces - 1;
            }
            all
        }
        _ => ALL_FACES,
    }
}

/// Whether going from `before` to `after` closes a path: a face that led to
/// another no longer does.
fn closes(before: Option<Connectivity>, after: Option<Connectivity>) -> bool {
    (0..6).any(|face| {
        let open = |conn: Option<Connectivity>| conn.map_or(ALL_FACES, |c| c.exits(face));
        open(before) & !open(after) != 0
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};

    use super::*;

    /// A world of chunks that are all-open except where `closed` says.
    fn world(closed: &[(i32, usize)]) -> HashMap<ChunkPos, [Connectivity; SECTIONS]> {
        let mut map = HashMap::new();
        for x in -4..=4 {
            for z in -4..=4 {
                let mut sections = [Connectivity::OPEN; SECTIONS];
                for &(cx, sy) in closed {
                    if cx == x {
                        sections[sy] = Connectivity::CLOSED;
                    }
                }
                map.insert(ChunkPos::new(x, z), sections);
            }
        }
        map
    }

    fn visible(closed: &[(i32, usize)], camera: (f64, f64, f64)) -> HashMap<ChunkPos, u16> {
        let map = world(closed);
        let mut graph = CaveGraph::default();
        graph.update(camera, 3, &[], |pos| map.get(&pos));
        map.keys()
            .map(|pos| (*pos, graph.mask(*pos)))
            .filter(|(_, mask)| *mask != 0)
            .collect()
    }

    #[test]
    fn an_open_world_shows_every_section_in_reach() {
        let seen = visible(&[], (8.0, 8.0, 8.0));
        assert_eq!(seen[&ChunkPos::new(3, 0)], 0xFFFF);
        assert!(!seen.contains_key(&ChunkPos::new(4, 0)), "beyond the reach");
    }

    #[test]
    fn a_closed_section_is_seen_but_hides_what_is_behind_it() {
        // Every section of the chunks at x = 1 is closed, for every z: the
        // fill cannot go around the wall within the reach of 3.
        let every_section: Vec<(i32, usize)> = (0..16).map(|sy| (1, sy)).collect();
        let seen = visible(&every_section, (8.0, 8.0, 8.0));
        // The closed column is itself reached (its faces are seen)...
        assert!(seen[&ChunkPos::new(1, 0)] != 0);
        // ...but nothing past it.
        assert!(!seen.contains_key(&ChunkPos::new(2, 0)));
        assert!(seen.contains_key(&ChunkPos::new(-1, 0)));
    }

    #[test]
    fn the_camera_section_can_be_left_through_any_face_even_if_closed() {
        let seen = visible(&[(0, 0)], (8.0, 8.0, 8.0));
        assert!(seen.contains_key(&ChunkPos::new(1, 0)));
        assert!(seen.contains_key(&ChunkPos::new(-1, 0)));
    }

    /// The fill as first written (F2-3d): a section is walked once per face
    /// it is entered by. Kept to check the faster fill sees the same.
    fn reference_masks(
        map: &HashMap<ChunkPos, [Connectivity; SECTIONS]>,
        camera: (i32, i32, i32),
        reach: i32,
    ) -> HashMap<ChunkPos, u16> {
        let mut entered = HashMap::new();
        let mut seen: HashMap<ChunkPos, u16> = HashMap::new();
        let mut queue = VecDeque::from([(camera, None::<usize>)]);
        while let Some(((x, y, z), entry)) = queue.pop_front() {
            let here = map.get(&ChunkPos::new(x, z)).map(|all| all[y as usize]);
            if here.is_some() {
                *seen.entry(ChunkPos::new(x, z)).or_default() |= 1 << y;
            }
            for (face, step) in STEPS.iter().enumerate() {
                let open = match (entry, here) {
                    (Some(entry), Some(conn)) => conn.connects(entry, face),
                    _ => true,
                };
                let next = (x + step.0, y + step.1, z + step.2);
                let inside = (0..SECTIONS as i32).contains(&next.1)
                    && (next.0 - camera.0).abs() <= reach
                    && (next.2 - camera.2).abs() <= reach;
                if open && inside && entered.insert((next, face ^ 1), ()).is_none() {
                    queue.push_back((next, Some(face ^ 1)));
                }
            }
        }
        seen
    }

    #[test]
    fn the_fill_sees_what_the_reference_fill_sees_with_partial_connectivity() {
        let mut seed = 0x2545_F491_u32;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        for round in 0..20 {
            let reach = 2 + round % 4;
            let mut map = HashMap::new();
            for x in -reach..=reach {
                for z in -reach..=reach {
                    let mut sections = [Connectivity::OPEN; SECTIONS];
                    for section in &mut sections {
                        *section = match next() % 4 {
                            0 => Connectivity::OPEN,
                            1 => Connectivity::CLOSED,
                            // Any faces joined, even one-way: both fills
                            // must agree on every input, not only real ones.
                            _ => Connectivity::from_exits(std::array::from_fn(|_| {
                                (next() & 0b11_1111) as u8
                            })),
                        };
                    }
                    map.insert(ChunkPos::new(x, z), sections);
                }
            }
            let y = (next() % SECTIONS as u32) as i32;
            let mut graph = CaveGraph::default();
            graph.update((8.0, f64::from(y) * 16.0 + 8.0, 8.0), reach, &[], |pos| {
                map.get(&pos)
            });
            let expected = reference_masks(&map, (0, y, 0), reach);
            for pos in map.keys() {
                let want = expected.get(pos).copied().unwrap_or(0);
                assert_eq!(graph.mask(*pos), want, "round {round}, chunk {pos:?}");
            }
        }
    }

    #[test]
    fn a_full_fill_runs_only_when_the_camera_section_or_the_reach_changes() {
        let map = world(&[]);
        let mut graph = CaveGraph::default();
        let calls = std::cell::Cell::new(0);
        let mut run = |camera: (f64, f64, f64), reach, changed: &[ChunkPos]| {
            calls.set(0);
            graph.update(camera, reach, changed, |pos| {
                calls.set(calls.get() + 1);
                map.get(&pos)
            });
            calls.get()
        };
        assert_eq!(run((8.0, 8.0, 8.0), 3, &[]), 49, "first fill");
        assert_eq!(run((9.0, 9.0, 9.0), 3, &[]), 0, "same section");
        let changed = [ChunkPos::new(1, 0), ChunkPos::new(2, 2)];
        assert_eq!(run((9.0, 9.0, 9.0), 3, &changed), 2, "patched, not filled");
        assert_eq!(run((24.0, 8.0, 8.0), 3, &[]), 49, "new camera section");
        assert_eq!(run((24.0, 8.0, 8.0), 2, &[]), 25, "new reach");
    }

    /// A random world of reach `reach`: open, closed and arbitrary sections.
    fn random_world(
        reach: i32,
        next: &mut impl FnMut() -> u32,
    ) -> HashMap<ChunkPos, [Connectivity; SECTIONS]> {
        let mut map = HashMap::new();
        for x in -reach..=reach {
            for z in -reach..=reach {
                map.insert(ChunkPos::new(x, z), random_column(next));
            }
        }
        map
    }

    fn random_column(next: &mut impl FnMut() -> u32) -> [Connectivity; SECTIONS] {
        std::array::from_fn(|_| match next() % 4 {
            0 => Connectivity::OPEN,
            1 => Connectivity::CLOSED,
            _ => Connectivity::from_exits(std::array::from_fn(|_| (next() & 0b11_1111) as u8)),
        })
    }

    /// The column `column` with every face joined to at least what it was.
    fn opened(
        column: &[Connectivity; SECTIONS],
        next: &mut impl FnMut() -> u32,
    ) -> [Connectivity; SECTIONS] {
        std::array::from_fn(|s| {
            Connectivity::from_exits(std::array::from_fn(|face| {
                column[s].exits(face) | (next() & 0b11_1111) as u8
            }))
        })
    }

    fn xorshift(mut seed: u32) -> impl FnMut() -> u32 {
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        }
    }

    fn masks(graph: &CaveGraph, reach: i32) -> Vec<u16> {
        let mut out = Vec::new();
        for x in -reach..=reach {
            for z in -reach..=reach {
                out.push(graph.mask(ChunkPos::new(x, z)));
            }
        }
        out
    }

    fn fresh(
        map: &HashMap<ChunkPos, [Connectivity; SECTIONS]>,
        camera: (f64, f64, f64),
        reach: i32,
    ) -> Vec<u16> {
        let mut graph = CaveGraph::default();
        graph.update(camera, reach, &[], |pos| map.get(&pos));
        masks(&graph, reach)
    }

    #[test]
    fn a_patch_that_only_opens_paths_gives_what_a_new_fill_gives() {
        let mut next = xorshift(0x1234_5678);
        let (reach, camera) = (3, (8.0, 40.0, 8.0));
        for round in 0..20 {
            let mut map = random_world(reach, &mut next);
            // Some chunks start without a mesh and arrive fully open.
            let missing: Vec<ChunkPos> = map
                .keys()
                .copied()
                .filter(|_| next().is_multiple_of(5))
                .collect();
            for pos in &missing {
                map.remove(pos);
            }
            let mut graph = CaveGraph::default();
            graph.update(camera, reach, &[], |pos| map.get(&pos));
            let mut changed = missing.clone();
            for pos in &missing {
                map.insert(*pos, [Connectivity::OPEN; SECTIONS]);
            }
            for (pos, column) in map.iter_mut() {
                if next().is_multiple_of(3) {
                    *column = opened(column, &mut next);
                    changed.push(*pos);
                }
            }
            graph.update(camera, reach, &changed, |pos| map.get(&pos));
            assert_eq!(graph.closings, 0, "round {round}: nothing closed");
            assert_eq!(
                masks(&graph, reach),
                fresh(&map, camera, reach),
                "round {round}"
            );
        }
    }

    #[test]
    fn a_patch_that_closes_paths_keeps_at_least_what_a_new_fill_sees() {
        let mut next = xorshift(0x0BAD_F00D);
        let (reach, camera) = (3, (8.0, 40.0, 8.0));
        for round in 0..20 {
            let mut map = random_world(reach, &mut next);
            let mut graph = CaveGraph::default();
            graph.update(camera, reach, &[], |pos| map.get(&pos));
            let changed: Vec<ChunkPos> = map
                .keys()
                .copied()
                .filter(|_| next().is_multiple_of(3))
                .collect();
            for pos in &changed {
                map.insert(*pos, random_column(&mut next));
            }
            // A removed chunk is drawn no more, whatever else changed.
            let removed = changed[0];
            map.remove(&removed);
            graph.update(camera, reach, &changed, |pos| map.get(&pos));
            assert_eq!(graph.mask(removed), 0, "round {round}");
            for (patched, new) in masks(&graph, reach)
                .into_iter()
                .zip(fresh(&map, camera, reach))
            {
                assert_eq!(
                    patched & new,
                    new,
                    "round {round}: a section a new fill sees is lost"
                );
            }
        }
    }

    #[test]
    fn enough_closing_patches_bring_a_full_fill() {
        let mut graph = CaveGraph::default();
        let mut map = world(&[]);
        let camera = (8.0, 8.0, 8.0);
        graph.update(camera, 3, &[], |pos| map.get(&pos));
        let order: Vec<ChunkPos> = map
            .keys()
            .copied()
            .filter(|pos| pos.x.abs() <= 3 && pos.z.abs() <= 3)
            .collect();
        for pos in order.iter().take(REFILL_AFTER_CLOSINGS as usize) {
            map.insert(*pos, [Connectivity::CLOSED; SECTIONS]);
            graph.update(camera, 3, &[*pos], |pos| map.get(&pos));
        }
        assert_eq!(graph.closings, REFILL_AFTER_CLOSINGS);
        graph.update(camera, 3, &[], |pos| map.get(&pos));
        assert_eq!(graph.closings, 0, "filled again");
        assert_eq!(masks(&graph, 3), fresh(&map, camera, 3));
    }
}
