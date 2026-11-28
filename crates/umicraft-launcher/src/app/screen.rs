// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher window, laid out at fixed coordinates in its 600 x 380 points
//! (`docs/tasks/launcher/design-implementation.md` §4 and §6).
//!
//! [`draw`] paints a [`LauncherView`] and returns the [`Command`] a click or a
//! key produced. Positions are the design's, relative to the window's top left
//! corner; nothing depends on egui's default spacing.

use eframe::egui::{
    self, Area, Frame, Id, Key, Margin, Modifiers, Order, Pos2, Rect, Sense, Shadow, Stroke,
    StrokeKind, Vec2,
};
use umicraft_assets::progress::ProgressSnapshot;
use umicraft_assets::setup::SetupStep;
use umicraft_launcher::channel::Channel;
use umicraft_launcher::view::{LauncherView, Stage};
use umicraft_launcher::worker::Command;

use super::assets;
use super::theme::{
    self, BETA_DOT, BETA_NOTE, BORDER, CHOICE_BG, CHOICE_BORDER, CONTROL_HOVER, DISABLED_OPACITY,
    ERR_BG, ERR_BORDER, ERR_ICON, ERR_TEXT, LEFT, LINK, MENU_BG, MENU_SHADOW, NIGHTLY_DOT,
    NIGHTLY_NOTE, RADIUS_CONTROL, RADIUS_MENU, RADIUS_MENU_ITEM, RIGHT, SPINNER, STABLE_DOT, TEXT,
    TEXT_CONTROL, TEXT_MUTED, TEXT_SECONDARY, WARN_BG, WARN_BORDER, WARN_ICON, WARN_TEXT,
    WATERMARK,
};
use super::widgets::{self, faded, layout, line, paint_centered, PlayLook, Span};

/// What the window remembers between frames, besides the view.
#[derive(Debug, Default)]
pub struct UiState {
    /// Whether the channel menu is open.
    menu_open: bool,
    /// The menu entry the arrow keys point at.
    menu_highlight: usize,
    /// Whether the keyboard, not the pointer, moved last: focus rings show
    /// only then.
    keyboard: bool,
}

/// Draws the window and returns the command a click produced.
pub fn draw(
    ui: &mut egui::Ui,
    view: &mut LauncherView,
    progress: &ProgressSnapshot,
    state: &mut UiState,
) -> Option<Command> {
    let origin = ui.max_rect().min;
    track_input_device(ui, state);
    if view.is_busy() {
        state.menu_open = false;
    }

    // The watermark first, under everything, and inert.
    let width = 300.0;
    let corner = Pos2::new(600.0 + 56.0, 380.0 + 64.0);
    let min = corner - Vec2::new(width, width * assets::MARK_RATIO);
    widgets::mark(ui, origin + min.to_vec2(), width, WATERMARK);

    let selector_clicked = header(ui, origin, view, state);
    let block_bottom = versions(ui, origin, view, state.keyboard);
    let footer = footer(ui, origin, view, progress, state.keyboard);
    let choice = messages(ui, origin, view, block_bottom + 14.0, state.keyboard);
    let menu = if state.menu_open {
        channel_menu(ui, origin, view, state, selector_clicked)
    } else {
        None
    };
    menu.or(choice).or(footer)
}

/// Shows focus rings after Tab or an arrow key, hides them after a click.
fn track_input_device(ui: &egui::Ui, state: &mut UiState) {
    ui.input(|input| {
        let navigation = [Key::Tab, Key::ArrowUp, Key::ArrowDown];
        if navigation.iter().any(|&key| input.key_pressed(key)) {
            state.keyboard = true;
        }
        if input.pointer.any_pressed() {
            state.keyboard = false;
        }
    });
}

fn at(origin: Pos2, x: f32, y: f32) -> Pos2 {
    origin + Vec2::new(x, y)
}

fn channel_label(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "Stable",
        Channel::Beta => "Beta",
        Channel::Nightly => "Nightly",
    }
}

fn channel_dot(channel: Channel) -> egui::Color32 {
    match channel {
        Channel::Stable => STABLE_DOT,
        Channel::Beta => BETA_DOT,
        Channel::Nightly => NIGHTLY_DOT,
    }
}

/// The short channel note under the versions (§4.3).
fn channel_note(channel: Channel) -> Option<(&'static str, egui::Color32)> {
    match channel {
        Channel::Stable => None,
        Channel::Beta => Some((
            "Beta builds preview the next release and may have bugs.",
            BETA_NOTE,
        )),
        Channel::Nightly => Some((
            "Nightly builds are untested and may not work.",
            NIGHTLY_NOTE,
        )),
    }
}

/// The channel's description in the menu (§4.7).
fn channel_description(channel: Channel) -> &'static str {
    match channel {
        Channel::Stable => "Released, tested versions. Recommended for everyone.",
        Channel::Beta => "Beta builds preview the next release and may have bugs.",
        Channel::Nightly => {
            "Nightly builds are made from the latest code every night. They are untested and may not work."
        }
    }
}

/// The logo, the name, the launcher version and the channel selector (§4.1).
/// Returns whether the selector was clicked.
fn header(ui: &mut egui::Ui, origin: Pos2, view: &LauncherView, state: &mut UiState) -> bool {
    let center_y = origin.y + 40.0;
    widgets::mark(
        ui,
        at(origin, LEFT, 40.0 - 14.0 * assets::MARK_RATIO),
        28.0,
        TEXT,
    );
    let name = line(ui, "Umicraft", theme::semibold(20.0), TEXT);
    let name_rect = paint_centered(ui, name, origin.x + 62.0, center_y);
    let version = line(
        ui,
        &format!("launcher {}", env!("CARGO_PKG_VERSION")),
        theme::regular(11.0),
        TEXT_MUTED,
    );
    let version_y = name_rect.bottom() - 2.0 - version.size().y;
    ui.painter().galley(
        Pos2::new(name_rect.right() + 10.0, version_y),
        version,
        TEXT,
    );

    let enabled = !view.is_busy();
    let opacity = if enabled { 1.0 } else { DISABLED_OPACITY };
    let channel = view.channel();
    let label = channel_label(channel);
    let probe = line(ui, label, theme::semibold(13.0), TEXT);
    let width = (12.0 + 7.0 + 8.0 + probe.size().x + 8.0 + 14.0 + 10.0).max(128.0);
    let rect = Rect::from_min_size(at(origin, RIGHT - width, 23.0), Vec2::new(width, 34.0));
    let (response, look) = widgets::secondary_surface(
        ui,
        rect,
        &format!("Channel: {label}"),
        enabled,
        state.menu_open,
        state.keyboard,
    );
    widgets::dot(
        ui,
        Pos2::new(rect.min.x + 12.0 + 3.5, center_y),
        7.0,
        faded(channel_dot(channel), opacity),
    );
    let name = line(ui, label, theme::semibold(13.0), look.text);
    paint_centered(ui, name, rect.min.x + 12.0 + 7.0 + 8.0, center_y);
    let chevron = if state.menu_open {
        assets::CHEVRON_UP
    } else {
        assets::CHEVRON_DOWN
    };
    widgets::icon(
        ui,
        chevron,
        Pos2::new(rect.max.x - 10.0 - 7.0, center_y),
        14.0,
        faded(TEXT_SECONDARY, opacity),
    );
    let caption = line(
        ui,
        "Channel",
        theme::regular(12.0),
        faded(TEXT_MUTED, opacity),
    );
    let caption_x = rect.min.x - 10.0 - caption.size().x;
    paint_centered(ui, caption, caption_x, center_y);

    let clicked = response.clicked();
    if clicked {
        state.menu_open = !state.menu_open;
        state.menu_highlight = Channel::ALL.iter().position(|&c| c == channel).unwrap_or(0);
    }
    clicked
}

/// The installed and available versions, the notes link and the channel note
/// (§4.2, §4.3). Returns the bottom of the block.
fn versions(ui: &mut egui::Ui, origin: Pos2, view: &LauncherView, keyboard: bool) -> f32 {
    let rows = [origin.y + 80.0 + 11.0, origin.y + 108.0 + 11.0];
    for (label, center_y) in ["Installed", "Available"].into_iter().zip(rows) {
        let caption = line(ui, label, theme::regular(12.0), TEXT_MUTED);
        paint_centered(ui, caption, origin.x + LEFT, center_y);
    }

    let value_x = origin.x + 120.0;
    match view.installed() {
        Some(installed) => {
            version_value(
                ui,
                &installed.version.to_string(),
                value_x,
                origin.x + RIGHT,
                rows[0],
            );
        }
        None => muted_value(ui, "none", value_x, rows[0]),
    }
    match view.release() {
        Some(release) => {
            let left = widgets::external_link(
                ui,
                "Release notes",
                &release.notes_url,
                origin.x + RIGHT,
                rows[1],
                keyboard,
            );
            version_value(
                ui,
                &release.version.to_string(),
                value_x,
                left - 12.0,
                rows[1],
            );
        }
        None if view.stage() == &Stage::Updating => muted_value(ui, "checking…", value_x, rows[1]),
        None => muted_value(ui, "unknown (offline)", value_x, rows[1]),
    }

    let Some((note, color)) = channel_note(view.channel()) else {
        return origin.y + 130.0;
    };
    let center_y = origin.y + 148.0;
    widgets::icon(
        ui,
        assets::WARNING,
        Pos2::new(value_x + 6.5, center_y),
        13.0,
        color,
    );
    let text = line(ui, note, theme::regular(12.0), color);
    paint_centered(ui, text, value_x + 13.0 + 7.0, center_y);
    origin.y + 156.0
}

/// A version on one line, cut with `…` before `right` and shown whole on hover.
fn version_value(ui: &mut egui::Ui, text: &str, x: f32, right: f32, center_y: f32) {
    let galley = layout(
        ui,
        &[Span::new(text, theme::regular(14.0), TEXT)],
        None,
        right - x,
        1,
    );
    let elided = galley.elided;
    let rect = paint_centered(ui, galley, x, center_y);
    if elided {
        ui.allocate_rect(rect, Sense::hover()).on_hover_text(text);
    }
}

fn muted_value(ui: &egui::Ui, text: &str, x: f32, center_y: f32) {
    let galley = line(ui, text, theme::regular(14.0), TEXT_MUTED);
    paint_centered(ui, galley, x, center_y);
}

/// The icon in front of the status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusIcon {
    Spinner,
    Check,
    Error,
    Info,
}

/// The status line of the footer (§6).
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub icon: Option<StatusIcon>,
    pub text: String,
    /// The fraction and the counter, when a download has a known total.
    pub bar: Option<(f32, String)>,
}

impl Status {
    fn new(icon: StatusIcon, text: impl Into<String>) -> Self {
        Self {
            icon: Some(icon),
            text: text.into(),
            bar: None,
        }
    }

    fn download(text: &str, fraction: f64, counter: String) -> Self {
        Self {
            icon: None,
            text: text.into(),
            bar: Some((fraction as f32, counter)),
        }
    }

    fn bytes(text: &str, progress: &ProgressSnapshot) -> Self {
        let megabytes = |bytes: u64| bytes as f64 / 1_000_000.0;
        let counter = format!(
            "{:.1} / {:.1} MB",
            megabytes(progress.bytes_done),
            megabytes(progress.bytes_total)
        );
        Self::download(text, progress.fraction(), counter)
    }
}

/// What the status line says in `view`'s stage.
pub fn status(view: &LauncherView, progress: &ProgressSnapshot) -> Status {
    let waiting = |text: &str| Status::new(StatusIcon::Spinner, text);
    match view.stage() {
        Stage::Updating if progress.bytes_total > 0 => {
            Status::bytes("Downloading Umicraft", progress)
        }
        Stage::Updating => waiting(&format!("Checking the {} channel…", view.channel().name())),
        Stage::Assets(SetupStep::DownloadingClientJar) => {
            let text = "Downloading the Minecraft 1.8.8 client";
            if progress.bytes_total > 0 {
                Status::bytes(text, progress)
            } else {
                waiting(text)
            }
        }
        Stage::Assets(SetupStep::DownloadingObjects) => {
            let text = "Downloading the Minecraft assets";
            if progress.objects_total > 0 {
                let fraction = progress.objects_done as f64 / progress.objects_total as f64;
                let counter = format!(
                    "{} / {} files",
                    progress.objects_done, progress.objects_total
                );
                Status::download(text, fraction, counter)
            } else {
                waiting(text)
            }
        }
        Stage::Assets(SetupStep::ResolvingManifest) => {
            waiting("Finding the Minecraft 1.8.8 files…")
        }
        Stage::Assets(SetupStep::FetchingAssetIndex) => waiting("Downloading the asset index…"),
        Stage::Assets(_) => waiting("Checking the Minecraft 1.8.8 assets…"),
        Stage::Downgrade { .. } => Status::new(StatusIcon::Info, "Choose a version to continue."),
        Stage::Ready => Status::new(StatusIcon::Check, "Ready to play."),
        Stage::Launching | Stage::Launched => waiting("Starting Umicraft…"),
        Stage::Failed(_) => Status::new(StatusIcon::Error, "Nothing to launch."),
    }
}

/// The status line, the progress bar, Retry and Play (§4.6).
fn footer(
    ui: &mut egui::Ui,
    origin: Pos2,
    view: &mut LauncherView,
    progress: &ProgressSnapshot,
    keyboard: bool,
) -> Option<Command> {
    let center_y = origin.y + 332.0;
    let play_rect = Rect::from_min_size(at(origin, RIGHT - 156.0, 308.0), Vec2::new(156.0, 48.0));
    let look = match view.stage() {
        Stage::Ready => PlayLook::Enabled,
        Stage::Launching | Stage::Launched => PlayLook::Launching,
        _ => PlayLook::Disabled,
    };
    let mut command = None;
    if widgets::play_button(ui, play_rect, look, keyboard).clicked() {
        command = view.play();
    }

    let mut status_right = play_rect.min.x - 20.0;
    if matches!(view.stage(), Stage::Failed(_)) {
        let font = theme::semibold(15.0);
        let leading = Some((assets::RETRY, 15.0, 8.0));
        let width = widgets::secondary_width(ui, "Retry", &font, &leading, 22.0);
        let rect = Rect::from_min_size(
            Pos2::new(play_rect.min.x - 10.0 - width, play_rect.min.y),
            Vec2::new(width, 48.0),
        );
        if widgets::secondary_button(ui, rect, "Retry", font, leading, keyboard).clicked() {
            command = view.select(view.channel());
        }
        status_right = rect.min.x - 20.0;
    }

    let status = status(view, progress);
    let text_y = if status.bar.is_some() {
        center_y - 33.0 / 2.0 + 9.0
    } else {
        center_y
    };
    let mut text_x = origin.x + LEFT;
    if let Some(kind) = status.icon {
        let center = Pos2::new(text_x + 7.0, text_y);
        match kind {
            StatusIcon::Spinner => widgets::spinner(ui, center, 14.0, SPINNER),
            StatusIcon::Check => widgets::icon(ui, assets::CHECK, center, 14.0, SPINNER),
            StatusIcon::Error => widgets::icon(ui, assets::ERROR, center, 14.0, ERR_ICON),
            StatusIcon::Info => widgets::icon(ui, assets::INFO, center, 14.0, LINK),
        }
        text_x += 14.0 + 8.0;
    }
    let mut text_right = status_right;
    if let Some((fraction, counter)) = &status.bar {
        let counter = line(ui, counter, theme::regular(12.0), TEXT_MUTED);
        let counter_x = status_right - counter.size().x;
        text_right = counter_x - 12.0;
        paint_centered(ui, counter, counter_x, text_y);
        let bar = Rect::from_min_size(
            Pos2::new(origin.x + LEFT, text_y + 9.0 + 9.0),
            Vec2::new(status_right - origin.x - LEFT, 6.0),
        );
        widgets::progress_bar(ui, bar, *fraction);
    }
    let color = if status.icon == Some(StatusIcon::Error) {
        ERR_TEXT
    } else {
        TEXT_CONTROL
    };
    let text = layout(
        ui,
        &[Span::new(&status.text, theme::regular(13.0), color)],
        Some(18.0),
        text_right - text_x,
        1,
    );
    paint_centered(ui, text, text_x, text_y);
    command
}

/// The kind of a message box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Warning,
    Error,
}

/// One block of the message zone, measured before it is placed.
enum Message<'a> {
    Notice(Tone, &'a str),
    Downgrade,
}

/// The warnings, the error and the downgrade choice, stacked up from y 294
/// (§4.4, §4.5). Returns the downgrade answer, if any.
fn messages(
    ui: &mut egui::Ui,
    origin: Pos2,
    view: &mut LauncherView,
    top: f32,
    keyboard: bool,
) -> Option<Command> {
    let mut blocks: Vec<Message<'_>> = view
        .warnings()
        .iter()
        .map(|warning| Message::Notice(Tone::Warning, warning.as_str()))
        .collect();
    match view.stage() {
        Stage::Failed(reason) => blocks.push(Message::Notice(Tone::Error, reason)),
        Stage::Downgrade { .. } => blocks.push(Message::Downgrade),
        _ => {}
    }
    // Two lines per message, as the design says; when that pile would climb
    // over the versions (Nightly's note and three long warnings need 166 of
    // the 124 points), one line each, the whole text on hover.
    let place = |rows: usize| {
        let heights = blocks.iter().map(|block| match block {
            Message::Notice(_, text) => notice_height(ui, text, rows),
            Message::Downgrade => downgrade_height(ui, view),
        });
        stack_up(heights.collect(), origin)
    };
    let mut rows = 2;
    let mut placed = place(rows);
    if placed.first().is_some_and(|rect| rect.min.y < top) {
        rows = 1;
        placed = place(rows);
    }
    debug_assert!(placed.first().is_none_or(|rect| rect.min.y >= top - 0.5));

    let mut answer = None;
    for (block, rect) in blocks.iter().zip(placed) {
        match block {
            Message::Notice(tone, text) => notice(ui, rect, *tone, text, rows),
            Message::Downgrade => answer = downgrade(ui, rect, view, keyboard),
        }
    }
    answer.and_then(|accept| view.resolve_downgrade(accept))
}

/// Stacks blocks of `heights` up from y 294 with a gap of 8, first on top.
fn stack_up(heights: Vec<f32>, origin: Pos2) -> Vec<Rect> {
    let mut bottom = origin.y + 294.0;
    let mut placed: Vec<Rect> = heights
        .iter()
        .rev()
        .map(|height| {
            let rect = Rect::from_min_size(
                Pos2::new(origin.x + LEFT, bottom - height),
                Vec2::new(RIGHT - LEFT, *height),
            );
            bottom -= height + 8.0;
            rect
        })
        .collect();
    placed.reverse();
    placed
}

const NOTICE_TEXT_WIDTH: f32 = RIGHT - LEFT - 24.0 - 14.0 - 9.0;

/// A message's text with its URL as a link: the spans, the URL, and the
/// characters the link covers.
pub(super) fn notice_spans(
    text: &str,
    color: egui::Color32,
) -> (Vec<Span<'_>>, Option<(&str, std::ops::Range<usize>)>) {
    let font = theme::regular(12.5);
    let Some(start) = text.find("https://") else {
        return (vec![Span::new(text, font, color)], None);
    };
    let word_end = text[start..]
        .find(char::is_whitespace)
        .map_or(text.len(), |len| start + len);
    // Punctuation after a URL ("(https://…/nightly.json):") is not part of it.
    let url = text[start..word_end].trim_end_matches([')', ']', '.', ',', ':', ';']);
    let end = start + url.len();
    let shown = &url["https://".len()..];
    let before = &text[..start];
    let first = before.chars().count();
    let spans = vec![
        Span::new(before, font.clone(), color),
        Span::new(shown, theme::semibold(12.5), LINK),
        Span::new(&text[end..], font, color),
    ];
    (spans, Some((url, first..first + shown.chars().count())))
}

fn notice_height(ui: &egui::Ui, text: &str, rows: usize) -> f32 {
    let (spans, _) = notice_spans(text, TEXT);
    8.0 + layout(ui, &spans, Some(17.0), NOTICE_TEXT_WIDTH, rows)
        .size()
        .y
        + 8.0
}

/// A warning or error box (§4.4).
fn notice(ui: &mut egui::Ui, rect: Rect, tone: Tone, text: &str, rows: usize) {
    let (bg, border, color, icon_color, icon) = match tone {
        Tone::Warning => (WARN_BG, WARN_BORDER, WARN_TEXT, WARN_ICON, assets::WARNING),
        Tone::Error => (ERR_BG, ERR_BORDER, ERR_TEXT, ERR_ICON, assets::ERROR),
    };
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS_CONTROL, bg);
    painter.rect_stroke(
        rect,
        RADIUS_CONTROL,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let top = rect.min.y + 8.0;
    widgets::icon(
        ui,
        icon,
        Pos2::new(rect.min.x + 12.0 + 7.0, top + 1.5 + 7.0),
        14.0,
        icon_color,
    );
    let (spans, link) = notice_spans(text, color);
    let galley = layout(ui, &spans, Some(17.0), NOTICE_TEXT_WIDTH, rows);
    let elided = galley.elided;
    let text_pos = Pos2::new(rect.min.x + 12.0 + 14.0 + 9.0, top);
    let link_rects = link.map(|(url, range)| (url, widgets::char_rects(&galley, text_pos, range)));
    ui.painter().galley(text_pos, galley, color);
    if elided {
        ui.allocate_rect(rect, Sense::hover()).on_hover_text(text);
    }
    if let Some((url, rects)) = link_rects {
        for link_rect in rects {
            widgets::link_response(ui, link_rect, url, url);
        }
    }
}

/// The downgrade text and the two button labels.
fn downgrade_parts(view: &LauncherView) -> (String, String, String, String) {
    let offered = match view.stage() {
        Stage::Downgrade { offered } => offered.to_string(),
        _ => String::new(),
    };
    let installed = view
        .installed()
        .map_or_else(String::new, |installed| installed.version.to_string());
    let short: String = if installed.chars().count() > 12 {
        installed.chars().take(12).chain(['…']).collect()
    } else {
        installed.clone()
    };
    (
        offered.clone(),
        installed,
        format!("Install {offered}"),
        format!("Keep {short}"),
    )
}

fn downgrade_galley(ui: &egui::Ui, view: &LauncherView) -> std::sync::Arc<egui::Galley> {
    let (offered, installed, _, _) = downgrade_parts(view);
    let regular = theme::regular(13.0);
    let strong = theme::semibold(13.0);
    let head = format!("The {} channel offers ", view.channel().name());
    let spans = [
        Span::new(&head, regular.clone(), TEXT_CONTROL),
        Span::new(&offered, strong.clone(), TEXT),
        Span::new(", older than the installed ", regular.clone(), TEXT_CONTROL),
        Span::new(&installed, strong, TEXT),
        Span::new(".", regular, TEXT_CONTROL),
    ];
    layout(ui, &spans, Some(19.0), RIGHT - LEFT - 28.0, usize::MAX)
}

fn downgrade_height(ui: &egui::Ui, view: &LauncherView) -> f32 {
    12.0 + downgrade_galley(ui, view).size().y + 12.0 + 34.0 + 12.0
}

/// The downgrade choice (§4.5); `Some(true)` installs the older release.
fn downgrade(ui: &mut egui::Ui, rect: Rect, view: &LauncherView, keyboard: bool) -> Option<bool> {
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS_CONTROL, CHOICE_BG);
    painter.rect_stroke(
        rect,
        RADIUS_CONTROL,
        Stroke::new(1.0, CHOICE_BORDER),
        StrokeKind::Inside,
    );
    let galley = downgrade_galley(ui, view);
    let text_height = galley.size().y;
    ui.painter()
        .galley(rect.min + Vec2::new(14.0, 12.0), galley, TEXT_CONTROL);

    let (_, _, install, keep) = downgrade_parts(view);
    let font = theme::semibold(13.0);
    let y = rect.min.y + 12.0 + text_height + 12.0;
    let mut x = rect.min.x + 14.0;
    let mut answer = None;
    for (label, accept) in [(install, true), (keep, false)] {
        let width = widgets::secondary_width(ui, &label, &font, &None, 14.0);
        let button = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, 34.0));
        if widgets::secondary_button(ui, button, &label, font.clone(), None, keyboard).clicked() {
            answer = Some(accept);
        }
        x += width + 8.0;
    }
    answer
}

/// The open channel menu (§4.7). Returns the command of a chosen channel.
fn channel_menu(
    ui: &mut egui::Ui,
    origin: Pos2,
    view: &mut LauncherView,
    state: &mut UiState,
    selector_clicked: bool,
) -> Option<Command> {
    let mut chosen = None;
    ui.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
            state.menu_highlight = (state.menu_highlight + 1).min(Channel::ALL.len() - 1);
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
            state.menu_highlight = state.menu_highlight.saturating_sub(1);
        }
        if input.consume_key(Modifiers::NONE, Key::Enter) {
            chosen = Channel::ALL.get(state.menu_highlight).copied();
        }
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            state.menu_open = false;
        }
    });
    if !state.menu_open {
        return None;
    }

    let frame = Frame::new()
        .fill(MENU_BG)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(RADIUS_MENU)
        .inner_margin(Margin::same(6))
        .shadow(Shadow {
            offset: [0, 16],
            blur: 40,
            spread: 0,
            color: MENU_SHADOW,
        });
    let area = Area::new(Id::unique("channel-menu"))
        .order(Order::Foreground)
        .fixed_pos(at(origin, RIGHT - 330.0, 64.0))
        .show(ui.ctx(), |ui| {
            frame.show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, 2.0);
                let width = 330.0 - 2.0 * 6.0 - 2.0;
                for (index, channel) in Channel::ALL.into_iter().enumerate() {
                    let highlighted = state.keyboard && index == state.menu_highlight;
                    if menu_item(ui, width, channel, view.channel() == channel, highlighted) {
                        chosen = Some(channel);
                    }
                }
            });
        });
    if area.response.clicked_elsewhere() && !selector_clicked {
        state.menu_open = false;
    }
    let channel = chosen?;
    state.menu_open = false;
    view.select(channel)
}

/// One entry of the channel menu; returns whether it was clicked.
fn menu_item(
    ui: &mut egui::Ui,
    width: f32,
    channel: Channel,
    selected: bool,
    highlighted: bool,
) -> bool {
    let note = channel_note(channel).map(|(_, color)| color);
    let indent = 10.0 + 15.0 + note.map_or(0.0, |_| 12.0 + 6.0);
    let color = note.unwrap_or(TEXT_SECONDARY);
    let description = layout(
        ui,
        &[Span::new(
            channel_description(channel),
            theme::regular(12.0),
            color,
        )],
        Some(17.0),
        width - indent - 10.0,
        usize::MAX,
    );
    let name = line(ui, channel_label(channel), theme::semibold(14.0), TEXT);
    let height = 9.0 + name.size().y + 4.0 + description.size().y + 10.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::MenuItemRadio,
            true,
            selected,
            channel_label(channel),
        )
    });
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if selected || highlighted || response.hovered() {
        ui.painter()
            .rect_filled(rect, RADIUS_MENU_ITEM, CONTROL_HOVER);
    }

    let name_y = rect.min.y + 9.0 + name.size().y / 2.0;
    widgets::dot(
        ui,
        Pos2::new(rect.min.x + 10.0 + 3.5, name_y),
        7.0,
        channel_dot(channel),
    );
    paint_centered(ui, name, rect.min.x + 10.0 + 7.0 + 8.0, name_y);
    if selected {
        widgets::icon(
            ui,
            assets::CHECK,
            Pos2::new(rect.max.x - 10.0 - 7.5, name_y),
            15.0,
            LINK,
        );
    }
    let description_top = rect.min.y + 9.0 + 17.0 + 4.0;
    if note.is_some() {
        widgets::icon(
            ui,
            assets::WARNING,
            Pos2::new(rect.min.x + 10.0 + 15.0 + 6.0, description_top + 8.5),
            12.0,
            color,
        );
    }
    ui.painter().galley(
        Pos2::new(rect.min.x + indent, description_top),
        description,
        color,
    );
    response.clicked()
}

/// The window when the launcher cannot start (§4.10).
pub fn startup_error(ui: &mut egui::Ui, message: &str) {
    let origin = ui.max_rect().min;
    let width = 300.0;
    let corner = Pos2::new(600.0 + 56.0, 380.0 + 64.0);
    let min = corner - Vec2::new(width, width * assets::MARK_RATIO);
    widgets::mark(ui, origin + min.to_vec2(), width, WATERMARK);

    let text = layout(
        ui,
        &[Span::new(message, theme::regular(13.0), ERR_TEXT)],
        Some(19.0),
        420.0 - 16.0 - 8.0,
        usize::MAX,
    );
    let name = line(ui, "Umicraft", theme::semibold(24.0), TEXT);
    let logo_height = 56.0 * assets::MARK_RATIO;
    let total = logo_height + 14.0 + name.size().y + 14.0 + 6.0 + text.size().y;
    let center_x = origin.x + 300.0;
    let mut y = origin.y + (380.0 - total) / 2.0;
    widgets::mark(ui, Pos2::new(center_x - 28.0, y), 56.0, TEXT);
    y += logo_height + 14.0;
    let name_x = center_x - name.size().x / 2.0;
    let name_height = name.size().y;
    ui.painter().galley(Pos2::new(name_x, y), name, TEXT);
    y += name_height + 14.0 + 6.0;
    let row_width = 16.0 + 8.0 + text.size().x;
    let x = center_x - row_width / 2.0;
    widgets::icon(
        ui,
        assets::ERROR,
        Pos2::new(x + 8.0, y + 9.5),
        16.0,
        ERR_ICON,
    );
    ui.painter().galley(Pos2::new(x + 24.0, y), text, ERR_TEXT);
}
