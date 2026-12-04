// SPDX-License-Identifier: MIT OR Apache-2.0

//! The text messages of the `WECUI` channel: a type and its fields separated by
//! `|` (`docs/sources.md`).
//!
//! The text comes from the server: every field is checked, coordinates and radii
//! are clamped and point numbers are bounded, so no message can make the client
//! build a huge mesh.

use thiserror::Error;

/// The longest message read.
pub const MAX_MESSAGE_BYTES: usize = 1024;
/// The most points of a polygon or convex selection.
pub const MAX_POINTS: usize = 1024;
/// The most vertices of one face of a convex selection.
pub const MAX_FACE_VERTICES: usize = 16;
/// The largest horizontal coordinate: the edge of a 1.8 world.
pub const MAX_COORDINATE: f64 = 30_000_000.0;
/// The largest height, far above and below the 256 blocks of a 1.8 world.
pub const MAX_HEIGHT: f64 = 4096.0;
/// The largest radius of an ellipsoid or a cylinder, in blocks.
pub const MAX_RADIUS: f64 = 1024.0;

/// The kind of a selection (`//sel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Two corners (`//sel cuboid`, and `extend`, which the server names alike).
    Cuboid,
    /// A polygon extruded between two heights.
    Polygon,
    /// A centre and three radii.
    Ellipsoid,
    /// A centre, two radii and two heights.
    Cylinder,
    /// A convex polyhedron.
    Convex,
}

/// One message of the server.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// `s|shape`: a new, empty selection.
    Shape(Shape),
    /// `p|index|x|y|z|volume`: a corner or a vertex.
    Point {
        /// Which point.
        index: usize,
        /// Its block.
        at: [f64; 3],
    },
    /// `p2|index|x|z|area`: a vertex of a polygon.
    Point2 {
        /// Which point.
        index: usize,
        /// Its column.
        at: [f64; 2],
    },
    /// `mm|min|max`: the heights of a polygon or a cylinder.
    MinMax {
        /// The lowest block.
        min: f64,
        /// The highest block.
        max: f64,
    },
    /// `e|0|x|y|z`: the centre block of an ellipsoid.
    EllipsoidCentre([f64; 3]),
    /// `e|1|rx|ry|rz`: its radii, without the half block of the centre.
    EllipsoidRadii([f64; 3]),
    /// `cyl|x|y|z|rx|rz`: the centre block and radii of a cylinder.
    Cylinder {
        /// The centre block.
        centre: [f64; 3],
        /// The radii in x and z, without the half block of the centre.
        radii: [f64; 2],
    },
    /// `poly|a|b|c...`: one face of a convex selection, as point indices.
    Face(Vec<usize>),
    /// `col|...` (the server's colours) or `grid|...` (its grid): understood
    /// and ignored, the player's own options decide the look.
    Look,
}

/// Why a message was dropped.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CuiError {
    /// Not UTF-8 text.
    #[error("the message is not UTF-8 text")]
    NotText,
    /// Longer than [`MAX_MESSAGE_BYTES`].
    #[error("the message is too long")]
    TooLong,
    /// A type this client does not know.
    #[error("unknown message type `{0}`")]
    UnknownType(String),
    /// A shape this client does not know.
    #[error("unknown selection shape `{0}`")]
    UnknownShape(String),
    /// A field is missing.
    #[error("a field is missing")]
    Missing,
    /// A field is not a finite number.
    #[error("`{0}` is not a number")]
    NotANumber(String),
    /// A point or face index out of bounds.
    #[error("index out of bounds")]
    Index,
}

/// Reads the payload of one `WECUI` plugin message.
///
/// # Errors
///
/// [`CuiError`] for anything that is not a message described by [`Message`].
pub fn parse(payload: &[u8]) -> Result<Message, CuiError> {
    if payload.len() > MAX_MESSAGE_BYTES {
        return Err(CuiError::TooLong);
    }
    let text = std::str::from_utf8(payload).map_err(|_| CuiError::NotText)?;
    let mut fields = text.split('|');
    let kind = fields.next().unwrap_or_default();
    let mut fields = Fields(fields);
    Ok(match kind {
        "s" => Message::Shape(match fields.text()? {
            "cuboid" | "extend" => Shape::Cuboid,
            "polygon2d" => Shape::Polygon,
            "ellipsoid" => Shape::Ellipsoid,
            "cylinder" => Shape::Cylinder,
            "polyhedron" => Shape::Convex,
            other => return Err(CuiError::UnknownShape(other.to_owned())),
        }),
        "p" => Message::Point {
            index: fields.index()?,
            at: fields.block()?,
        },
        "p2" => Message::Point2 {
            index: fields.index()?,
            at: [fields.horizontal()?, fields.horizontal()?],
        },
        "mm" => Message::MinMax {
            min: fields.height()?,
            max: fields.height()?,
        },
        "e" => match fields.text()? {
            "0" => Message::EllipsoidCentre(fields.block()?),
            "1" => Message::EllipsoidRadii([fields.radius()?, fields.radius()?, fields.radius()?]),
            _ => return Err(CuiError::Index),
        },
        "cyl" => Message::Cylinder {
            centre: fields.block()?,
            radii: [fields.radius()?, fields.radius()?],
        },
        "poly" => {
            let mut face = Vec::new();
            for field in fields.0 {
                if face.len() == MAX_FACE_VERTICES {
                    return Err(CuiError::Index);
                }
                face.push(index(field)?);
            }
            if face.len() < 3 {
                return Err(CuiError::Missing);
            }
            Message::Face(face)
        }
        "col" | "grid" => {
            fields.text()?;
            Message::Look
        }
        other => return Err(CuiError::UnknownType(other.to_owned())),
    })
}

/// The fields after the type.
struct Fields<'a>(std::str::Split<'a, char>);

impl<'a> Fields<'a> {
    fn text(&mut self) -> Result<&'a str, CuiError> {
        self.0
            .next()
            .filter(|field| !field.is_empty())
            .ok_or(CuiError::Missing)
    }

    fn clamped(&mut self, min: f64, max: f64) -> Result<f64, CuiError> {
        let field = self.text()?;
        field
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(min, max))
            .ok_or_else(|| CuiError::NotANumber(field.to_owned()))
    }

    fn horizontal(&mut self) -> Result<f64, CuiError> {
        self.clamped(-MAX_COORDINATE, MAX_COORDINATE)
    }

    fn height(&mut self) -> Result<f64, CuiError> {
        self.clamped(-MAX_HEIGHT, MAX_HEIGHT)
    }

    fn radius(&mut self) -> Result<f64, CuiError> {
        self.clamped(0.0, MAX_RADIUS)
    }

    fn block(&mut self) -> Result<[f64; 3], CuiError> {
        Ok([self.horizontal()?, self.height()?, self.horizontal()?])
    }

    fn index(&mut self) -> Result<usize, CuiError> {
        index(self.text()?)
    }
}

fn index(field: &str) -> Result<usize, CuiError> {
    let value: usize = field
        .parse()
        .map_err(|_| CuiError::NotANumber(field.to_owned()))?;
    if value < MAX_POINTS {
        Ok(value)
    } else {
        Err(CuiError::Index)
    }
}
