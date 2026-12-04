// SPDX-License-Identifier: MIT OR Apache-2.0

//! The ordered list widget of the settings page: one row per item with its
//! column, the colors of its labels and values, up, down and its switch.

use crate::context::Ui;
use crate::geom::Rect;
use crate::modern::theme;
use crate::modern::{fit_text, toggle, Align, ModernButton, TOGGLE_HEIGHT, TOGGLE_WIDTH};

use super::color::{parse_hex, same_color, PRESETS};
use super::motion::Motion;
use super::settings_panel::at_right;
use super::style::{hover_level, Paint, TOGGLE_SCALE};
use super::view::ListRowView;

/// The first color of the cycle, the default of a row (the vanilla F3 text).
const PLAIN: &str = "#e0e0e0";
/// Edge of a button or a swatch, and the space between two, in GUI units.
const EDGE: f32 = 11.0;
const SPACE: f32 = 3.0;
/// Space left of the name.
const PAD: f32 = 7.0;

/// A control of a row, from the right end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    /// The switch.
    Shown,
    /// Move one row down.
    Down,
    /// Move one row up.
    Up,
    /// The color of the values.
    Value,
    /// The color of the labels.
    Label,
    /// Left or right column.
    Column,
}

/// Where `part` of the row at `row` is.
pub(super) fn part_rect(row: Rect, scale: f32, part: Part) -> Rect {
    let switch = (TOGGLE_WIDTH * TOGGLE_SCALE, TOGGLE_HEIGHT * TOGGLE_SCALE);
    if part == Part::Shown {
        return at_right(row, scale, switch, 0.0);
    }
    let place = match part {
        Part::Shown | Part::Down => 0.0,
        Part::Up => 1.0,
        Part::Value => 2.0,
        Part::Label => 3.0,
        Part::Column => 4.0,
    };
    let shift = switch.0 + 2.0 * SPACE + place * (EDGE + SPACE);
    at_right(row, scale, (EDGE, EDGE), shift)
}

/// The color after `current` in the cycle of the swatches.
fn next_color(current: &str) -> String {
    let cycle = || std::iter::once(PLAIN).chain(PRESETS);
    let at = cycle().position(|color| same_color(color, current));
    let next = at.map_or(0, |at| (at + 1) % (PRESETS.len() + 1));
    cycle().nth(next).unwrap_or(PLAIN).to_owned()
}

/// `rows` after a click on `part` of row `at`; `None` if nothing changes.
fn edited(rows: &[ListRowView], at: usize, part: Part) -> Option<Vec<ListRowView>> {
    let other = match part {
        Part::Up => Some(at.checked_sub(1)?),
        Part::Down => Some(at + 1).filter(|&next| next < rows.len()),
        _ => None,
    };
    let mut rows = rows.to_vec();
    let row = rows.get_mut(at)?;
    match part {
        Part::Shown => row.shown = !row.shown,
        Part::Column => row.right = !row.right,
        Part::Label => row.label_color = next_color(&row.label_color),
        Part::Value => row.value_color = next_color(&row.value_color),
        Part::Up | Part::Down => rows.swap(at, other?),
    }
    Some(rows)
}

/// Draws row `at` and returns the list as the player changed it.
pub(super) fn row(
    ui: &mut Ui,
    paint: Paint<'_>,
    row: Rect,
    (columns, rows, at): (&[String; 2], &[ListRowView], usize),
    (motion_key, motion): (&str, &mut Motion),
) -> Option<Vec<ListRowView>> {
    let scale = paint.scale;
    let item = rows.get(at)?;
    let left = row.x + 2.0 * PAD * scale;
    let room = part_rect(row, scale, Part::Column).x - left - SPACE * scale;
    let name = fit_text(
        paint.brand,
        &item.label,
        theme::TEXT_SIZE_SMALL * scale,
        room,
    );
    let color = if item.shown {
        theme::TEXT
    } else {
        theme::TEXT_MUTED
    };
    let middle = row.y + row.height * 0.5;
    let style = (theme::TEXT_SIZE_SMALL, color, Align::Left);
    paint.text(ui, &name, (left, middle), style);

    let mut clicked = None;
    let buttons = [
        (Part::Column, columns[usize::from(item.right)].as_str()),
        (Part::Up, "^"),
        (Part::Down, "v"),
    ];
    for (part, text) in buttons {
        let rect = part_rect(row, scale, part);
        let id = ui.id(&format!("{part:?}"));
        let fade = hover_level(ui, rect);
        if ModernButton::new(id, rect, text)
            .show(ui, paint.brand, scale, fade)
            .clicked
        {
            clicked = Some(part);
        }
    }
    for (part, hex) in [
        (Part::Label, &item.label_color),
        (Part::Value, &item.value_color),
    ] {
        let rect = part_rect(row, scale, part);
        let id = ui.id(&format!("{part:?}"));
        let response = ui.response(id, rect);
        let fill = parse_hex(hex).unwrap_or(theme::TEXT);
        ui.draw().rounded_rect(rect, 2.0 * scale, fill);
        if response.clicked {
            ui.note_button_press();
            clicked = Some(part);
        }
    }
    let track = part_rect(row, scale, Part::Shown);
    let hover = hover_level(ui, track);
    let (progress, speed) = motion.level(motion_key, item.shown);
    let id = ui.id("shown");
    if toggle(ui, id, track, item.shown, (hover, progress, speed)).is_some() {
        clicked = Some(Part::Shown);
    }
    edited(rows, at, clicked?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<ListRowView> {
        ["a", "b"]
            .map(|id| ListRowView {
                id: id.into(),
                label: id.into(),
                shown: true,
                right: false,
                label_color: PLAIN.into(),
                value_color: "#aa77ff".into(),
            })
            .to_vec()
    }

    fn ids(rows: &[ListRowView]) -> Vec<&str> {
        rows.iter().map(|row| row.id.as_str()).collect()
    }

    #[test]
    fn up_and_down_move_a_row_and_stop_at_the_ends() {
        let down = edited(&rows(), 0, Part::Down).expect("moves");
        assert_eq!(ids(&down), ["b", "a"]);
        let up = edited(&rows(), 1, Part::Up).expect("moves");
        assert_eq!(ids(&up), ["b", "a"]);
        assert_eq!(edited(&rows(), 0, Part::Up), None);
        assert_eq!(edited(&rows(), 1, Part::Down), None);
    }

    #[test]
    fn the_switch_the_column_and_the_swatches_change_one_row() {
        assert!(!edited(&rows(), 1, Part::Shown).expect("row")[1].shown);
        assert!(edited(&rows(), 1, Part::Column).expect("row")[1].right);
        let label = edited(&rows(), 0, Part::Label).expect("row");
        assert_eq!(label[0].label_color, PRESETS[0]);
        assert_eq!(label[1], rows()[1]);
        let value = edited(&rows(), 0, Part::Value).expect("row");
        assert_eq!(value[0].value_color, PLAIN, "the cycle comes back");
    }

    #[test]
    fn the_controls_of_a_row_do_not_overlap() {
        let row = Rect::new(0.0, 0.0, 200.0, 26.0);
        let parts = [
            Part::Column,
            Part::Label,
            Part::Value,
            Part::Up,
            Part::Down,
            Part::Shown,
        ];
        for pair in parts.windows(2) {
            let (a, b) = (part_rect(row, 1.0, pair[0]), part_rect(row, 1.0, pair[1]));
            assert!(a.right() <= b.x, "{pair:?}");
        }
    }
}
