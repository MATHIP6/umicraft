// SPDX-License-Identifier: MIT OR Apache-2.0

//! The plain-data description of the HUD: [`HudState`] and the view structs
//! the client fills every frame (chat, title, sidebar, tab list, boss bar).
//!
//! These types carry no behaviour beyond small conversions, so both the
//! layout maths and the renderers depend on them without depending on each
//! other.

use std::time::Instant;

use super::overlay_views::{
    ActionBarView, BossView, SidebarStyle, SidebarView, TabListView, TitleView,
};
use umicraft_game::chat::style::strip_codes;
use umicraft_game::chat::{ClickEvent, Color, HoverEvent, Run};
use umicraft_game::debug_f3::LineStyle;
use umicraft_game::hud::{vitals_view, BottomBar, HeldNameView, VitalsInput, VitalsView};
use umicraft_game::inventory::effect_list::EffectLine;
use umicraft_game::server::effects::ActiveEffect;
use umicraft_ui::mod_widget::ModWidgetView;
use umicraft_ui::SlotItem;

/// Number of hotbar slots drawn by the HUD.
pub const HOTBAR_SLOTS: usize = 9;

/// Everything the HUD draws, as plain data.
///
/// The client fills this from the game state every frame and hands it to
/// [`draw_hud_gui`](super::draw_hud_gui); the HUD itself keeps no state and owns no resources.
#[derive(Debug, Clone, PartialEq)]
pub struct HudState {
    /// Health points, `0..=20`; the death screen and the headless report read
    /// it (the hearts are drawn from [`HudState::vitals`]).
    pub health: f32,
    /// Food points, `0..=20`, for the headless report.
    pub food: f32,
    /// Armour points, `0..=20`, for the headless report.
    pub armor: f32,
    /// The current experience level, for the headless report.
    pub level: i32,
    /// The selected hotbar slot; values above eight are clamped.
    pub selected_slot: u8,
    /// Whether the crosshair is drawn.
    pub crosshair: bool,
    /// Ticks left of the pop-up bounce of each hotbar item, `0` for none.
    pub hotbar_popups: [u8; HOTBAR_SLOTS],
    /// The items of the nine hotbar slots, with their counts and durability.
    pub hotbar_items: [Option<SlotItem>; HOTBAR_SLOTS],
    /// The hearts, armour, food, mount hearts and air; `None` hides them
    /// (creative and spectator).
    pub vitals: Option<VitalsView>,
    /// The experience bar, or the jump bar of a horse.
    pub bar: BottomBar,
    /// The name of the held item while it is highlighted.
    pub held_name: Option<HeldNameView>,
    /// The chat lines, oldest first, with their styles and arrival times.
    pub chat: Vec<ChatLineView>,
    /// Whether the chat input is open: every line is shown at full opacity.
    pub chat_open: bool,
    /// How many rows the open chat is scrolled up from the newest.
    pub chat_scroll: usize,
    /// The chat input line, while the chat is open.
    pub chat_input: Option<ChatInputView>,
    /// The chat options that shape the log.
    pub chat_style: ChatStyle,
    /// The time of this frame; ages the chat lines. `None` freezes the fade.
    pub now: Option<Instant>,
    /// The vanilla F3 screen (P9-g), `None` while F3 is off.
    pub debug_f3: Option<DebugF3View>,
    /// The compact "fps, chunks, entities, updates" line of the Show FPS
    /// option; drawn only while the F3 screen is off.
    pub fps_line: Option<String>,
    /// The timer graph of the Lagometer option, drawn under the F3 screen.
    pub lagometer: Option<LagometerView>,
    /// The action bar text and its opacity, when a message is displayed.
    pub action_bar: Option<ActionBarView>,
    /// The title and subtitle, when displayed.
    pub title: Option<TitleView>,
    /// The scoreboard sidebar, when an objective is assigned to it.
    pub sidebar: Option<SidebarView>,
    /// How the sidebar is drawn; vanilla unless the Scoreboard mod is on.
    pub sidebar_style: SidebarStyle,
    /// The tab list, filled whether or not the player holds the key.
    pub tab_list: Option<TabListView>,
    /// Whether the player holds the tab-list key.
    pub show_tab_list: bool,
    /// The tab completions the server offered for the open chat line.
    pub completions: Vec<String>,
    /// Counts the completion answers, so a new answer is told from the last.
    pub completions_serial: u64,
    /// The boss bar of a Wither or an Ender Dragon in the world.
    pub boss: Option<BossView>,
    /// The score shown on the death screen (MCP `EntityPlayer.getScore`).
    pub score: i32,
    /// The built-in mod widgets with their resolved positions, drawn last;
    /// empty by default.
    pub mod_widgets: Vec<ModWidgetView>,
    /// The latency the server reports for the local player, in milliseconds,
    /// for the ping mod; `None` until the tab list has the player's entry.
    pub ping_ms: Option<u32>,
    /// The potion effects of the player, in the order of the list beside the
    /// survival and creative inventories; empty without effects.
    pub effects: Vec<EffectLine>,
    /// The active potion effects with their ticks left, for the potion effects mod.
    pub active_effects: Vec<ActiveEffect>,
    /// The `(hits dealt, hurts taken)` totals of the session, for the combo counter mod.
    pub combat: (u32, u32),
}

/// The two columns of the vanilla F3 screen, as built by
/// `umicraft_game::debug_f3::DebugF3Lines`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DebugF3View {
    /// The left column; empty strings are blank rows.
    pub left: Vec<String>,
    /// The right column; may carry the `\u{a7}a` / `\u{a7}c` colour prefixes.
    pub right: Vec<String>,
    /// How Better F3 draws the columns (ADR-0105); `None` is the vanilla look.
    pub style: Option<DebugF3Style>,
}

/// The look of the Better F3 screen.
#[derive(Debug, Clone, PartialEq)]
pub struct DebugF3Style {
    /// One style per line of the left column.
    pub left: Vec<LineStyle>,
    /// One style per line of the right column.
    pub right: Vec<LineStyle>,
    /// Draw the vanilla text shadow.
    pub shadow: bool,
    /// The band behind each line, `None` for no band.
    pub band: Option<umicraft_ui::Color>,
    /// Size of the screen, `1.0` is vanilla.
    pub scale: f32,
    /// How far the columns have slid in, `0.0` out of the screen to `1.0`.
    pub slide: f32,
}

/// The timers the Lagometer graphs, in microseconds, oldest sample first.
///
/// The client keeps the vectors between frames, so refreshing them does not
/// allocate once they have grown to the ring size.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LagometerView {
    /// The whole frame.
    pub frame: Vec<u32>,
    /// The world sync: events, meshing hand-over and uploads.
    pub sync: Vec<u32>,
    /// The chunk mesh uploads alone.
    pub upload: Vec<u32>,
}

/// The chat options that shape the log (`GameSettings.chat*`), as the
/// fractions the options screen stores: `0.0..=1.0` each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChatStyle {
    /// `chatOpacity`: the text and band alpha is `opacity * 0.9 + 0.1`.
    pub opacity: f32,
    /// `chatScale`: scales the whole log, `0.0` hides it.
    pub scale: f32,
    /// `chatWidth`: from 40 to 320 pixels.
    pub width: f32,
    /// `chatHeightFocused`: from 20 to 180 pixels while the chat is open.
    pub height_focused: f32,
    /// `chatHeightUnfocused`: from 20 to 180 pixels while it is closed.
    pub height_unfocused: f32,
}

impl Default for ChatStyle {
    /// The vanilla defaults.
    fn default() -> Self {
        Self {
            opacity: 1.0,
            scale: 1.0,
            width: 1.0,
            height_focused: 1.0,
            height_unfocused: 0.444_444_45,
        }
    }
}

impl ChatStyle {
    /// `GuiNewChat.calculateChatboxWidth`, in pixels.
    #[must_use]
    pub fn width_px(&self) -> i32 {
        (self.width * 280.0 + 40.0) as i32
    }

    /// `GuiNewChat.calculateChatboxHeight` for the open chat, in pixels.
    #[must_use]
    pub fn height_focused_px(&self) -> i32 {
        (self.height_focused * 160.0 + 20.0) as i32
    }

    /// `GuiNewChat.calculateChatboxHeight` for the closed chat, in pixels.
    #[must_use]
    pub fn height_unfocused_px(&self) -> i32 {
        (self.height_unfocused * 160.0 + 20.0) as i32
    }
}

/// One styled piece of a chat line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChatRunView {
    /// The text.
    pub text: String,
    /// The colour as RGB.
    pub color: [u8; 3],
    /// Drawn twice, one pixel apart.
    pub bold: bool,
    /// Drawn as a sheared glyph (`ChatStyle.italic`).
    pub italic: bool,
    /// Underlined with a rectangle.
    pub underlined: bool,
    /// Struck through with a rectangle.
    pub strikethrough: bool,
    /// Replaced by glyphs that change every few ticks.
    pub obfuscated: bool,
    /// Measured as bold though drawn plain (`Style::bold_width`).
    pub bold_width: bool,
    /// What a click on the run asks for, as the server described it.
    pub click: Option<ClickEvent>,
    /// What hovering the run shows, as the server described it.
    pub hover: Option<HoverEvent>,
    /// The text a Shift-click appends to the input line.
    pub insertion: Option<String>,
}

impl From<&Run> for ChatRunView {
    /// The view of a parsed run; text without a colour is white.
    fn from(run: &Run) -> Self {
        Self {
            text: run.text.clone(),
            color: run.style.color.unwrap_or(Color::WHITE).rgb(),
            bold: run.style.bold,
            italic: run.style.italic,
            underlined: run.style.underlined,
            strikethrough: run.style.strikethrough,
            obfuscated: run.style.obfuscated,
            bold_width: run.style.bold_width,
            click: run.click.clone(),
            hover: run.hover.clone(),
            insertion: run.insertion.clone(),
        }
    }
}

/// A chat message as it arrived, before it is wrapped to the screen width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatLineView {
    /// The components, their `§` codes still in the text: the wrapping needs
    /// them whole.
    pub runs: Vec<Run>,
    /// When the message arrived; the fade counts from here.
    pub received: Instant,
}

impl ChatLineView {
    /// The text of the message without its styles.
    #[must_use]
    pub fn plain(&self) -> String {
        self.runs.iter().map(|run| strip_codes(&run.text)).collect()
    }
}

/// The chat input line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatInputView {
    /// The typed text.
    pub text: String,
    /// The caret as a character index.
    pub caret: usize,
    /// The selected character range, start before end, if any.
    pub selection: Option<(usize, usize)>,
    /// Whether the caret is in the visible half of its blink.
    pub caret_visible: bool,
}

impl Default for HudState {
    /// A player at full health and food with an empty hotbar.
    fn default() -> Self {
        Self {
            health: 20.0,
            food: 20.0,
            armor: 0.0,
            level: 0,
            selected_slot: 0,
            crosshair: true,
            hotbar_items: Default::default(),
            hotbar_popups: [0; HOTBAR_SLOTS],
            vitals: Some(vitals_view(&VitalsInput::default())),
            bar: BottomBar::Experience {
                fill: 0,
                level: None,
            },
            held_name: None,
            chat: Vec::new(),
            chat_open: false,
            chat_scroll: 0,
            chat_input: None,
            chat_style: ChatStyle::default(),
            now: None,
            debug_f3: None,
            fps_line: None,
            lagometer: None,
            action_bar: None,
            title: None,
            sidebar: None,
            sidebar_style: SidebarStyle::default(),
            tab_list: None,
            show_tab_list: false,
            completions: Vec::new(),
            completions_serial: 0,
            boss: None,
            score: 0,
            mod_widgets: Vec::new(),
            ping_ms: None,
            effects: Vec::new(),
            active_effects: Vec::new(),
            combat: (0, 0),
        }
    }
}
