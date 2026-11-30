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
//! only reveals more. The result is cached until the camera changes section or
//! a mesh is uploaded or removed.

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

/// What the fill was computed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key {
    camera: (i32, i32, i32),
    reach: i32,
    version: u64,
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
    /// Faces each section was already left by (a bit per face), so each face
    /// of a section is crossed once; indexed column, then section.
    taken: Vec<u8>,
    /// Sections to leave, by grid cell `(dx, section, dz)`, and the faces to
    /// leave them by. A stack: what is reached does not depend on the order.
    pending: Vec<((i32, i32, i32), u8)>,
    /// The connectivity of each section (`None`: its chunk has no mesh),
    /// indexed column, then section; kept so a fill does not allocate.
    known: Vec<Option<Connectivity>>,
}

impl CaveGraph {
    /// Recomputes the visible sections for a camera at block `camera`, only when
    /// the camera section, `reach` (in chunks) or `version` (bumped when meshes
    /// change) changed. `connectivity` answers for a chunk or `None` when it has
    /// no mesh (treated as open).
    pub fn update<'a>(
        &mut self,
        camera: (f64, f64, f64),
        reach: i32,
        version: u64,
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
            version,
        };
        if self.key != Some(key) {
            self.fill(start, reach, &connectivity);
            self.key = Some(key);
        }
    }

    /// The visible sections of chunk `pos` (bit `s` = section `s`); `0` outside
    /// the square or when nothing of it can be seen.
    pub fn mask(&self, pos: ChunkPos) -> u16 {
        let (dx, dz) = (pos.x - self.corner.0, pos.z - self.corner.1);
        if (0..self.side).contains(&dx) && (0..self.side).contains(&dz) {
            self.visible[(dz * self.side + dx) as usize]
        } else {
            0
        }
    }

    fn fill<'a>(
        &mut self,
        start: (i32, i32, i32),
        reach: i32,
        connectivity: &impl Fn(ChunkPos) -> Option<&'a [Connectivity; SECTIONS]>,
    ) {
        self.side = 2 * reach + 1;
        self.corner = (start.0 - reach, start.2 - reach);
        let columns = (self.side * self.side) as usize;
        self.visible.clear();
        self.visible.resize(columns, 0);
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
        self.enter((reach, start.1, reach), None);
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
                    self.enter(next, Some(face ^ 1));
                }
            }
        }
    }

    /// Enters the section at grid cell `at` by face `entry` (`None`: the
    /// camera section, left through any face). Marks it visible and queues
    /// the faces this entry opens that no earlier entry took: a fully open
    /// section is queued once, not once per face it is entered by.
    fn enter(&mut self, at: (i32, i32, i32), entry: Option<usize>) {
        let column = (at.2 * self.side + at.0) as usize;
        let index = column * SECTIONS + at.1 as usize;
        let here = self.known[index];
        if here.is_some() {
            self.visible[column] |= 1 << at.1;
        }
        let exits = match (here, entry) {
            (Some(conn), Some(entry)) => conn.exits(entry),
            _ => ALL_FACES,
        };
        let new = exits & !self.taken[index];
        if new != 0 {
            self.taken[index] |= new;
            self.pending.push((at, new));
        }
    }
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
        graph.update(camera, 3, 1, |pos| map.get(&pos));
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
            graph.update((8.0, f64::from(y) * 16.0 + 8.0, 8.0), reach, 1, |pos| {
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
    fn the_result_is_cached_until_the_inputs_change() {
        let map = world(&[]);
        let mut graph = CaveGraph::default();
        let calls = std::cell::Cell::new(0);
        let mut run = |camera: (f64, f64, f64), version| {
            graph.update(camera, 3, version, |pos| {
                calls.set(calls.get() + 1);
                map.get(&pos)
            });
        };
        run((8.0, 8.0, 8.0), 1);
        let first = calls.get();
        run((9.0, 9.0, 9.0), 1);
        assert_eq!(calls.get(), first, "same section, same version");
        run((8.0, 8.0, 8.0), 2);
        assert!(calls.get() > first, "a new version refills");
        let second = calls.get();
        run((24.0, 8.0, 8.0), 2);
        assert!(calls.get() > second, "a new camera section refills");
    }
}
