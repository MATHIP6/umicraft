// SPDX-License-Identifier: MIT OR Apache-2.0

//! Command-line arguments for `umicraft-client`.
//!
//! Five modes are available: the windowed client (the default), the headless
//! screenshot path (`--screenshot PATH`), the headless scripted session
//! (`--headless`) that spec §11 wants for the integration suite, the
//! server-less UI acceptance run (`--ui-demo`), and the server-less M5/M6 block
//! acceptance run (`--block-demo`).

use std::path::PathBuf;
use std::time::Duration;

use crate::options::RENDER_DISTANCE;

/// The acceptance camera views for `--block-demo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoView {
    /// The existing four-row camera plus the new M6 wing.
    Overview,
    /// Ground/AO/water at noon.
    Day,
    /// Same camera at midnight.
    Night,
    /// Inside the cave looking at the glowstone falloff.
    Cave,
    /// Close-up of water/glass/leaves against stone.
    Transparency,
    /// View of entities from behind.
    Back,
    /// Close-up of player dual-layer clothing (Steve & Alex).
    Closeup,
    /// Walk cycle animation decomposition showing leg/arm swinging phases.
    WalkCycle,
    /// Exhibition lineup of all Minecraft 1.8 mobs.
    Mobs,
}

impl DemoView {
    /// Parses a view name, returning an error for unknown values.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "overview" => Ok(Self::Overview),
            "day" => Ok(Self::Day),
            "night" => Ok(Self::Night),
            "cave" => Ok(Self::Cave),
            "transparency" => Ok(Self::Transparency),
            "back" => Ok(Self::Back),
            "closeup" => Ok(Self::Closeup),
            "walk-cycle" | "walk" => Ok(Self::WalkCycle),
            "mobs" | "all" | "all-mobs" => Ok(Self::Mobs),
            other => Err(format!(
                "unknown demo view {other:?}; must be one of overview, day, night, cave, transparency, back, closeup, walk-cycle, mobs"
            )),
        }
    }

    /// Returns the default world time in ticks for this view.
    pub fn default_time(self) -> i64 {
        match self {
            Self::Overview | Self::Back | Self::Closeup | Self::WalkCycle | Self::Mobs => 6000,
            Self::Day => 6000,
            Self::Night => 18000,
            Self::Cave => 6000,
            Self::Transparency => 6000,
        }
    }

    /// Returns the view name as a static string.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Day => "day",
            Self::Night => "night",
            Self::Cave => "cave",
            Self::Transparency => "transparency",
            Self::Back => "back",
            Self::Closeup => "closeup",
            Self::WalkCycle => "walk-cycle",
            Self::Mobs => "mobs",
        }
    }
}

/// Usage text shown by `--help` and on argument errors.
pub const USAGE: &str = "\
usage: umicraft-client [<host> <port>] [options]
       umicraft-client --ui-demo [--screenshot PATH] [options]
       umicraft-client --hud-demo [--hud-view NAME] [--screenshot PATH] [options]
       umicraft-client --block-demo [--screenshot PATH] [options]
       umicraft-client --entity-demo [--screenshot PATH] [options]
       umicraft-client --bench-scene [--bench-origin N] [--bench-frames N] [options]
  <host> <port>       Minecraft 1.8 server (protocol 47). The window connects to it
                      at start; without it the window opens on the title screen.
                      Required with --headless and --screenshot; not needed with
                      --ui-demo, --hud-demo, --block-demo or --entity-demo

options:
  --name NAME         offline username (default: umicraft)
  --username NAME --uuid UUID --accessToken TOKEN
                      launcher session: log in to online-mode servers
                      (also UMICRAFT_USERNAME, UMICRAFT_UUID, UMICRAFT_ACCESS_TOKEN)
  --view-distance N   requested chunk view distance, 2-32 (default: 8)
  --screenshot PATH   render one offscreen PNG to PATH instead of opening a window
  --collect-secs N    world collection time for screenshots (default: 8)
  --headless          run a scripted session without a window and print a report
  --play-secs N       duration of the headless session (default: 60)
  --script NAME       headless script: default (walk, break, place), idle, or
                      movement (the 60 s parity-harness script), or combat (the
                      60 s combat script: strikes, a use, a jump strike), or e1 (the
                      tick-driven E.2 parity scenario; needs --state-log)
  --state-log FILE    write the per-tick player state CSV of the e1 script
  --handshake-host H  address sent in the handshake instead of <host> (to record a
                      session with umicraft-packet-logger on a public server)
  --chat MESSAGE      chat line the headless session sends when it is placed
  --ui-demo           drive the scripted M4 debug screen without a server or GPU;
                      combine with --screenshot to render the same screen offscreen
  --hud-demo          build the M10 HUD (styled chat, sidebar, tab list, title,
                      action bar) and the options screens from scripted server
                      packets; no server or GPU unless --screenshot is given
  --hud-view NAME     scene of --hud-demo: overview, tab, chat, menu, options,
                      controls, chat-options, title, servers, options-ember, options-amethyst,
                      sign, sign-wall
                      (default: overview)
  --synthetic-panorama  with --hud-demo --hud-view title: draw generated gradient
                      faces instead of the panorama of the user's jar
  --block-demo        mesh and report the M5/M6 acceptance blocks from the official
                      1.8.8 jar; no server or GPU unless --screenshot is given
  --bench-scene       draw a fixed synthetic world along a scripted camera path
                      offscreen and print the frame time (mean, p95, p99) and the
                      GPU time per group; no server (F2-0c)
  --bench-origin N    centre of --bench-scene on both axes, in blocks (default: 0;
                      try 1000000 to test precision far from the origin)
  --bench-frames N    measured frames of --bench-scene (default: 600)
  --bench-no-cave-culling  draw --bench-scene without cave culling (to compare)
  --bench-workers N   mesh workers of --bench-stream (default 0: automatic)
  --bench-stream      with --bench-scene: load the world as one burst of chunks
                      through the real mesh pool and report the frames meanwhile
  --bench-flight      fly 192 blocks at 16 blocks/s over the --bench-scene world at
                      --view-distance, chunks streamed in and out through the real
                      mesh pool, and report frame times, lows, GPU time and draws
  --bench-ab SWITCH   with --bench-flight: then compare SWITCH off and on in
                      alternating blocks (B A A B) at the end of the flight;
                      SWITCH: cave-culling, face-culling, multi-draw
  --bench-pipelined   with --bench-flight: overlap each frame's CPU work with the
                      previous frame's GPU work, as a game does, instead of
                      waiting for the GPU after every frame
  --entity-demo       mesh and report the M8 acceptance entities (Steve, Alex,
                      Zombie, Cow, Item); no server or GPU unless --screenshot is given
  --mob NAME          render a single mob by name (e.g. creeper, zombie, cow, or 'list')
  --dump-mobs DIR     render each mob individually 1-by-1 to PNG images in DIR
  --resource-pack PATH path to a resource pack directory or .zip (repeatable)
  --setup-assets      download and verify official 1.8.8 assets then exit
  --no-audio          start without the sound engine (no device, no thread)
  --safe-mode         start without loading any external mod (also entered
                      automatically after a run that did not exit cleanly)
  --audio-probe       play a few sound events on the system device and exit
  --profile           enable runtime profiling and per-frame allocation tracking at start
  --time N            world time in ticks (signed; default: 6000 noon)
  --demo-view NAME    acceptance camera: overview, day, night, cave, transparency,
                      back, closeup, walk-cycle, mobs (default: overview)
  --backend NAME      graphics backend: dx12, vulkan, or all (default: all)
  --width N           framebuffer width (default: 1280)
  --height N          framebuffer height (default: 720)
  --help, -h          print this help";

/// The scenes of `--hud-demo`.
pub const HUD_VIEWS: [&str; 30] = [
    "overview",
    "tab",
    "chat",
    "menu",
    "options",
    "options-ember",
    "options-amethyst",
    "video",
    "controls",
    "chat-options",
    "sounds",
    "skin",
    "language",
    "packs",
    "title",
    "title-modern",
    "servers",
    "server-edit",
    "connecting",
    "disconnected",
    "stats",
    "stats-blocks",
    "stats-items",
    "achievements",
    "mods",
    "mods_list",
    "hud-editor",
    "hud-editor-list",
    "sign",
    "sign-wall",
];

/// The scripted sessions the headless mode knows.
pub const SCRIPTS: [&str; 8] = [
    "default", "idle", "movement", "combat", "e1", "e2", "e3", "e4",
];

/// The top-level mode selected by the parsed arguments.
///
/// [`Args::mode`] fixes the dispatch precedence: a UI demo wins over the block
/// demo, which wins over the entity demo, which wins over the headless session,
/// which wins over the terrain screenshot, which wins over the windowed client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The interactive windowed client.
    Windowed,
    /// The offscreen terrain screenshot.
    Screenshot,
    /// The reproducible benchmark scene (F2-0c).
    BenchScene,
    /// The scripted headless session.
    Headless,
    /// The server-less scripted UI acceptance run.
    UiDemo,
    /// The server-less M10 HUD, chat and options acceptance run.
    HudDemo,
    /// The server-less M5 block-model acceptance run.
    BlockDemo,
    /// The server-less M8 entity acceptance run.
    EntityDemo,
    /// First-run download and verification of official assets.
    SetupAssets,
    /// Plays a few sounds on the system audio device and exits.
    AudioProbe,
}

/// Parsed client options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    /// Server host name or IP; `None` in the server-less UI demo mode.
    pub host: Option<String>,
    /// Server port; `None` in the server-less UI demo mode.
    pub port: Option<u16>,
    /// Offline-mode username.
    pub name: String,
    /// The launcher session of `--username`, `--uuid` and `--accessToken`;
    /// filled by `main` (see [`crate::launch_session`]), `None` = offline.
    pub session: Option<umicraft_auth::Session>,
    /// Requested chunk view distance.
    pub view_distance: u8,
    /// Offscreen output path; `None` opens a window.
    pub screenshot: Option<PathBuf>,
    /// How long to collect chunks before a screenshot.
    pub collect: Duration,
    /// Whether the scripted headless session is requested.
    pub headless: bool,
    /// How long the headless session plays.
    pub play: Duration,
    /// The scripted session of the headless mode.
    pub script: String,
    /// Where the `e1` script writes its per-tick state log (phase E.2).
    pub state_log: Option<PathBuf>,
    /// A chat line the headless session sends once the player is placed.
    pub chat: Option<String>,
    /// The address written in the `Handshake`, when it differs from `host`
    /// (a packet logger on `127.0.0.1` in front of a server that checks it).
    pub handshake_host: Option<String>,
    /// Whether the server-less scripted UI acceptance run is requested.
    pub ui_demo: bool,
    /// Whether the server-less M10 HUD acceptance run is requested.
    pub hud_demo: bool,
    /// The scene of `--hud-demo`; one of [`HUD_VIEWS`].
    pub hud_view: String,
    /// Use generated gradient faces for the title panorama of `--hud-demo`.
    pub synthetic_panorama: bool,
    /// Whether the server-less M5/M6 block acceptance run is requested.
    pub block_demo: bool,
    /// Whether the reproducible benchmark scene is requested (F2-0c).
    pub bench_scene: bool,
    /// Specific benchmark scenario for competitive performance testing:
    /// "empty", "chunks8", "chunks16", "chunks24", "entities50", "entities100", "entities200", "pvp", "particles", "mixed".
    pub bench_scenario: Option<String>,
    /// X and Z, in blocks, of the centre of the benchmark scene.
    pub bench_origin: i32,
    /// Measured frames of the benchmark scene.
    pub bench_frames: u32,
    /// Whether the benchmark scene draws without cave culling (F2-3d).
    pub bench_no_cave_culling: bool,
    /// Whether the benchmark loads its world as a burst of chunks through the
    /// real meshing pipeline and measures the frames meanwhile (F2-4).
    pub bench_stream: bool,
    /// Mesh workers of `--bench-stream` and `--bench-flight`; `0` is automatic.
    pub bench_workers: u8,
    /// Whether the benchmark flies over the scene with chunks streamed in and
    /// out (perf 3, P3-0a).
    pub bench_flight: bool,
    /// The renderer switch `--bench-ab` compares after the flight (P3-0b).
    pub bench_ab: Option<crate::demos::bench_flight::BenchSwitch>,
    /// Whether `--bench-flight` keeps one frame in flight on the GPU instead
    /// of waiting for it after every frame.
    pub bench_pipelined: bool,
    /// Whether the server-less M8 entity acceptance run is requested.
    pub entity_demo: bool,
    /// Specific mob name to view or screenshot in entity demo (e.g. "creeper", "cow").
    pub mob: Option<String>,
    /// Directory to export individual PNG screenshots of all mobs 1 by 1.
    pub dump_mobs: Option<PathBuf>,
    /// Whether asset setup/download was explicitly requested.
    pub setup_assets: bool,
    /// Whether the sound engine stays off (`--no-audio`).
    pub no_audio: bool,
    /// Whether external mods stay unloaded for this run (`--safe-mode`, spec §8.6).
    pub safe_mode: bool,
    /// Whether the audio probe was requested (`--audio-probe`).
    pub audio_probe: bool,
    /// Whether runtime profiling and allocation tracking start enabled (`--profile`).
    pub profile: bool,
    /// Active resource pack paths, layered in argument order.
    pub resource_packs: Vec<PathBuf>,
    /// World time in ticks (signed; default: 6000 noon). Only used by `--block-demo`.
    pub time: i64,
    /// Acceptance camera view for `--block-demo`.
    pub demo_view: DemoView,
    /// Explicitly requested graphics backend ("dx12", "vulkan", "all").
    pub backend: Option<String>,
    /// Framebuffer width.
    pub width: u32,
    /// Framebuffer height.
    pub height: u32,
}

impl Args {
    /// The server endpoint, when this mode talks to a server.
    ///
    /// A server-less demo without positional arguments has no endpoint; every
    /// other mode is rejected by [`Self::parse`] before it reaches this method.
    #[must_use]
    pub fn server(&self) -> Option<(&str, u16)> {
        match (self.host.as_deref(), self.port) {
            (Some(host), Some(port)) => Some((host, port)),
            _ => None,
        }
    }

    /// The dispatch mode of these arguments.
    ///
    /// `--ui-demo` wins over `--block-demo`; the block demo wins over
    /// `--entity-demo`; the entity demo wins over `--headless` and `--screenshot`;
    /// `--headless` wins over `--screenshot`.
    #[must_use]
    pub fn mode(&self) -> Mode {
        if self.setup_assets {
            Mode::SetupAssets
        } else if self.audio_probe {
            Mode::AudioProbe
        } else if self.ui_demo {
            Mode::UiDemo
        } else if self.hud_demo {
            Mode::HudDemo
        } else if self.block_demo {
            Mode::BlockDemo
        } else if self.bench_scene {
            Mode::BenchScene
        } else if self.entity_demo || self.mob.is_some() || self.dump_mobs.is_some() {
            Mode::EntityDemo
        } else if self.headless {
            Mode::Headless
        } else if self.screenshot.is_some() {
            Mode::Screenshot
        } else {
            Mode::Windowed
        }
    }

    /// Parses argv-style words (without the program name).
    ///
    /// # Errors
    /// A human-readable message including [`USAGE`] for missing values,
    /// unknown flags, or out-of-range numbers.
    pub fn parse(words: &[String]) -> Result<Self, String> {
        let help = || format!("missing/invalid arguments\n{USAGE}");
        let mut host = None;
        let mut port = None;
        let mut name = "umicraft".to_string();
        let mut view_distance = 8_u8;
        let mut screenshot = None;
        let mut collect_secs = 8.0_f64;
        let mut headless = false;
        let mut play_secs = 60.0_f64;
        let mut script = "default".to_string();
        let mut chat = None;
        let mut state_log = None;
        let mut handshake_host = None;
        let mut ui_demo = false;
        let mut hud_demo = false;
        let mut synthetic_panorama = false;
        let mut hud_view = HUD_VIEWS[0].to_string();
        let mut block_demo = false;
        let mut bench_scene = false;
        let mut bench_scenario = None;
        let mut bench_origin = 0_i32;
        let mut bench_frames = 600_u32;
        let mut bench_no_cave_culling = false;
        let mut bench_stream = false;
        let mut bench_workers = 0_u8;
        let mut bench_flight = false;
        let mut bench_ab = None;
        let mut bench_pipelined = false;
        let mut entity_demo = false;
        let mut mob = None;
        let mut dump_mobs = None;
        let mut setup_assets = false;
        let mut no_audio = false;
        let mut safe_mode = false;
        let mut audio_probe = false;
        let mut profile = false;
        let mut resource_packs = Vec::new();
        let mut time = 6000_i64;
        let mut demo_view = DemoView::Overview;
        let mut backend = None;
        let mut width = 1280_u32;
        let mut height = 720_u32;

        let mut index = 0;
        while index < words.len() {
            match words[index].as_str() {
                "--help" | "-h" => return Err(USAGE.to_string()),
                "--name" => {
                    name = words.get(index + 1).ok_or_else(help)?.clone();
                    index += 2;
                }
                "--view-distance" => {
                    view_distance = parse_number(words.get(index + 1), "--view-distance")?;
                    index += 2;
                }
                "--screenshot" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    if value.is_empty() {
                        return Err(format!("--screenshot needs a path\n{USAGE}"));
                    }
                    screenshot = Some(PathBuf::from(value));
                    index += 2;
                }
                "--collect-secs" => {
                    collect_secs = parse_number(words.get(index + 1), "--collect-secs")?;
                    index += 2;
                }
                "--headless" => {
                    headless = true;
                    index += 1;
                }
                "--play-secs" => {
                    play_secs = parse_number(words.get(index + 1), "--play-secs")?;
                    index += 2;
                }
                "--script" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    if !SCRIPTS.contains(&value.as_str()) {
                        return Err(format!(
                            "--script must be one of {SCRIPTS:?}, got {value:?}\n{USAGE}"
                        ));
                    }
                    script = value.clone();
                    index += 2;
                }
                "--handshake-host" => {
                    handshake_host = Some(words.get(index + 1).ok_or_else(help)?.clone());
                    index += 2;
                }
                "--state-log" => {
                    state_log = Some(PathBuf::from(words.get(index + 1).ok_or_else(help)?));
                    index += 2;
                }
                "--chat" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    chat = Some(value.clone());
                    index += 2;
                }
                "--ui-demo" => {
                    ui_demo = true;
                    index += 1;
                }
                "--hud-demo" => {
                    hud_demo = true;
                    index += 1;
                }
                "--synthetic-panorama" => {
                    synthetic_panorama = true;
                    index += 1;
                }
                "--hud-view" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    if !HUD_VIEWS.contains(&value.as_str()) {
                        return Err(format!(
                            "--hud-view must be one of {}, got {value}\n{USAGE}",
                            HUD_VIEWS.join(", ")
                        ));
                    }
                    hud_view = value.clone();
                    index += 2;
                }
                "--block-demo" => {
                    block_demo = true;
                    index += 1;
                }
                "--bench-scene" => {
                    bench_scene = true;
                    index += 1;
                }
                "--bench-scenario" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    bench_scenario = Some(value.clone());
                    bench_scene = true;
                    index += 2;
                }
                "--bench-origin" => {
                    bench_origin = parse_number(words.get(index + 1), "--bench-origin")?;
                    index += 2;
                }
                "--bench-workers" => {
                    bench_workers = parse_number(words.get(index + 1), "--bench-workers")?;
                    index += 2;
                }
                "--bench-stream" => {
                    bench_stream = true;
                    index += 1;
                }
                "--bench-flight" => {
                    bench_flight = true;
                    bench_scene = true;
                    index += 1;
                }
                "--bench-ab" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    let switch =
                        crate::demos::bench_flight::BenchSwitch::parse(value).ok_or_else(|| {
                            format!(
                                "--bench-ab takes one of: {}, got {value}\n{USAGE}",
                                crate::demos::bench_flight::BenchSwitch::NAMES
                            )
                        })?;
                    bench_ab = Some(switch);
                    bench_flight = true;
                    bench_scene = true;
                    index += 2;
                }
                "--bench-pipelined" => {
                    bench_pipelined = true;
                    bench_flight = true;
                    bench_scene = true;
                    index += 1;
                }
                "--bench-no-cave-culling" => {
                    bench_no_cave_culling = true;
                    index += 1;
                }
                "--bench-frames" => {
                    bench_frames = parse_number(words.get(index + 1), "--bench-frames")?;
                    index += 2;
                }
                "--entity-demo" => {
                    entity_demo = true;
                    index += 1;
                }
                "--mob" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    if value.is_empty() {
                        return Err(format!("--mob needs a name\n{USAGE}"));
                    }
                    mob = Some(value.clone());
                    index += 2;
                }
                "--dump-mobs" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    if value.is_empty() {
                        return Err(format!("--dump-mobs needs a directory path\n{USAGE}"));
                    }
                    dump_mobs = Some(PathBuf::from(value));
                    index += 2;
                }
                "--setup-assets" => {
                    setup_assets = true;
                    index += 1;
                }
                "--no-audio" => {
                    no_audio = true;
                    index += 1;
                }
                "--safe-mode" => {
                    safe_mode = true;
                    index += 1;
                }
                "--audio-probe" => {
                    audio_probe = true;
                    index += 1;
                }
                "--profile" => {
                    profile = true;
                    index += 1;
                }
                "--resource-pack" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    if value.is_empty() {
                        return Err(format!("--resource-pack needs a path\n{USAGE}"));
                    }
                    resource_packs.push(PathBuf::from(value));
                    index += 2;
                }
                "--time" => {
                    time = parse_number(words.get(index + 1), "--time")?;
                    index += 2;
                }
                "--demo-view" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    demo_view = DemoView::parse(value)?;
                    index += 2;
                }
                "--width" => {
                    width = parse_number(words.get(index + 1), "--width")?;
                    index += 2;
                }
                "--height" => {
                    height = parse_number(words.get(index + 1), "--height")?;
                    index += 2;
                }
                "--backend" => {
                    let value = words.get(index + 1).ok_or_else(help)?;
                    let lower = value.to_ascii_lowercase();
                    match lower.as_str() {
                        "dx12" | "directx12" | "vulkan" | "vk" | "all" | "auto" => {
                            backend = Some(lower);
                        }
                        other => {
                            return Err(format!(
                                "--backend must be one of 'dx12', 'vulkan', 'all'; got {other:?}\n{USAGE}"
                            ));
                        }
                    }
                    index += 2;
                }
                other if host.is_none() => {
                    host = Some(other.to_string());
                    index += 1;
                }
                other if port.is_none() => {
                    port =
                        Some(other.parse().map_err(|_| {
                            format!("port must be 1-65535, got {other:?}\n{USAGE}")
                        })?);
                    index += 1;
                }
                other => return Err(format!("unexpected argument {other:?}\n{USAGE}")),
            }
        }

        if port == Some(0) {
            return Err(format!("port must be 1-65535\n{USAGE}"));
        }
        if !RENDER_DISTANCE.contains(&view_distance) {
            return Err(format!(
                "--view-distance must be {}-{}, got {view_distance}\n{USAGE}",
                RENDER_DISTANCE.start(),
                RENDER_DISTANCE.end()
            ));
        }
        if !(0.2..=300.0).contains(&collect_secs) {
            return Err(format!(
                "--collect-secs must be 0.2-300, got {collect_secs}\n{USAGE}"
            ));
        }
        if !(1.0..=3600.0).contains(&play_secs) {
            return Err(format!(
                "--play-secs must be 1-3600, got {play_secs}\n{USAGE}"
            ));
        }
        if !(1..=100_000).contains(&bench_frames) {
            return Err(format!(
                "--bench-frames must be 1-100000, got {bench_frames}\n{USAGE}"
            ));
        }
        if bench_origin.unsigned_abs() > 29_000_000 {
            return Err(format!(
                "--bench-origin must be within 29000000 of 0, got {bench_origin}\n{USAGE}"
            ));
        }
        if !(64..=7680).contains(&width) || !(64..=4320).contains(&height) {
            return Err(format!(
                "framebuffer must be 64-7680 × 64-4320, got {width}×{height}\n{USAGE}"
            ));
        }

        // The demos and the windowed client can run without a server: the
        // window then opens on the title screen (ADR-0044). Headless and
        // screenshot sessions keep the M1-M3 contract of an explicit host and
        // port, and a lone host is never accepted.
        let serverless_demo = ui_demo
            || hud_demo
            || block_demo
            || bench_scene
            || entity_demo
            || mob.is_some()
            || dump_mobs.is_some()
            || setup_assets
            || audio_probe;
        let title_screen = !headless && screenshot.is_none();
        let complete = host.is_some() && port.is_some();
        let absent = host.is_none() && port.is_none();
        if !(serverless_demo || complete || (absent && title_screen)) {
            return Err(help());
        }

        Ok(Self {
            host,
            port,
            name,
            session: None,
            view_distance,
            screenshot,
            collect: Duration::from_secs_f64(collect_secs),
            headless,
            play: Duration::from_secs_f64(play_secs),
            script,
            state_log,
            chat,
            handshake_host,
            ui_demo,
            hud_demo,
            hud_view,
            synthetic_panorama,
            block_demo,
            bench_scene,
            bench_scenario,
            bench_origin,
            bench_frames,
            bench_no_cave_culling,
            bench_stream,
            bench_workers,
            bench_flight,
            bench_ab,
            bench_pipelined,
            entity_demo,
            mob,
            dump_mobs,
            setup_assets,
            no_audio,
            safe_mode,
            audio_probe,
            profile,
            resource_packs,
            time,
            demo_view,
            backend: backend
                .or_else(|| std::env::var("UMICRAFT_BACKEND").ok())
                .or_else(|| std::env::var("WGPU_BACKEND").ok()),
            width,
            height,
        })
    }
}

fn parse_number<T>(value: Option<&String>, flag: &str) -> Result<T, String>
where
    T: std::str::FromStr,
{
    value
        .ok_or_else(|| format!("{flag} expects a value\n{USAGE}"))?
        .parse()
        .map_err(|_| format!("{flag} expects a number\n{USAGE}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn the_handshake_host_is_kept_for_the_packet_logger() {
        let args = Args::parse(&words(&[
            "127.0.0.1",
            "25600",
            "--handshake-host",
            "play.example.net",
        ]))
        .expect("valid");
        assert_eq!(args.handshake_host.as_deref(), Some("play.example.net"));
        let plain = Args::parse(&words(&["127.0.0.1", "25600"])).expect("valid");
        assert_eq!(plain.handshake_host, None);
    }

    #[test]
    fn the_window_opens_on_the_title_screen_without_a_server() {
        let args = Args::parse(&words(&[])).expect("valid");
        assert_eq!(args.mode(), Mode::Windowed);
        assert_eq!(args.server(), None);
        let named = Args::parse(&words(&["--name", "Pixel"])).expect("valid");
        assert_eq!(named.server(), None);
        assert_eq!(named.name, "Pixel");
    }

    #[test]
    fn headless_and_screenshot_sessions_still_need_a_server() {
        assert!(Args::parse(&words(&["--headless"])).is_err());
        assert!(Args::parse(&words(&["--screenshot", "out.png"])).is_err());
        assert!(Args::parse(&words(&["--headless", "127.0.0.1", "25565"])).is_ok());
    }

    #[test]
    fn a_lone_host_is_rejected() {
        assert!(Args::parse(&words(&["localhost"])).is_err());
    }

    #[test]
    fn parses_windowed_defaults() {
        let args = Args::parse(&words(&["localhost", "25565"])).expect("valid args");
        assert_eq!(args.host.as_deref(), Some("localhost"));
        assert_eq!(args.port, Some(25565));
        assert_eq!(args.name, "umicraft");
        assert_eq!(args.view_distance, 8);
        assert!(args.screenshot.is_none());
        assert!(!args.headless);
        assert!(!args.ui_demo);
        assert!(!args.block_demo);
        assert_eq!(args.play, Duration::from_secs(60));
        assert_eq!(args.script, "default");
        assert_eq!(args.width, 1280);
        assert_eq!(args.height, 720);
        assert_eq!(args.mode(), Mode::Windowed);
        assert_eq!(args.server(), Some(("localhost", 25565)));
    }

    #[test]
    fn parses_screenshot_options() {
        let args = Args::parse(&words(&[
            "127.0.0.1",
            "25599",
            "--name",
            "Pixel",
            "--view-distance",
            "12",
            "--screenshot",
            "/tmp/umicraft.png",
            "--collect-secs",
            "3.5",
            "--width",
            "1920",
            "--height",
            "1080",
        ]))
        .expect("valid args");
        assert_eq!(args.name, "Pixel");
        assert_eq!(args.view_distance, 12);
        assert_eq!(
            args.screenshot.as_deref(),
            Some(std::path::Path::new("/tmp/umicraft.png"))
        );
        assert_eq!(args.collect, Duration::from_millis(3500));
        assert_eq!((args.width, args.height), (1920, 1080));
    }

    #[test]
    fn parses_the_headless_options() {
        let args = Args::parse(&words(&[
            "127.0.0.1",
            "25599",
            "--headless",
            "--play-secs",
            "90",
            "--script",
            "idle",
        ]))
        .expect("valid args");
        assert!(args.headless);
        assert_eq!(args.play, Duration::from_secs(90));
        assert_eq!(args.script, "idle");
        assert_eq!(args.mode(), Mode::Headless);
    }

    #[test]
    fn parses_ui_demo_without_a_server() {
        let args = Args::parse(&words(&["--ui-demo"])).expect("the ui demo needs no server");
        assert!(args.ui_demo);
        assert_eq!(args.host, None);
        assert_eq!(args.port, None);
        assert_eq!(args.server(), None);
        assert_eq!(args.mode(), Mode::UiDemo);
        assert_eq!((args.width, args.height), (1280, 720));
    }

    #[test]
    fn parses_the_hud_demo_without_a_server_and_with_a_view() {
        let args = Args::parse(&words(&["--hud-demo"])).expect("the hud demo needs no server");
        assert!(args.hud_demo);
        assert_eq!(args.hud_view, "overview");
        assert_eq!(args.server(), None);
        assert_eq!(args.mode(), Mode::HudDemo);

        let args = Args::parse(&words(&[
            "--hud-demo",
            "--hud-view",
            "controls",
            "--screenshot",
            "/tmp/m10-controls.png",
        ]))
        .expect("a hud demo with a view and a screenshot");
        assert_eq!(args.hud_view, "controls");
        assert_eq!(args.mode(), Mode::HudDemo);
        assert!(args.screenshot.is_some());
    }

    #[test]
    fn the_synthetic_panorama_flag_is_off_by_default() {
        let on = Args::parse(&words(&["--hud-demo", "--synthetic-panorama"])).expect("flag");
        assert!(on.synthetic_panorama);
        let off = Args::parse(&words(&["--hud-demo"])).expect("no flag");
        assert!(!off.synthetic_panorama);
    }

    #[test]
    fn the_hud_demo_rejects_an_unknown_view_and_every_listed_view_parses() {
        assert!(Args::parse(&words(&["--hud-demo", "--hud-view", "nope"])).is_err());
        assert!(Args::parse(&words(&["--hud-demo", "--hud-view"])).is_err());
        for view in HUD_VIEWS {
            let args = Args::parse(&words(&["--hud-demo", "--hud-view", view])).expect(view);
            assert_eq!(args.hud_view, view);
        }
    }

    #[test]
    fn the_ui_demo_wins_over_the_hud_demo_which_wins_over_the_block_demo() {
        let ui = Args::parse(&words(&["--hud-demo", "--ui-demo"])).expect("both");
        assert_eq!(ui.mode(), Mode::UiDemo);
        let hud = Args::parse(&words(&["--block-demo", "--hud-demo"])).expect("both");
        assert_eq!(hud.mode(), Mode::HudDemo);
    }

    #[test]
    fn parses_ui_demo_with_a_screenshot() {
        let args = Args::parse(&words(&[
            "--ui-demo",
            "--screenshot",
            "/tmp/m4-ui.png",
            "--width",
            "800",
            "--height",
            "600",
        ]))
        .expect("the ui demo screenshot needs no server");
        assert_eq!(args.mode(), Mode::UiDemo);
        assert_eq!(
            args.screenshot.as_deref(),
            Some(std::path::Path::new("/tmp/m4-ui.png"))
        );
        assert_eq!((args.width, args.height), (800, 600));
        assert_eq!(args.server(), None);
    }

    #[test]
    fn parses_the_serverless_block_demo() {
        let args = Args::parse(&words(&[
            "--block-demo",
            "--screenshot",
            "/tmp/m5-blocks.png",
        ]))
        .expect("the block demo needs no server");
        assert!(args.block_demo);
        assert!(!args.ui_demo);
        assert_eq!(args.host, None);
        assert_eq!(args.port, None);
        assert_eq!(args.server(), None);
        assert_eq!(args.mode(), Mode::BlockDemo);
        assert_eq!(
            args.screenshot.as_deref(),
            Some(std::path::Path::new("/tmp/m5-blocks.png"))
        );
    }

    #[test]
    fn the_demo_precedence_is_ui_then_blocks_then_headless() {
        let ui = Args::parse(&words(&["--ui-demo", "--block-demo", "--headless"]))
            .expect("both demos parse together");
        assert_eq!(ui.mode(), Mode::UiDemo);

        let blocks = Args::parse(&words(&["--block-demo", "--headless", "--screenshot", "x"]))
            .expect("the block demo accepts the other mode flags");
        assert_eq!(blocks.mode(), Mode::BlockDemo);
    }

    #[test]
    fn ui_demo_wins_over_the_other_serverless_modes() {
        let args = Args::parse(&words(&[
            "--ui-demo",
            "--headless",
            "--screenshot",
            "/tmp/out.png",
        ]))
        .expect("ui demo accepts the other mode flags");
        assert_eq!(args.mode(), Mode::UiDemo);

        let headless = Args::parse(&words(&[
            "host",
            "25565",
            "--headless",
            "--screenshot",
            "x",
        ]))
        .expect("headless still parses");
        assert_eq!(headless.mode(), Mode::Headless);
    }

    #[test]
    fn the_serverless_modes_still_require_a_server() {
        for case in [
            vec!["--headless"],
            vec!["--screenshot", "/tmp/out.png"],
            vec!["host"],
        ] {
            assert!(
                Args::parse(&words(&case)).is_err(),
                "the normal modes must reject {case:?}"
            );
        }
    }

    #[test]
    fn the_usage_names_the_range_of_the_render_distance_option() {
        let range = format!("{}-{}", RENDER_DISTANCE.start(), RENDER_DISTANCE.end());
        assert!(USAGE.contains(&format!("chunk view distance, {range}")));
        let top = RENDER_DISTANCE.end().to_string();
        assert!(Args::parse(&words(&["host", "25565", "--view-distance", &top])).is_ok());
    }

    #[test]
    fn rejects_bad_values() {
        assert!(Args::parse(&words(&["host", "0"])).is_err());
        assert!(Args::parse(&words(&["host", "70000"])).is_err());
        assert!(Args::parse(&words(&["host", "25565", "--view-distance", "1"])).is_err());
        let past_the_end = (RENDER_DISTANCE.end() + 1).to_string();
        assert!(Args::parse(&words(&["host", "25565", "--view-distance", &past_the_end])).is_err());
        assert!(Args::parse(&words(&["host", "25565", "--width", "0"])).is_err());
        assert!(Args::parse(&words(&["host", "25565", "--unknown"])).is_err());
        assert!(Args::parse(&words(&["host", "25565", "--name"])).is_err());
        assert!(Args::parse(&words(&["host", "25565", "--handshake-host"])).is_err());
        assert!(Args::parse(&words(&["host", "25565", "--play-secs", "0"])).is_err());
        assert!(Args::parse(&words(&["host", "25565", "--script", "dance"])).is_err());
        assert!(Args::parse(&words(&["--ui-demo", "--width", "0"])).is_err());
        assert!(Args::parse(&words(&["--block-demo", "--width", "0"])).is_err());
        // New M6 arguments
        assert!(Args::parse(&words(&["--block-demo", "--time", "not-a-number"])).is_err());
        assert!(Args::parse(&words(&["--block-demo", "--demo-view", "unknown"])).is_err());
    }

    #[test]
    fn parses_block_demo_with_time_and_view() {
        let args = Args::parse(&words(&[
            "--block-demo",
            "--time",
            "-6000",
            "--demo-view",
            "cave",
            "--screenshot",
            "/tmp/m6-cave.png",
        ]))
        .expect("block demo with time and view");
        assert!(args.block_demo);
        assert_eq!(args.time, -6000);
        assert_eq!(args.demo_view, DemoView::Cave);
        assert_eq!(args.mode(), Mode::BlockDemo);
    }

    #[test]
    fn demo_view_defaults_to_overview() {
        let args = Args::parse(&words(&["--block-demo"])).expect("block demo");
        assert_eq!(args.demo_view, DemoView::Overview);
        assert_eq!(args.time, 6000);
    }

    #[test]
    fn setup_assets_sets_expected_mode() {
        let args = Args::parse(&words(&["--setup-assets"])).expect("setup assets parses");
        assert!(args.setup_assets);
        assert_eq!(args.mode(), Mode::SetupAssets);
    }

    #[test]
    fn no_audio_is_a_flag_that_keeps_the_windowed_mode() {
        let args = Args::parse(&words(&["--no-audio"])).expect("title screen with no audio");
        assert!(args.no_audio);
        assert_eq!(args.mode(), Mode::Windowed);
        assert!(!Args::parse(&words(&[])).expect("defaults").no_audio);
    }

    #[test]
    fn safe_mode_is_a_flag_that_keeps_the_windowed_mode() {
        let args = Args::parse(&words(&["--safe-mode"])).expect("title screen in safe mode");
        assert!(args.safe_mode);
        assert_eq!(args.mode(), Mode::Windowed);
        assert!(!Args::parse(&words(&[])).expect("defaults").safe_mode);
    }

    #[test]
    fn audio_probe_needs_no_server_and_picks_its_mode() {
        let args = Args::parse(&words(&["--audio-probe"])).expect("audio probe parses");
        assert!(args.audio_probe);
        assert_eq!(args.mode(), Mode::AudioProbe);
    }

    #[test]
    fn resource_pack_accumulates_in_order() {
        let args = Args::parse(&words(&[
            "--block-demo",
            "--resource-pack",
            "pack_a.zip",
            "--resource-pack",
            "pack_b",
        ]))
        .expect("block demo with resource packs parses");
        assert_eq!(args.resource_packs.len(), 2);
        assert_eq!(
            args.resource_packs[0],
            std::path::PathBuf::from("pack_a.zip")
        );
        assert_eq!(args.resource_packs[1], std::path::PathBuf::from("pack_b"));
    }

    #[test]
    fn entity_demo_parses_without_server() {
        let args = Args::parse(&words(&["--entity-demo"])).expect("entity demo parses");
        assert!(args.entity_demo);
        assert_eq!(args.mode(), Mode::EntityDemo);
    }

    #[test]
    fn entity_demo_with_screenshot_sets_expected_mode() {
        let args = Args::parse(&words(&["--entity-demo", "--screenshot", "/tmp/m8.png"]))
            .expect("entity demo with screenshot");
        assert!(args.entity_demo);
        assert_eq!(
            args.screenshot,
            Some(std::path::PathBuf::from("/tmp/m8.png"))
        );
        assert_eq!(args.mode(), Mode::EntityDemo);
    }

    #[test]
    fn mob_flag_parses_without_server_and_activates_entity_demo() {
        let args = Args::parse(&words(&["--mob", "creeper", "--screenshot", "creeper.png"]))
            .expect("mob flag parses");
        assert_eq!(args.mob.as_deref(), Some("creeper"));
        assert_eq!(
            args.screenshot,
            Some(std::path::PathBuf::from("creeper.png"))
        );
        assert_eq!(args.mode(), Mode::EntityDemo);
    }

    #[test]
    fn dump_mobs_flag_parses_without_server() {
        let args = Args::parse(&words(&["--dump-mobs", "target/mobs"])).expect("dump-mobs parses");
        assert_eq!(
            args.dump_mobs,
            Some(std::path::PathBuf::from("target/mobs"))
        );
        assert_eq!(args.mode(), Mode::EntityDemo);
    }

    #[test]
    fn parses_the_bench_flight_and_its_ab_switch() {
        let args = Args::parse(&words(&["--bench-flight", "--view-distance", "16"]))
            .expect("the flight needs no server");
        assert!(args.bench_flight && args.bench_scene);
        assert_eq!((args.mode(), args.bench_ab), (Mode::BenchScene, None));

        let args = Args::parse(&words(&["--bench-ab", "cave-culling"])).expect("a known switch");
        assert!(args.bench_flight);
        assert_eq!(
            args.bench_ab,
            Some(crate::demos::bench_flight::BenchSwitch::CaveCulling)
        );
        let args = Args::parse(&words(&["--bench-ab", "face-culling"])).expect("a known switch");
        assert_eq!(
            args.bench_ab,
            Some(crate::demos::bench_flight::BenchSwitch::FaceCulling)
        );
        assert!(Args::parse(&words(&["--bench-ab", "warp-drive"])).is_err());
        let args = Args::parse(&words(&["--bench-pipelined"])).expect("pipelined flight");
        assert!(args.bench_pipelined && args.bench_flight);
        assert!(Args::parse(&words(&["--bench-ab"])).is_err());
    }

    #[test]
    fn parses_the_serverless_bench_scene() {
        let args = Args::parse(&words(&[
            "--bench-scene",
            "--bench-origin",
            "-1000000",
            "--bench-frames",
            "120",
        ]))
        .expect("the bench scene needs no server");
        assert_eq!(args.mode(), Mode::BenchScene);
        assert_eq!((args.bench_origin, args.bench_frames), (-1_000_000, 120));
        assert_eq!(
            Args::parse(&words(&["--bench-scene"]))
                .expect("defaults")
                .bench_frames,
            600
        );
        assert!(Args::parse(&words(&["--bench-scene", "--bench-frames", "0"])).is_err());
        assert!(Args::parse(&words(&["--bench-scene", "--bench-origin", "30000000"])).is_err());
    }

    #[test]
    fn profile_flag_parses_and_defaults_to_false() {
        let off = Args::parse(&words(&[])).expect("default");
        assert!(!off.profile);
        let on = Args::parse(&words(&["--profile"])).expect("profile");
        assert!(on.profile);
        assert_eq!(on.mode(), Mode::Windowed);
    }
}
