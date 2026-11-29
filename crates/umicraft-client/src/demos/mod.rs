// SPDX-License-Identifier: MIT OR Apache-2.0

//! The server-less runs of the client: the acceptance demos (`--block-demo`,
//! `--entity-demo`, `--hud-demo`, `--ui-demo`), the benchmark scene and the
//! parity scenario `e1`.

pub mod bench_flight;
pub mod bench_scene;
pub mod block_demo;
pub(crate) mod caption;
pub(crate) mod e1;
pub mod entity_demo;
pub mod hud_demo;
pub mod ui_demo;
