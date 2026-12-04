// SPDX-License-Identifier: MIT OR Apache-2.0

use super::protocol::{MAX_COORDINATE, MAX_HEIGHT, MAX_MESSAGE_BYTES, MAX_POINTS, MAX_RADIUS};
use super::*;

fn read(text: &str) -> Result<Message, CuiError> {
    parse(text.as_bytes())
}

fn selected(messages: &[&str]) -> Selection {
    let mut selection = Selection::None;
    for text in messages {
        selection.apply(read(text).expect(text));
    }
    selection
}

fn count(lines: &[Segment], part: Part) -> usize {
    lines.iter().filter(|line| line.part == part).count()
}

/// The smallest and largest corner of the segments of `part`.
fn bounds(lines: &[Segment], part: Part) -> ([f32; 3], [f32; 3]) {
    let ends = lines
        .iter()
        .filter(|line| line.part == part)
        .flat_map(|line| [line.from, line.to]);
    ends.fold(([f32::MAX; 3], [f32::MIN; 3]), |(low, high), end| {
        (
            std::array::from_fn(|i| low[i].min(end[i])),
            std::array::from_fn(|i| high[i].max(end[i])),
        )
    })
}

#[test]
fn every_message_type_is_read() {
    assert_eq!(read("s|cuboid"), Ok(Message::Shape(Shape::Cuboid)));
    assert_eq!(read("s|extend"), Ok(Message::Shape(Shape::Cuboid)));
    assert_eq!(read("s|polygon2d"), Ok(Message::Shape(Shape::Polygon)));
    assert_eq!(read("s|ellipsoid"), Ok(Message::Shape(Shape::Ellipsoid)));
    assert_eq!(read("s|cylinder"), Ok(Message::Shape(Shape::Cylinder)));
    assert_eq!(read("s|polyhedron"), Ok(Message::Shape(Shape::Convex)));
    assert_eq!(
        read("p|1|10|64|-3|120"),
        Ok(Message::Point {
            index: 1,
            at: [10.0, 64.0, -3.0]
        })
    );
    assert_eq!(
        read("p2|3|10|-3|-1"),
        Ok(Message::Point2 {
            index: 3,
            at: [10.0, -3.0]
        })
    );
    assert_eq!(
        read("mm|60|70"),
        Ok(Message::MinMax {
            min: 60.0,
            max: 70.0
        })
    );
    assert_eq!(
        read("e|0|1|2|3"),
        Ok(Message::EllipsoidCentre([1.0, 2.0, 3.0]))
    );
    assert_eq!(
        read("e|1|4|5|6"),
        Ok(Message::EllipsoidRadii([4.0, 5.0, 6.0]))
    );
    assert_eq!(
        read("cyl|1|2|3|4.0|5.0"),
        Ok(Message::Cylinder {
            centre: [1.0, 2.0, 3.0],
            radii: [4.0, 5.0]
        })
    );
    assert_eq!(read("poly|0|1|2"), Ok(Message::Face(vec![0, 1, 2])));
    assert_eq!(
        read("col|#ff0000|#00ff00|#0000ff|#ffffff"),
        Ok(Message::Look)
    );
    assert_eq!(read("grid|2.0|cull"), Ok(Message::Look));
}

#[test]
fn bad_input_is_an_error_and_never_a_panic() {
    for missing in [
        "s",
        "s|",
        "p|0|1|2",
        "p2|0|1",
        "mm|1",
        "e|0|1",
        "e",
        "cyl|1|2|3|4",
        "poly|0|1",
        "col",
    ] {
        assert!(read(missing).is_err(), "{missing}");
    }
    for text in [
        "p|0|a|2|3",
        "p|x|1|2|3",
        "p|-1|1|2|3",
        "mm|NaN|2",
        "cyl|1|2|3|inf|1",
    ] {
        assert!(matches!(read(text), Err(CuiError::NotANumber(_))), "{text}");
    }
    assert!(matches!(read("zz|1"), Err(CuiError::UnknownType(_))));
    assert!(matches!(read(""), Err(CuiError::UnknownType(_))));
    assert!(matches!(read("s|blob"), Err(CuiError::UnknownShape(_))));
    assert_eq!(read("e|2|1|2|3"), Err(CuiError::Index));
    assert_eq!(read(&format!("p|{MAX_POINTS}|1|2|3")), Err(CuiError::Index));
    assert_eq!(
        read(&format!("poly{}", "|1".repeat(17))),
        Err(CuiError::Index)
    );
    assert_eq!(
        read(&"p".repeat(MAX_MESSAGE_BYTES + 1)),
        Err(CuiError::TooLong)
    );
    assert_eq!(parse(&[0xff, 0xfe]), Err(CuiError::NotText));
}

#[test]
fn huge_values_are_clamped() {
    assert_eq!(
        read("p|0|1e300|-1e300|99999999999"),
        Ok(Message::Point {
            index: 0,
            at: [MAX_COORDINATE, -MAX_HEIGHT, MAX_COORDINATE]
        })
    );
    assert_eq!(
        read("e|1|1e9|-5|1"),
        Ok(Message::EllipsoidRadii([MAX_RADIUS, 0.0, 1.0]))
    );
}

#[test]
fn the_largest_selections_stay_within_the_line_budget() {
    let far = selected(&["s|cuboid", "p|0|-3e7|-4096|-3e7", "p|1|3e7|4096|3e7"]);
    assert!(segments(&far, Some(1.0)).len() < MAX_SEGMENTS);

    let round = selected(&["s|ellipsoid", "e|0|0|0|0", "e|1|1024|1024|1024"]);
    assert!(segments(&round, Some(1.0)).len() <= MAX_SEGMENTS);

    let mut polygon = selected(&["s|polygon2d", "mm|-4096|4096"]);
    for i in 0..MAX_POINTS {
        polygon.apply(read(&format!("p2|{i}|{i}|{i}|0")).expect("a point"));
    }
    let lines = segments(&polygon, Some(1.0));
    assert!(lines.len() <= MAX_SEGMENTS);
    assert_eq!(count(&lines, Part::Outline), 3 * MAX_POINTS, "never cut");
}

#[test]
fn a_cuboid_is_a_box_with_its_corners_and_a_grid() {
    let selection = selected(&["s|cuboid", "p|0|2|64|2|-1", "p|1|0|65|0|18"]);
    let lines = segments(&selection, None);
    assert_eq!(count(&lines, Part::Outline), 12);
    assert_eq!(count(&lines, Part::First), 12);
    assert_eq!(count(&lines, Part::Second), 12);
    assert_eq!(
        bounds(&lines, Part::Outline),
        ([0.0, 64.0, 0.0], [3.0, 66.0, 3.0])
    );
    // 3 x 2 x 3 blocks: 2 + 1 + 2 loops of four lines.
    assert_eq!(count(&segments(&selection, Some(1.0)), Part::Grid), 20);
    assert_eq!(count(&segments(&selection, Some(2.0)), Part::Grid), 8);
}

#[test]
fn one_corner_shows_its_marker_alone() {
    let lines = segments(&selected(&["s|cuboid", "p|0|1|2|3|-1"]), Some(1.0));
    assert_eq!(lines.len(), 12);
    assert_eq!(count(&lines, Part::First), 12);
}

#[test]
fn a_polygon_is_a_prism_between_its_heights() {
    let selection = selected(&[
        "s|polygon2d",
        "p2|0|0|0|-1",
        "p2|1|4|0|-1",
        "p2|2|0|4|-1",
        "mm|60|63",
    ]);
    let lines = segments(&selection, None);
    assert_eq!(count(&lines, Part::Outline), 9);
    assert_eq!(count(&lines, Part::Point), 36);
    assert_eq!(
        bounds(&lines, Part::Outline),
        ([0.5, 60.0, 0.5], [4.5, 64.0, 4.5])
    );
    assert_eq!(count(&segments(&selection, Some(1.0)), Part::Grid), 9);
}

#[test]
fn an_ellipsoid_is_three_rings_around_its_centre() {
    let selection = selected(&["s|ellipsoid", "e|0|0|64|0", "e|1|3|2|5"]);
    let lines = segments(&selection, None);
    assert_eq!(count(&lines, Part::Outline), 3 * 64);
    assert_eq!(
        bounds(&lines, Part::Outline),
        ([-3.0, 62.0, -5.0], [4.0, 67.0, 6.0])
    );
    // Two rings above and two below the equator (radius 2.5 in y).
    assert_eq!(count(&segments(&selection, Some(1.0)), Part::Grid), 4 * 64);
}

#[test]
fn a_cylinder_is_two_rings_and_uprights() {
    let selection = selected(&["s|cylinder", "cyl|0|60|0|2.0|3.0", "mm|60|62"]);
    let lines = segments(&selection, None);
    assert_eq!(count(&lines, Part::Outline), 2 * 64 + 16);
    assert_eq!(
        bounds(&lines, Part::Outline),
        ([-2.0, 60.0, -3.0], [3.0, 63.0, 4.0])
    );
    assert_eq!(count(&segments(&selection, Some(1.0)), Part::Grid), 2 * 64);
}

#[test]
fn a_convex_selection_draws_each_edge_of_its_faces_once() {
    let mut selection = selected(&[
        "s|polyhedron",
        "p|0|0|0|0|4",
        "p|1|4|0|0|4",
        "p|2|0|4|0|4",
        "p|3|0|0|4|4",
        "poly|0|1|2",
        "poly|0|1|3",
        "poly|0|2|3",
        "poly|1|2|3",
    ]);
    let lines = segments(&selection, Some(1.0));
    assert_eq!(count(&lines, Part::Outline), 6);
    assert_eq!(count(&lines, Part::Point), 48);
    // A new description from point 0 drops the old hull.
    selection.apply(read("p|0|0|0|0|1").expect("a point"));
    assert_eq!(count(&segments(&selection, None), Part::Outline), 0);
    // A face that names a missing point draws only the edges it can.
    selection.apply(read("poly|0|900|901").expect("a face"));
    assert_eq!(count(&segments(&selection, None), Part::Outline), 0);
}

#[test]
fn a_new_shape_clears_the_selection_and_a_stray_message_changes_nothing() {
    let mut selection = Selection::None;
    assert!(!selection.apply(read("p|0|1|2|3|-1").expect("a point")));
    assert!(selection.apply(read("s|cuboid").expect("a shape")));
    assert!(selection.apply(read("p|0|1|2|3|-1").expect("a point")));
    assert!(!selection.apply(read("p|0|1|2|3|-1").expect("the same")));
    assert!(!selection.apply(read("mm|1|2").expect("not for a cuboid")));
    assert!(!selection.apply(read("p|7|1|2|3|-1").expect("no third corner")));
    assert!(selection.apply(read("s|cuboid").expect("cleared")));
    assert_eq!(segments(&selection, Some(1.0)), []);
}
