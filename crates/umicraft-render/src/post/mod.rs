// SPDX-License-Identifier: MIT OR Apache-2.0

//! The post effects of the game: chains of full-screen programs read from the
//! user's own files (MCP `ShaderGroup`), used by "Super Secret Settings"
//! and the outlines a spectator sees.
//!
//! | Module | Owns |
//! |---|---|
//! | `chain` | the programs and targets on the device, and the passes |
//! | `effect` | [`PostEffect`], the files of an effect |
//! | `glsl` | the translation of their GLSL 1.20 |
//! | `uniforms` | the uniform block of a program |

mod chain;
mod effect;
mod glsl;
mod uniforms;

use thiserror::Error;

pub(crate) use chain::{Gpu, PostChain, PostInput};
pub use effect::{PostEffect, PostFiles};
pub use glsl::GlslError;

/// Why a post effect cannot be used.
#[derive(Debug, Error)]
pub enum PostError {
    /// A file of the effect is in no pack and not in the jar.
    #[error("missing file {0}")]
    Missing(String),
    /// A JSON file does not have the expected form.
    #[error("{file}: {source}")]
    Json {
        /// The file, relative to `assets/minecraft/shaders/`.
        file: String,
        /// What is wrong with it.
        source: serde_json::Error,
    },
    /// A pass names a target or a picture that does not exist.
    #[error("unknown target {0:?}")]
    UnknownTarget(String),
    /// A pass sets a uniform its program does not have.
    #[error("unknown uniform {0:?}")]
    UnknownUniform(String),
    /// A pass reads the target it writes.
    #[error("a pass reads and writes {0:?}")]
    Feedback(String),
    /// A target is empty or larger than the device allows.
    #[error("target {0:?} has an impossible size")]
    TargetSize(String),
    /// The graphics device refused a program.
    #[error("refused by the graphics device: {0}")]
    Device(String),
    /// A program does not translate.
    #[error("program {program}: {source}")]
    Program {
        /// The name of the program.
        program: String,
        /// What is wrong with it.
        source: GlslError,
    },
}

#[cfg(test)]
mod testing {
    use std::collections::HashMap;

    use super::PostFiles;

    /// The files of an original effect, relative to `shaders/`.
    pub(super) struct Files(HashMap<String, String>);

    impl Files {
        /// An effect that scales the colours by `Amount`.
        pub(super) fn tint() -> Self {
            Self(HashMap::new())
                .with(
                    "post/tint.json",
                    r#"{"targets":["swap"],"passes":[
                    {"name":"tint","intarget":"minecraft:main","outtarget":"swap",
                     "uniforms":[{"name":"Amount","values":[0.5]}]},
                    {"name":"copy","intarget":"swap","outtarget":"minecraft:main"}]}"#,
                )
                .with(
                    "program/tint.json",
                    r#"{"vertex":"full","fragment":"tint",
                    "uniforms":[{"name":"Amount","values":[1.0]}]}"#,
                )
                .with(
                    "program/copy.json",
                    r#"{"vertex":"full","fragment":"tint"}"#,
                )
                .with("program/full.vsh", "void main() {}")
                .with("program/tint.fsh", "void main() {}")
        }

        pub(super) fn with(mut self, name: &str, text: &str) -> Self {
            self.0.insert(name.to_owned(), text.to_owned());
            self
        }
    }

    impl PostFiles for Files {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            let name = path.strip_prefix("assets/minecraft/shaders/")?;
            self.0.get(name).map(|text| text.clone().into_bytes())
        }

        fn image(&self, _path: &str) -> Option<(Vec<u8>, u32, u32)> {
            None
        }
    }
}
