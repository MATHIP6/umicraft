// SPDX-License-Identifier: MIT OR Apache-2.0

//! The selection the messages of the server build up.

use super::protocol::{Message, Shape, MAX_POINTS};

/// The most faces of a convex selection (a hull of [`MAX_POINTS`] points has
/// twice as many triangles).
const MAX_FACES: usize = 2 * MAX_POINTS;

/// What is selected, as far as the server has said.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Selection {
    /// Nothing.
    #[default]
    None,
    /// The two corners of a box.
    Cuboid([Option<[f64; 3]>; 2]),
    /// A polygon between two heights.
    Polygon {
        /// The columns of its vertices, by index.
        points: Vec<Option<[f64; 2]>>,
        /// The lowest and highest block.
        heights: Option<[f64; 2]>,
    },
    /// An ellipsoid.
    Ellipsoid {
        /// The centre block.
        centre: Option<[f64; 3]>,
        /// The radii, without the half block of the centre.
        radii: Option<[f64; 3]>,
    },
    /// A cylinder.
    Cylinder {
        /// The centre block and the radii in x and z.
        base: Option<([f64; 3], [f64; 2])>,
        /// The lowest and highest block.
        heights: Option<[f64; 2]>,
    },
    /// A convex polyhedron.
    Convex {
        /// The blocks of its vertices, by index.
        points: Vec<Option<[f64; 3]>>,
        /// Its faces, as indices in `points`.
        faces: Vec<Vec<usize>>,
    },
}

impl Selection {
    /// Takes in one message. A message that does not fit the current shape is
    /// ignored. Returns whether the selection changed.
    pub fn apply(&mut self, message: Message) -> bool {
        let before_none = *self == Self::None;
        match (self, message) {
            (this, Message::Shape(shape)) => {
                let empty = Self::empty(shape);
                let changed = *this != empty || before_none;
                *this = empty;
                changed
            }
            (Self::Cuboid(corners), Message::Point { index, at }) => corners
                .get_mut(index)
                .is_some_and(|corner| replace(corner, Some(at))),
            (Self::Polygon { points, .. }, Message::Point2 { index, at }) => {
                set_at(points, index, at)
            }
            (
                Self::Polygon { heights, .. } | Self::Cylinder { heights, .. },
                Message::MinMax { min, max },
            ) => replace(heights, Some([min.min(max), min.max(max)])),
            (Self::Ellipsoid { centre, .. }, Message::EllipsoidCentre(at)) => {
                replace(centre, Some(at))
            }
            (Self::Ellipsoid { radii, .. }, Message::EllipsoidRadii(to)) => {
                replace(radii, Some(to))
            }
            (Self::Cylinder { base, .. }, Message::Cylinder { centre, radii }) => {
                replace(base, Some((centre, radii)))
            }
            (Self::Convex { points, faces }, Message::Point { index, at }) => {
                // The server describes the whole hull again from point 0.
                if index == 0 {
                    points.clear();
                    faces.clear();
                }
                set_at(points, index, at)
            }
            (Self::Convex { faces, .. }, Message::Face(face)) => {
                let room = faces.len() < MAX_FACES;
                if room {
                    faces.push(face);
                }
                room
            }
            _ => false,
        }
    }

    fn empty(shape: Shape) -> Self {
        match shape {
            Shape::Cuboid => Self::Cuboid([None; 2]),
            Shape::Polygon => Self::Polygon {
                points: Vec::new(),
                heights: None,
            },
            Shape::Ellipsoid => Self::Ellipsoid {
                centre: None,
                radii: None,
            },
            Shape::Cylinder => Self::Cylinder {
                base: None,
                heights: None,
            },
            Shape::Convex => Self::Convex {
                points: Vec::new(),
                faces: Vec::new(),
            },
        }
    }
}

fn replace<T: PartialEq>(slot: &mut T, value: T) -> bool {
    let changed = *slot != value;
    *slot = value;
    changed
}

/// Sets `points[index]`; the parser keeps `index` under [`MAX_POINTS`].
fn set_at<T: PartialEq + Clone>(points: &mut Vec<Option<T>>, index: usize, at: T) -> bool {
    if index >= MAX_POINTS {
        return false;
    }
    if index >= points.len() {
        points.resize(index + 1, None);
    }
    replace(&mut points[index], Some(at))
}
