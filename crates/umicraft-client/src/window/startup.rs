// SPDX-License-Identifier: MIT OR Apache-2.0

//! Starting the window: the state of the app, the assets loaded in the
//! background and the textures uploaded once they arrive.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use umicraft_assets::PackFiles;
use umicraft_core::lang::Lang;
use umicraft_game::chat::{ChatInput, SentHistory};
use umicraft_render::{Camera, HudState, Overlay, Renderer, SkyImage, SkyTextures};
use umicraft_ui::game_menu::GameMenu;
use umicraft_ui::{FontAtlas, Rect, Ui};

use super::server_pack_control;
use super::world_pictures::WorldPictures;
use super::{
    App, Assets, ChatUi, FrameClock, FrameScratch, InputTracking, OptionsMenu, PendingPresses,
};
use crate::accounts::AccountsFlow;
use crate::args::Args;
use crate::audio_bridge::AudioBridge;
use crate::debug::cpu_split::CpuSplit;
use crate::debug::mod_profile::ModProfiler;
use crate::debug::spike_ring::SpikeRing;
use crate::error::ClientError;
use crate::hud::cache::HudCache;
use crate::hud::dials::DialAnimator;
use crate::input::ui::UiInputTranslator;
use crate::input::InputState;
use crate::meshing::pool::worker_count;
use crate::mods::entity_facts::SnapshotBuilder;
use crate::mods::external::ExternalMods;
use crate::mods::runtime::ModsRuntime;
use crate::mods::zoom::Zoom;
use crate::options::effects::{pack_paths, packs_folder, VideoApplier};
use crate::options::Options;
use crate::resources::custom_animations::{self, CustomAnimation};
use crate::resources::custom_guis::CustomGuis;
use crate::resources::custom_items::CustomItems;
use crate::resources::entity_icons::EntityIcons;
use crate::resources::game_files::{load_packs, GameFiles, PackFeatures};
use crate::resources::sky::{load_border_texture, load_sky_textures, CustomSky};
use crate::resources::terrain::TerrainTextures;
use crate::resources::texture_animator::TextureAnimator;
use crate::resources::theme_font::FontChoice;
use crate::resources::ui_font::{self, LoadedFont};
use crate::scene::entity::EntityImages;
use crate::scene::item_world::{ItemLayers, WorldItems};
use crate::screens::anvil_field::AnvilField;
use crate::screens::creative::input::CreativeInput;
use crate::screens::inventory::input::InventoryInput;
use crate::screens::menu_flow::MenuFlow;
use crate::screens::options::{OptionsScreen, Outcome as OptionsOutcome};
use crate::screens::text::TextScreens;
use crate::screens::Screen;
use crate::servers::{Pinger, ServerBook};
use crate::world_view::WorldView;
use umicraft_modhost::EventThread;

/// Decoded asset data delivered asynchronously by the background asset loader.
pub(super) struct AsyncLoadedAssets {
    pub(super) font: LoadedFont,
    pub(super) terrain: TerrainTextures,
    pub(super) files: GameFiles,
    pub(super) custom_animations: Vec<CustomAnimation>,
    pub(super) pictures: WorldPictures,
    /// The title splash of this start, `None` keeps the title's own list.
    pub(super) splash: Option<String>,
}

/// Reads the packs at `paths` once and builds from them both the terrain
/// (atlases and models) and the [`GameFiles`] the other textures are read
/// from, over the verified jar.
pub(super) fn load_packs_and_terrain(
    paths: &[PathBuf],
    features: PackFeatures,
) -> (TerrainTextures, GameFiles, Vec<CustomAnimation>) {
    let mut packs = load_packs(paths);
    let pack_files = PackFiles::from_pack_refs(&packs);
    // The pictures of the custom container screens ride in a synthetic pack on
    // top, so the GUI atlas holds them as regions.
    let (guis, guis_pack) = CustomGuis::scan(&pack_files, features);
    packs.extend(guis_pack);
    // The same for the pictures and generated models of the custom items.
    let (items, items_pack) = CustomItems::scan(&pack_files, features);
    packs.extend(items_pack);
    let terrain = TerrainTextures::from_packs(&packs);
    if let Some(resources) = terrain.items() {
        resources.set_custom_items(Arc::new(items));
    }
    let jar = crate::resources::official::find_verified_jar().ok();
    let files = GameFiles::new(pack_files, jar)
        .with_features(features)
        .with_custom_guis(guis);
    let custom = terrain
        .animation_layout()
        .map(|(context, layer_size)| {
            let layer_of = |key: &str| context.atlas.layer(key);
            custom_animations::load(&files, &packs, &layer_of, layer_size)
        })
        .unwrap_or_default();
    (terrain, files, custom)
}

/// Starts the thread that pings the saved servers. Without it the list still
/// works and every row stays "pinging".
fn start_pinger() -> Option<Pinger> {
    match Pinger::new() {
        Ok(pinger) => Some(pinger),
        Err(error) => {
            tracing::warn!(%error, "server pings are off");
            None
        }
    }
}

/// A number that differs from start to start, for the title splash.
fn menu_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Uploads the GUI atlas to the renderer, if available.
pub(super) fn upload_gui_atlas(
    renderer: &mut Renderer,
    gui_atlas: Option<&umicraft_assets::GuiAtlas>,
) {
    if let Some(atlas) = gui_atlas {
        if !atlas.is_empty() {
            match renderer.set_gui_atlas(atlas.width(), atlas.height(), atlas.pixels()) {
                Ok(()) => tracing::info!(
                    regions = atlas.regions().len(),
                    "{}x{} GUI texture atlas uploaded",
                    atlas.width(),
                    atlas.height()
                ),
                Err(error) => tracing::error!(
                    %error,
                    "GUI texture atlas rejected; the previous GUI textures stay"
                ),
            }
        }
    }
}

/// Uploads the sun, moon and End sky pictures of the verified jar.
pub(super) fn upload_sky_textures(renderer: &mut Renderer, files: &GameFiles) {
    install_sky_textures(
        renderer,
        &load_sky_textures(files),
        load_border_texture(files).as_ref(),
    );
}

/// Hands already decoded sky pictures and the world border picture to the
/// renderer.
pub(super) fn install_sky_textures(
    renderer: &mut Renderer,
    textures: &SkyTextures,
    border: Option<&SkyImage>,
) {
    renderer.set_sky_textures(textures);
    if let Some(forcefield) = border {
        renderer.set_border_texture(forcefield);
    }
}

/// Loads the pack-defined sky layers and uploads their pictures. Called with
/// the sky pictures, at startup and on every resource reload.
pub(super) fn upload_custom_sky(renderer: &mut Renderer, files: &GameFiles) -> CustomSky {
    let (sky, images) = CustomSky::load(files);
    renderer.set_custom_sky_textures(&images);
    sky
}

/// Uploads the enchantment glint texture to the renderer, if available.
pub(super) fn upload_glint_texture(
    renderer: &mut Renderer,
    glint: Option<&umicraft_assets::GlintTexture>,
) {
    if let Some(glint) = glint {
        renderer.set_glint_texture(glint.width, glint.height, &glint.pixels);
    }
}

/// The menu flow. Its splash comes later with the assets (see
/// [`splash_of_the_day`]); until then the title keeps its own list.
fn new_menu(last_server: String, seed: u64) -> MenuFlow {
    let mut menu = MenuFlow::new(
        ServerBook::open_default(),
        start_pinger(),
        last_server,
        seed,
    );
    menu.set_accounts(AccountsFlow::open_default());
    menu
}

/// The splash line of the user's `splashes.txt` for this start: reads the jar,
/// so it runs on the asset thread and not before the window opens.
fn splash_of_the_day(seed: u64) -> Option<String> {
    let lines = crate::screens::splash::load_lines();
    crate::screens::splash::choose(&lines, crate::screens::splash::today(), seed)
}

/// The receivers and the signal of the asset thread, started before the
/// window (see [`AssetLoader::spawn`]).
pub(super) struct AssetLoader {
    assets: Receiver<AsyncLoadedAssets>,
    entities: Receiver<EntityImages>,
    applied: Sender<()>,
    seed: u64,
}

impl AssetLoader {
    /// Starts the thread that decodes the packs and every picture without
    /// blocking the event loop.
    ///
    /// Called first thing in `run`, ahead of the language, the event loop and
    /// the app state (about 70 ms of main-thread work), because this thread is
    /// the longest chain of the start-up: starting it earlier moves the title
    /// screen earlier by as much (docs/perf-log.md, 2026-11-28).
    pub(super) fn spawn(args: &Args, options: &Options) -> Self {
        let packs = pack_paths(
            &args.resource_packs,
            options,
            packs_folder().as_deref(),
            None,
        );
        let features = PackFeatures::from_quality(&options.video.quality);
        let seed = menu_seed();
        // The pack loader reads options that shape the loaded resources.
        crate::meshing::settings::store(&options.video);
        let (asset_tx, assets) = std::sync::mpsc::channel();
        let (entity_tx, entities) = std::sync::mpsc::channel();
        let (applied, applied_rx) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("AssetLoader".to_string())
            .spawn(move || {
                let (terrain, files, custom_animations) = load_packs_and_terrain(&packs, features);
                let font = ui_font::load_with(&files);
                let pictures = WorldPictures::decode(&files);
                let splash = splash_of_the_day(seed);
                let entity_files = files.clone();
                let _ = asset_tx.send(AsyncLoadedAssets {
                    font,
                    terrain,
                    files,
                    custom_animations,
                    pictures,
                    splash,
                });
                // The title screen draws no entity: they are decoded once the
                // window has applied its assets, so the two do not compete
                // for the cores. A closed signal means the window is gone.
                if applied_rx.recv().is_ok() {
                    let _ = entity_tx.send(EntityImages::decode(entity_files));
                }
            });
        if let Err(error) = thread {
            tracing::error!(%error, "Failed to spawn background asset loader thread");
        }
        Self {
            assets,
            entities,
            applied,
            seed,
        }
    }
}

impl App {
    pub(super) fn new(
        args: Args,
        options: Options,
        options_path: Option<std::path::PathBuf>,
        lang: Arc<Lang>,
        loader: AssetLoader,
    ) -> Result<Self, ClientError> {
        let font = LoadedFont {
            atlas: FontAtlas::fallback(),
            unicode: None,
            source: crate::resources::ui_font::FontSource::Fallback,
        };
        let audio = if args.no_audio {
            AudioBridge::disabled()
        } else {
            AudioBridge::start(&options.sound)
        };
        crate::screens::tooltip::set_advanced(options.controls.advanced_tooltips);
        let last_server = options.multiplayer.last_server.clone();
        let ui_viewport = Rect::new(0.0, 0.0, args.width as f32, args.height as f32);
        // The mods' choices live next to `options.toml`, not in it, so a mod can be
        // removed without leaving anything in the options.
        let config_dir = options_path
            .as_deref()
            .and_then(crate::mods::external_config::config_dir);
        let external_mods = umicraft_assets::cache::data_dir()
            .map(|dir| ExternalMods::start(&dir, config_dir, args.safe_mode));
        if let Some(mods) = &external_mods {
            mods.set_server_compat(options.multiplayer.mod_server_compat);
        }
        let render_bus = external_mods
            .as_ref()
            .map(|mods| mods.bus(EventThread::Render))
            .unwrap_or_default();
        let camera_layers = external_mods.as_ref().and_then(ExternalMods::camera);
        Ok(Self {
            args,
            options_menu: OptionsMenu {
                path: options_path,
                saved: options.clone(),
                screen: OptionsScreen::new(),
                outcome: OptionsOutcome::default(),
                video_applier: VideoApplier::new(options.video.fullscreen),
                origin: Screen::GameMenu,
            },
            discord: crate::discord::Presence::spawn(),
            lang,
            mods: ModsRuntime::new(&options.mods),
            external_mods,
            entity_snapshot: SnapshotBuilder::default(),
            mod_profiler: ModProfiler::default(),
            render_bus,
            camera_layers,
            frame_look: (0.0, 0.0),
            camera_capture: false,
            camera_detached: false,
            mod_world: Default::default(),
            releasing: Vec::new(),
            post_frames: Vec::new(),
            options,
            audio,
            window: None,
            renderer: None,
            panorama: None,
            camera: Camera::default(),
            overlay: Overlay::new(1280, 720),
            show_overlay: true,
            input: InputTracking {
                keys: HashSet::new(),
                buttons: HashSet::new(),
                mouse_captured: false,
                ctrl_held: false,
                shift_held: false,
                pointer: (0.0, 0.0),
                mouse: crate::input::mouse_look::MouseSteps::default(),
                last: InputState::default(),
                last_time: Instant::now(),
            },
            world: None,
            session: None,
            menu: new_menu(last_server, loader.seed),
            presses: PendingPresses {
                select_slot: None,
                hotbar_keys: [0; 9],
                attack_presses: 0,
                use_presses: 0,
                pick_block: false,
                drop_item: None,
                toggle_perspective: false,
                screenshot: false,
                respawn: false,
                mod_look: (0.0, 0.0),
            },
            death_started: None,
            screen: Screen::Loading,
            assets: Assets {
                font,
                receiver: Some(loader.assets),
                entity_receiver: Some(loader.entities),
                assets_applied: Some(loader.applied),
                files: GameFiles::default(),
                leaf_layers: Vec::new(),
                ui_atlas: None,
                font_choice: FontChoice::Game,
                glyph_sync: Default::default(),
                brand_atlas: None,
                gui_atlas: None,
                items: None,
                hand_layers: ItemLayers::default(),
                texture_animator: TextureAnimator::default(),
                entity_textures: None,
                map_textures: None,
                custom_sky: CustomSky::default(),
                world_colors: Default::default(),
            },
            chat: ChatUi {
                input: ChatInput::new(""),
                sent: SentHistory::new(),
                scroll: 0,
                newest_seen: None,
                opened: Instant::now(),
                seen_completions: 0,
                hover: None,
                line: None,
            },
            frame: FrameScratch {
                hud: HudState::default(),
                hud_revision: 0,
                hud_chat: None,
                entities: Vec::new(),
                dynamic_lights: Default::default(),
                particle_sprites: Vec::new(),
                nametags: Vec::new(),
                placed_tags: Vec::new(),
                tag_teams: std::collections::HashMap::new(),
                moving_blocks_mesh: umicraft_mesh::Mesh::default(),
                last_hand: None,
                tab_hearts: (Default::default(), Instant::now()),
            },
            cpu: CpuSplit::default(),
            spikes: SpikeRing::from_env(),
            zoom: Zoom::default(),
            focused: true,
            hud_cache: HudCache::default(),
            creative_input: CreativeInput::new(),
            container_was_open: false,
            ui: Ui::new(ui_viewport),
            show_f3: false,
            f3_slide: Default::default(),
            f3_chord_used: false,
            show_hitboxes: false,
            show_chunk_borders: false,
            hide_selection: false,
            game_menu: GameMenu::new(),
            menu_action: None,
            menu_command: None,
            ui_input: UiInputTranslator::new(),
            inventory_input: InventoryInput::new(),
            server_icons_revision: u64::MAX,
            dials: DialAnimator::default(),
            world_items: WorldItems::default(),
            entity_icons: EntityIcons::default(),
            portrait: None,
            screen_book: None,
            anvil_field: AnvilField::default(),
            text_screens: TextScreens::default(),
            server_pack: server_pack_control::ServerPackRuntime::default(),
            clock: FrameClock::new(Instant::now()),
            exit_error: None,
        })
    }

    /// Checks if the background worker has finished decoding assets.
    pub(super) fn poll_asset_loading(&mut self) {
        if self.renderer.is_none() {
            return;
        }
        self.poll_entity_images();
        let Some(rx) = self.assets.receiver.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(assets) => {
                self.assets.receiver = None;
                self.apply_loaded_assets(assets);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                tracing::warn!("Asset loader thread disconnected unexpectedly");
                self.assets.receiver = None;
                if self.screen == Screen::Loading {
                    self.screen = Screen::Title;
                }
            }
        }
    }

    /// Uploads the entity pictures once the asset thread has decoded them,
    /// which is after the assets of the title screen were applied.
    fn poll_entity_images(&mut self) {
        if self.assets.receiver.is_some() {
            return;
        }
        let Some(rx) = self.assets.entity_receiver.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(images) => {
                self.assets.entity_receiver = None;
                if let Some(renderer) = self.renderer.as_ref() {
                    self.assets.install_entity_images(renderer, images);
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                tracing::warn!("Entity texture decoding stopped; entities will not be drawn");
                self.assets.entity_receiver = None;
            }
        }
    }

    /// Finalizes asset loading on the GPU and transitions from the loading screen.
    fn apply_loaded_assets(&mut self, assets: AsyncLoadedAssets) {
        let Some(renderer) = self.renderer.as_mut() else {
            return;
        };

        self.assets.font = assets.font;
        match ui_font::install(renderer, &self.assets.font.atlas) {
            Ok(installed) => {
                // The game font is bound now: the theme font is swapped in
                // again by the next frame if the theme wants it.
                self.assets.font_choice = FontChoice::Game;
                self.assets.ui_atlas = Some(Arc::new(installed.atlas));
                self.hud_cache.invalidate();
            }
            Err(error) => {
                tracing::warn!(%error, "failed to install official font atlas; keeping fallback");
            }
        }
        self.assets.brand_atlas = ui_font::install_brand(renderer);

        renderer.set_mipmap_levels(u32::from(self.options.video.mipmap_levels));
        let terrain = assets.terrain.install(renderer);

        let gui_atlas = crate::resources::official::grow_atlas(terrain.gui_atlas(), &[]);
        upload_gui_atlas(renderer, Some(&gui_atlas));
        upload_glint_texture(renderer, terrain.glint_texture());
        self.assets.files = assets.files;
        if let Some(splash) = assets.splash {
            self.menu.set_splash(splash);
        }
        let pictures = assets.pictures.install(renderer);
        self.assets.custom_sky = pictures.custom_sky;
        self.assets.world_colors = pictures.colors;
        self.panorama = pictures.panorama;
        self.assets.gui_atlas = Some(gui_atlas);
        self.server_icons_revision = u64::MAX;
        self.assets.items = terrain.items();
        self.dials = DialAnimator::new(terrain.dials());
        self.assets.leaf_layers = terrain.leaf_layers();
        self.assets.texture_animator = TextureAnimator::for_terrain(
            &terrain,
            super::options_control::animation_filter(&self.options.video.animations),
        )
        .with_custom(assets.custom_animations);

        match WorldView::new(&terrain, worker_count(self.options.video.mesh_threads)) {
            Ok(world) => self.world = Some(world),
            Err(error) => {
                tracing::error!(%error, "WorldView::new failed");
            }
        }

        if let Some(applied) = self.assets.assets_applied.take() {
            let _ = applied.send(());
        }

        if self.screen == Screen::Loading {
            if self.args.server().is_some() {
                self.connect_from_arguments();
            } else {
                self.screen = Screen::Title;
            }
        }
    }
}
