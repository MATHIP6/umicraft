// SPDX-License-Identifier: MIT OR Apache-2.0

//! Umicraft renderer: wgpu window/offscreen targets, terrain pipeline, a
//! block texture array, a free camera, a debug overlay, and the immediate-mode
//! UI pass.
//!
//! The renderer deliberately owns no Mojang assets: the block array starts as
//! procedurally generated textures and [`Renderer::set_block_atlas`] accepts
//! pixels decoded at runtime from the user's installation, which are never
//! bundled with this crate. The overlay font is built in. Meshes are produced
//! by `umicraft-mesh` and uploaded per chunk column. The UI layer lives in the
//! pure `umicraft-ui` crate; this crate only uploads its [`ui_pass::UiPass`]
//! vertices and font atlas.

mod adapter;
mod arena;
mod batch_buffer;
mod block_atlas;
mod border;
mod camera;
mod capture;
pub mod cave_graph;
mod chunk_pass;
mod clouds;
mod dynamic_blocks;
mod dynamic_lights;
mod entity_mask;
pub mod entity_pass;
mod environment;
mod error;
mod fog;
mod font;
pub mod frame_pacing;
mod gpu_timer;
mod hires_blocks;
pub mod hud;
pub mod hud_hearts;
mod items;
mod layer_set;
mod lightmap;
mod mipmap;
mod mod_world;
mod motion_blur;
mod nametag;
mod outline;
mod overlay;
mod overlays;
mod panorama;
mod particles;
mod post_chain;
mod renderer;
mod scene_blur;
mod sky;
mod texture;
mod ui_pass;
mod weather;

pub use adapter::AdapterSummary;
pub use block_atlas::BlockAtlasError;
pub use border::{BorderStatus, BorderView};
pub use camera::{Camera, Frustum};
pub use clouds::CloudMode;
pub use dynamic_lights::{DynamicLight, DynamicLightSet, LIGHT_RADIUS, MAX_DYNAMIC_LIGHTS};
pub use entity_mask::mask_vertex;
pub use entity_pass::{EntityBatch, EntityRenderer, EntityTexture, EntityVertex};
pub use environment::{ColorOverrides, RenderEnvironment, SkyDetails};
pub use error::RenderError;
pub use fog::{
    light_brightness, FogContext, FogKind, FogMedium, FogMode, FogParams, FogSettings,
    VANILLA_FOG_START,
};
pub use frame_pacing::{FramePacingStats, FramePacingTracker, SurfaceInfo};
pub use gpu_timer::{DrawCallStats, GpuTimings, VramStats, GROUP_NAMES};
pub use hud::{
    chat_input_hit, chat_run_at, chat_scroll_after, draw_hud_gui, measure_mod_widget,
    measure_mod_widget_view, HudSheets, InputHit, ModCell, ModCircle, ModIcon, ModLabel, ModLine,
    ModPolygon, ModSegment, ModTick, ModWidgetView, ShadowStyle, WidgetStyle,
};
pub use hud::{
    plain_text, ActionBarView, BossView, ChatInputView, ChatLineView, ChatRunView, ChatStyle,
    DebugF3Style, DebugF3View, HeartsFlashView, HudState, LagometerView, SidebarLineView,
    SidebarView, TabEntryView, TabListView, TabValueStyle, TitleView,
};
pub use hud_hearts::{HeartsTint, HeartsView};
pub use items::{
    IconProvider, NoIcons, ICON_ATLAS_SIZE, ICON_CELL_SIZE, PORTRAIT_KEY, PORTRAIT_SIZE,
};
pub use layer_set::LayerSet;
pub use mod_world::{ModWorldLine, ModWorldTriangle, MAX_MOD_LINES, MAX_MOD_TRIANGLES};
pub use motion_blur::{MotionBlurSettings, MotionBlurVersion};
pub use nametag::Nametag;
pub use outline::{edge_vertices, DebugLine, OutlineBox, MAX_DEBUG_LINES, OUTLINE_GROWTH};
pub use overlay::{Overlay, OverlayVertex};
pub use overlays::{Portal, ScreenOverlays, Underwater};
pub use particles::{ParticleSheet, ParticleSprite, MAX_SPRITES};
pub use post_chain::{PostPassFrame, PostPassSource, POST_PRELUDE};
pub use renderer::{Image, Renderer};
pub use sky::{SkyImage, SkyState, SkyTextures};
pub use texture::{fallback_texture_data, LAYER_BYTES, TEXTURE_SIZE};
pub use ui_pass::{fallback_atlas, FontAtlasError, UiBatch, UiBatchKind, UiPass};
pub use umicraft_ui::screens::gui_scale;
pub use umicraft_ui::SpriteSheet;
pub use weather::{PrecipitationCell, PrecipitationField, FIELD_RADIUS};
