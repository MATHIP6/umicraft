// SPDX-License-Identifier: MIT OR Apache-2.0
//! The options of a mod: their description ([`SettingDef`]), their values
//! ([`SettingValue`]) and the per-mod set of current values ([`ModSettings`]).

mod rules;
mod schema;
mod store;
mod value;

pub use rules::{format_hex_color, parse_hex_color, snap_slider};
pub use schema::{ListItem, SettingDef, SettingKind, LIST_COLOR};
pub use store::{ModSettings, SettingsError};
pub use value::{ListRow, SettingValue};
