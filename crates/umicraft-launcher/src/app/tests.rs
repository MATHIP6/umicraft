// SPDX-License-Identifier: MIT OR Apache-2.0

//! The window driven off screen with `egui_kittest`: every state of the design
//! is laid out (the harness fails on a missing glyph, and the message pile
//! asserts it fits), and the clicks and keys produce the right commands.
//!
//! `renders_every_state` also draws them with wgpu; it needs a GPU and is
//! ignored by default. Set `UMICRAFT_LAUNCHER_SCREENS` to a directory to keep
//! the images:
//!
//! ```text
//! UMICRAFT_LAUNCHER_SCREENS=/tmp/screens cargo test -p umicraft-launcher --bin umicraft-launcher -- --ignored
//! ```

use eframe::egui::{self, Key};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use semver::Version;
use umicraft_assets::progress::ProgressSnapshot;
use umicraft_assets::setup::SetupStep;
use umicraft_launcher::channel::Channel;
use umicraft_launcher::decision::Installed;
use umicraft_launcher::i18n::Language;
use umicraft_launcher::view::LauncherView;
use umicraft_launcher::worker::{Command, Event, Failure, ReleaseInfo, Warning};

use super::{assets, panel, screen, theme};

const NIGHTLY: &str = "0.4.0-nightly.20261128+g7a103a0";

/// A view, the download progress, and the commands the window sent.
struct Scene {
    view: LauncherView,
    progress: ProgressSnapshot,
    ui: screen::UiState,
    commands: Vec<Command>,
}

impl Scene {
    fn new(channel: Channel, events: Vec<Event>) -> Self {
        let (mut view, _) = LauncherView::start(channel);
        for event in events {
            view.apply(event);
        }
        Self {
            view,
            progress: ProgressSnapshot::default(),
            ui: screen::UiState::default(),
            commands: Vec::new(),
        }
    }

    fn in_language(mut self, language: Language) -> Self {
        self.ui = screen::UiState::new(language);
        self
    }

    fn with_progress(mut self, progress: ProgressSnapshot) -> Self {
        self.progress = progress;
        self
    }
}

fn installed(channel: Channel, version: &str) -> Installed {
    Installed {
        channel,
        version: Version::parse(version).unwrap_or_else(|e| panic!("{e}")),
    }
}

fn release(version: &str) -> Event {
    Event::Release(ReleaseInfo {
        version: Version::parse(version).unwrap_or_else(|e| panic!("{e}")),
        notes_url: "https://github.com/MATHIP6/umicraft/releases/tag/v0.3.0".into(),
    })
}

fn stable() -> Installed {
    installed(Channel::Stable, "0.3.0")
}

fn harness(scene: Scene, pixels_per_point: f32) -> Harness<'static, Scene> {
    Harness::builder()
        .with_size(theme::WINDOW_SIZE)
        .with_pixels_per_point(pixels_per_point)
        .with_context_setup(assets::install)
        .build_ui_state(
            |ui, scene: &mut Scene| {
                window(ui, |ui| {
                    let command = screen::draw(ui, &mut scene.view, &scene.progress, &mut scene.ui);
                    scene.commands.extend(command);
                });
            },
            scene,
        )
}

/// Draws `add` on the window's background over the whole harness: kittest
/// frames the test ui with an 8 point margin the real window does not have.
fn window(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let rect = ui.max_rect().expand(8.0);
    ui.set_clip_rect(rect);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        panel().show(ui, add);
    });
}

/// Runs a few frames: spinners never let the harness settle.
fn settle(harness: &mut Harness<'_, Scene>) {
    harness.run_steps(4);
}

/// Every state of the design (§6), by name.
fn states() -> Vec<(&'static str, Scene)> {
    let long_reason = "error sending request for url (https://mathip6.github.io/umicraft/channels/nightly.json): client error (Connect): dns error: failed to lookup address information";
    vec![
        ("1-checking", Scene::new(Channel::Stable, vec![])),
        (
            "2-client-download",
            Scene::new(Channel::Stable, vec![release("0.3.0")]).with_progress(ProgressSnapshot {
                bytes_done: 4_200_000,
                bytes_total: 16_300_000,
                ..ProgressSnapshot::default()
            }),
        ),
        (
            "3-assets-checking",
            Scene::new(
                Channel::Stable,
                vec![release("0.3.0"), Event::Installed(stable())],
            ),
        ),
        (
            "3-client-jar",
            Scene::new(
                Channel::Stable,
                vec![
                    release("0.3.0"),
                    Event::Installed(stable()),
                    Event::AssetsStep(SetupStep::DownloadingClientJar),
                ],
            )
            .with_progress(ProgressSnapshot {
                bytes_done: 2_100_000,
                bytes_total: 5_500_000,
                ..ProgressSnapshot::default()
            }),
        ),
        (
            "3-assets-objects",
            Scene::new(
                Channel::Stable,
                vec![
                    release("0.3.0"),
                    Event::Installed(stable()),
                    Event::AssetsStep(SetupStep::DownloadingObjects),
                ],
            )
            .with_progress(ProgressSnapshot {
                objects_done: 1234,
                objects_total: 3170,
                ..ProgressSnapshot::default()
            }),
        ),
        (
            "4-ready",
            Scene::new(
                Channel::Stable,
                vec![release("0.3.0"), Event::Ready(stable())],
            ),
        ),
        ("5-launching", {
            let mut scene = Scene::new(
                Channel::Stable,
                vec![release("0.3.0"), Event::Ready(stable())],
            );
            let _ = scene.view.play();
            scene
        }),
        (
            "6-downgrade",
            Scene::new(
                Channel::Stable,
                vec![
                    release("0.3.0"),
                    Event::DowngradeOffered {
                        installed: installed(Channel::Nightly, NIGHTLY),
                        offered: Version::new(0, 3, 0),
                    },
                ],
            ),
        ),
        (
            "7-failed",
            Scene::new(
                Channel::Beta,
                vec![Event::Failed(Failure::CannotInstall(long_reason.into()))],
            ),
        ),
        (
            "7-launcher-too-old",
            Scene::new(
                Channel::Stable,
                vec![Event::Failed(Failure::LauncherTooOld {
                    required: Version::new(0, 2, 0),
                })],
            ),
        ),
        (
            "8-warnings-worst-case",
            Scene::new(
                Channel::Nightly,
                vec![
                    Event::Installed(installed(Channel::Nightly, NIGHTLY)),
                    Event::Warning(Warning::UpdateCheckFailed(long_reason.into())),
                    Event::Warning(Warning::AssetsIncomplete(long_reason.into())),
                    Event::Warning(Warning::LauncherTooOld {
                        required: Version::new(0, 2, 0),
                    }),
                    Event::Ready(installed(Channel::Nightly, NIGHTLY)),
                ],
            ),
        ),
    ]
}

#[test]
fn every_state_lays_out_with_its_glyphs_and_without_overlap() {
    for language in Language::ALL {
        for (_, scene) in states() {
            let mut harness = harness(scene.in_language(language), 1.0);
            settle(&mut harness);
            assert!(harness.state().commands.is_empty());
        }
    }
}

#[test]
fn the_french_window_plays_and_opens_its_menu() {
    let ready = Scene::new(
        Channel::Beta,
        vec![release("0.3.0"), Event::Ready(stable())],
    )
    .in_language(Language::French);
    let mut harness = harness(ready, 1.0);
    settle(&mut harness);
    harness
        .get_by_label(&Language::French.channel_selector(Channel::Beta))
        .click();
    settle(&mut harness);
    assert!(harness.query_by_label("Bêta").is_some());
    harness.key_press(Key::Escape);
    settle(&mut harness);
    harness.get_by_label("Jouer").click();
    settle(&mut harness);
    assert_eq!(harness.state().commands, vec![Command::Play]);
}

#[test]
fn the_startup_error_lays_out() {
    let mut harness = Harness::builder()
        .with_size(theme::WINDOW_SIZE)
        .with_context_setup(assets::install)
        .build_ui(|ui| {
            for language in Language::ALL {
                let message = language.startup_error("no data directory");
                window(ui, |ui| screen::startup_error(ui, &message));
            }
        });
    harness.run_steps(2);
}

#[test]
fn play_starts_only_when_ready() {
    let mut checking = harness(Scene::new(Channel::Stable, vec![]), 1.0);
    settle(&mut checking);
    checking.get_by_label("Play").click();
    settle(&mut checking);
    assert!(checking.state().commands.is_empty());

    let ready = Scene::new(
        Channel::Stable,
        vec![release("0.3.0"), Event::Ready(stable())],
    );
    let mut ready = harness(ready, 1.0);
    settle(&mut ready);
    ready.get_by_label("Play").click();
    settle(&mut ready);
    assert_eq!(ready.state().commands, vec![Command::Play]);
}

#[test]
fn the_channel_menu_selects_a_channel() {
    let ready = Scene::new(
        Channel::Stable,
        vec![release("0.3.0"), Event::Ready(stable())],
    );
    let mut harness = harness(ready, 1.0);
    settle(&mut harness);
    harness.get_by_label("Channel: Stable").click();
    settle(&mut harness);
    harness.get_by_label("Nightly").click();
    settle(&mut harness);
    assert_eq!(
        harness.state().commands,
        vec![Command::Prepare(Channel::Nightly)]
    );
    assert!(
        harness.query_by_label("Nightly").is_none(),
        "the menu closed"
    );
}

#[test]
fn escape_closes_the_menu_and_the_arrows_choose() {
    let ready = Scene::new(
        Channel::Stable,
        vec![release("0.3.0"), Event::Ready(stable())],
    );
    let mut harness = harness(ready, 1.0);
    settle(&mut harness);
    harness.get_by_label("Channel: Stable").click();
    settle(&mut harness);
    harness.key_press(Key::Escape);
    settle(&mut harness);
    assert!(harness.query_by_label("Beta").is_none());
    assert!(harness.state().commands.is_empty());

    harness.get_by_label("Channel: Stable").click();
    settle(&mut harness);
    harness.key_press(Key::ArrowDown);
    settle(&mut harness);
    harness.key_press(Key::Enter);
    settle(&mut harness);
    assert_eq!(
        harness.state().commands,
        vec![Command::Prepare(Channel::Beta)]
    );
}

#[test]
fn the_channel_cannot_change_while_busy() {
    let mut harness = harness(Scene::new(Channel::Stable, vec![]), 1.0);
    settle(&mut harness);
    harness.get_by_label("Channel: Stable").click();
    settle(&mut harness);
    assert!(harness.query_by_label("Nightly").is_none());
}

#[test]
fn the_downgrade_buttons_answer() {
    for (label, accept) in [("Install 0.3.0", true), ("Keep 0.4.0-nightl…", false)] {
        let scene = states()
            .into_iter()
            .find_map(|(name, scene)| (name == "6-downgrade").then_some(scene))
            .unwrap_or_else(|| panic!("no downgrade state"));
        let mut harness = harness(scene, 1.0);
        settle(&mut harness);
        harness.get_by_label(label).click();
        settle(&mut harness);
        assert_eq!(
            harness.state().commands,
            vec![Command::ResolveDowngrade(accept)]
        );
    }
}

#[test]
fn retry_restarts_the_channel() {
    let failed = Scene::new(
        Channel::Beta,
        vec![Event::Failed(Failure::CannotInstall("offline".into()))],
    );
    let mut harness = harness(failed, 1.0);
    settle(&mut harness);
    harness.get_by_label("Retry").click();
    settle(&mut harness);
    assert_eq!(
        harness.state().commands,
        vec![Command::Prepare(Channel::Beta)]
    );
}

#[test]
fn a_url_in_a_message_becomes_a_link_without_its_punctuation() {
    let text =
        "Update check failed: error sending request for url (https://example.org/a.json): dns";
    let (spans, link) = screen::notice_spans(text, theme::WARN_TEXT);
    let (url, range) = link.unwrap_or_else(|| panic!("no link"));
    assert_eq!(url, "https://example.org/a.json");
    assert_eq!(spans[1].text, "example.org/a.json");
    assert_eq!(spans[2].text, "): dns");
    let start = "Update check failed: error sending request for url ("
        .chars()
        .count();
    assert_eq!(range, start..start + "example.org/a.json".len());
    assert!(screen::notice_spans("offline", theme::WARN_TEXT)
        .1
        .is_none());
}

#[test]
fn the_status_line_follows_the_stage() {
    let ready = Scene::new(Channel::Stable, vec![Event::Ready(stable())]);
    let status = screen::status(&ready.view, &ProgressSnapshot::default(), Language::English);
    assert_eq!(status.icon, Some(screen::StatusIcon::Check));
    assert_eq!(status.text, "Ready to play.");
    let status = screen::status(&ready.view, &ProgressSnapshot::default(), Language::French);
    assert_eq!(status.text, "Prêt à jouer.");

    let objects = Scene::new(
        Channel::Stable,
        vec![
            Event::Installed(stable()),
            Event::AssetsStep(SetupStep::DownloadingObjects),
        ],
    );
    let progress = ProgressSnapshot {
        objects_done: 1234,
        objects_total: 3170,
        ..ProgressSnapshot::default()
    };
    let status = screen::status(&objects.view, &progress, Language::English);
    assert_eq!(status.icon, None);
    let (fraction, counter) = status.bar.unwrap_or_else(|| panic!("no bar"));
    assert!((fraction - 1234.0 / 3170.0).abs() < 1e-6);
    assert_eq!(counter, "1234 / 3170 files");
    let status = screen::status(&objects.view, &progress, Language::French);
    assert_eq!(
        status.bar.map(|(_, counter)| counter),
        Some("1234 / 3170 fichiers".to_owned())
    );

    // No total yet: a spinner instead of an empty bar.
    let status = screen::status(
        &objects.view,
        &ProgressSnapshot::default(),
        Language::English,
    );
    assert_eq!(status.icon, Some(screen::StatusIcon::Spinner));
}

#[test]
#[ignore = "needs a GPU adapter for wgpu"]
fn renders_every_state() {
    let out = std::env::var_os("UMICRAFT_LAUNCHER_SCREENS").map(std::path::PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("{e}"));
    }
    for (language, scale) in [
        (Language::English, 1.0),
        (Language::English, 2.0),
        (Language::French, 1.0),
        (Language::French, 2.0),
    ] {
        let mut scenes = states();
        let beta = installed(Channel::Beta, "0.4.0-beta.2");
        let menu = Scene::new(
            Channel::Beta,
            vec![release("0.4.0-beta.2"), Event::Ready(beta)],
        );
        scenes.push(("menu-open", menu));
        let prefix = match language {
            Language::English => "en",
            Language::French => "fr",
        };
        for (name, scene) in scenes {
            let scene = scene.in_language(language);
            let mut harness = Harness::builder()
                .with_size(theme::WINDOW_SIZE)
                .with_pixels_per_point(scale)
                .with_context_setup(assets::install)
                .wgpu()
                .build_ui_state(
                    |ui, scene: &mut Scene| {
                        window(ui, |ui| {
                            let _ =
                                screen::draw(ui, &mut scene.view, &scene.progress, &mut scene.ui);
                        });
                    },
                    scene,
                );
            harness.run_steps(4);
            if name == "menu-open" {
                harness
                    .get_by_label(&language.channel_selector(Channel::Beta))
                    .click();
                harness.run_steps(4);
            }
            let image = harness.render().unwrap_or_else(|e| panic!("{name}: {e}"));
            let expected = (theme::WINDOW_SIZE[0] * scale) as u32;
            assert_eq!(image.width(), expected, "{name}");
            if let Some(dir) = &out {
                let path = dir.join(format!("{prefix}-{name}@{scale}x.png"));
                image
                    .save(&path)
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            }
        }
    }
}
