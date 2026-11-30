// SPDX-License-Identifier: MIT OR Apache-2.0

//! Texture writes made between frames, staged in one reused belt and recorded
//! at the start of the next frame's encoder (perf 3, step P3-1c).
//!
//! `Queue::write_texture` allocates a staging buffer per call: an animation
//! tick (nine 16x16 block layers, five mip levels each) cost about 0.3 ms of
//! the render thread, some 6 to 8 µs per call (`tests/frame_cpu_costs.rs`,
//! `docs/perf-log.md`). Here the bytes are copied into a mapped
//! [`wgpu::util::StagingBelt`] chunk that is reused from frame to frame, and
//! the copy to the texture is a command of the frame encoder, before its
//! passes, so the frame samples the new texels.
//!
//! The design follows Horizon's `gfx/upload.rs` documentation
//! (`docs/sources.md`); the code is our own.

use std::num::NonZeroU64;

use std::sync::{MutexGuard, PoisonError};

use wgpu::util::StagingBelt;

use super::Renderer;

/// Size of one belt chunk: an animation tick of 64x64 layers with their mips
/// fits in one.
const CHUNK_BYTES: u64 = 256 * 1024;
/// Alignment of a copy's start in the belt: a texel of the 4-byte formats.
const COPY_ALIGNMENT: NonZeroU64 = NonZeroU64::new(4).expect("non-zero");

/// Staged writes waiting for the next frame encoder.
pub(crate) struct Uploads {
    device: wgpu::Device,
    belt: StagingBelt,
    /// The next frame's encoder, opened by the first write since the last
    /// frame; it holds the copies.
    encoder: Option<wgpu::CommandEncoder>,
}

impl Uploads {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            device: device.clone(),
            belt: StagingBelt::new(device.clone(), CHUNK_BYTES),
            encoder: None,
        }
    }

    /// Stages `data`, `rows` rows of `row_bytes` bytes, and records its copy
    /// into `target` over `extent` at the start of the next frame.
    pub(crate) fn write_texture(
        &mut self,
        target: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        row_bytes: u32,
        rows: u32,
        extent: wgpu::Extent3d,
    ) {
        let padded = padded_row(row_bytes);
        let size = u64::from(padded) * u64::from(rows);
        let Some(size) = NonZeroU64::new(size) else {
            return;
        };
        let slice = self.belt.allocate(size, COPY_ALIGNMENT);
        match slice.get_mapped_range_mut() {
            Ok(mut view) => {
                let (row_bytes, padded) = (row_bytes as usize, padded as usize);
                for (row, source) in data.chunks_exact(row_bytes).take(rows as usize).enumerate() {
                    view.slice(row * padded..row * padded + row_bytes)
                        .copy_from_slice(source);
                }
            }
            Err(error) => {
                // The belt only hands out mapped chunks; skip rather than copy garbage.
                tracing::warn!(%error, "staging belt chunk not mapped: texture write skipped");
                return;
            }
        }
        let source = wgpu::TexelCopyBufferInfo {
            buffer: slice.buffer(),
            layout: wgpu::TexelCopyBufferLayout {
                offset: slice.offset(),
                bytes_per_row: Some(padded),
                rows_per_image: Some(rows),
            },
        };
        let device = &self.device;
        self.encoder
            .get_or_insert_with(|| {
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("frame encoder"),
                })
            })
            .copy_buffer_to_texture(source, target, extent);
    }

    /// The encoder for the next frame: the one holding the staged copies, or
    /// a new one. The belt's chunks come back once it is submitted.
    pub(crate) fn frame_encoder(&mut self) -> wgpu::CommandEncoder {
        match self.encoder.take() {
            Some(encoder) => {
                self.belt.finish_and_recall_on_submit(&encoder);
                encoder
            }
            None => self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("frame encoder"),
                }),
        }
    }
}

impl Renderer {
    /// The staged writes. A panic while staging leaves at worst a copy
    /// missing, so a poisoned lock is used as is.
    pub(super) fn uploads(&self) -> MutexGuard<'_, Uploads> {
        self.uploads.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `row_bytes` rounded up to the row alignment of buffer-to-texture copies.
fn padded_row(row_bytes: u32) -> u32 {
    row_bytes.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_padded_to_the_copy_alignment() {
        assert_eq!(padded_row(64), 256);
        assert_eq!(padded_row(256), 256);
        assert_eq!(padded_row(260), 512);
        assert_eq!(padded_row(4), 256);
    }
}
