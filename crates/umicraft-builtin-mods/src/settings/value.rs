// SPDX-License-Identifier: MIT OR Apache-2.0
//! A setting value as stored in `options.toml`.

use serde::{Deserialize, Serialize};

/// The value of one setting.
///
/// Choices store the option's key (not its index) and colors store `"#rrggbb"`, so
/// a saved file survives a reordering of the options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingValue {
    /// A toggle.
    Bool(bool),
    /// A slider.
    Number(f32),
    /// A choice or a color.
    Text(String),
    /// The rows of an ordered list, in the player's order.
    List(Vec<ListRow>),
}

/// One row of an ordered list setting, as saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListRow {
    /// The [`ListItem`](super::ListItem) this row is about.
    pub id: String,
    /// Whether it is on.
    pub shown: bool,
    /// In the right column rather than the left one.
    #[serde(default)]
    pub right: bool,
    /// Color of its labels, `#rrggbb`.
    #[serde(default)]
    pub label: String,
    /// Color of its values, `#rrggbb`.
    #[serde(default)]
    pub value: String,
}
