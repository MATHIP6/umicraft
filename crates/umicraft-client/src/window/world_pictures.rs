// SPDX-License-Identifier: MIT OR Apache-2.0

//! The sky, colour and title panorama pictures: read and decoded on the asset
//! thread ([`WorldPictures::decode`]), uploaded by the window
//! ([`WorldPictures::install`]).
//!
//! They cost about 175 ms of PNG decoding that needs no renderer; done on the
//! main thread it held the loading screen up (docs/perf-log.md, 2026-11-28).

use std::thread::{Result as ThreadResult, ScopedJoinHandle};

use umicraft_render::{Renderer, SkyImage, SkyTextures};
use umicraft_ui::menus::PanoramaTextures;

use crate::resources::custom_colors::WorldColors;
use crate::resources::game_files::GameFiles;
use crate::resources::panorama::load_panorama_faces;
use crate::resources::sky::{load_border_texture, load_sky_textures, CustomSky};

/// The decoded pictures, waiting for the renderer.
pub(super) struct WorldPictures {
    sky: SkyTextures,
    border: Option<SkyImage>,
    custom_sky: CustomSky,
    custom_sky_images: Vec<SkyImage>,
    colors: WorldColors,
    panorama: Option<[SkyImage; 6]>,
}

/// What the window keeps once the pictures are uploaded.
pub(super) struct InstalledPictures {
    pub(super) custom_sky: CustomSky,
    pub(super) colors: WorldColors,
    /// `None` keeps the dirt background (no jar, or a face that does not
    /// decode).
    pub(super) panorama: Option<PanoramaTextures>,
}

impl WorldPictures {
    /// Reads and decodes every picture of `files` and of the verified jar,
    /// the independent groups side by side.
    pub(super) fn decode(files: &GameFiles) -> Self {
        std::thread::scope(|scope| {
            let panorama = scope.spawn(|| {
                let jar = crate::resources::official::find_verified_jar().ok();
                load_panorama_faces(jar.as_ref())
            });
            let colors = scope.spawn(|| WorldColors::read(files));
            let custom_sky = scope.spawn(|| CustomSky::load(files));
            let sky = load_sky_textures(files);
            let border = load_border_texture(files);
            let (custom_sky, custom_sky_images) = finish(custom_sky);
            Self {
                sky,
                border,
                custom_sky,
                custom_sky_images,
                colors: finish(colors),
                panorama: finish(panorama),
            }
        })
    }

    /// Uploads the pictures to `renderer`.
    pub(super) fn install(self, renderer: &mut Renderer) -> InstalledPictures {
        super::startup::install_sky_textures(renderer, &self.sky, self.border.as_ref());
        renderer.set_custom_sky_textures(&self.custom_sky_images);
        InstalledPictures {
            custom_sky: self.custom_sky,
            colors: self.colors.install(renderer),
            panorama: self
                .panorama
                .and_then(|faces| renderer.upload_panorama(&faces)),
        }
    }
}

/// The result of a decoding thread; a panic in it goes on in this one.
fn finish<T>(worker: ScopedJoinHandle<'_, T>) -> T {
    let joined: ThreadResult<T> = worker.join();
    joined.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}
