// SPDX-License-Identifier: MIT OR Apache-2.0

//! Downloading and extracting one release archive (ADR-0099).
//!
//! The installed tree only ever changes by renames, so a crash, a cut
//! connection or a bad archive leaves the previous install untouched:
//!
//! 1. the archive streams into `downloads/<file>.part`, hashed as it arrives and
//!    cut off as soon as it passes the announced size;
//! 2. a size or SHA-256 mismatch deletes the `.part` file;
//! 3. the archive is extracted into `versions/<version>.extracting`, refusing any
//!    entry that would land outside it (zip slip) and requiring the client
//!    executable;
//! 4. that directory is renamed to `versions/<version>`.
//!
//! The writes are plain blocking file I/O inside the body sink: the updater runs
//! on the launcher's own worker runtime, never on a UI thread.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use semver::Version;
use umicraft_assets::progress::Progress;

use crate::digest::ArchiveHasher;
use crate::dirs::LauncherDirs;
use crate::error::{LauncherError, LauncherResult};
use crate::manifest::{Platform, PlatformArchive};
use crate::transport::Transport;

/// Downloads `archive` to `part`, checking its size and SHA-256.
///
/// On any failure the `.part` file is removed, so a half download is never
/// mistaken for a complete one.
///
/// # Errors
///
/// The transport's errors, [`LauncherError::TooLarge`],
/// [`LauncherError::SizeMismatch`], [`LauncherError::HashMismatch`] and
/// [`LauncherError::Io`].
pub async fn download_archive<T: Transport>(
    transport: &T,
    archive: &PlatformArchive,
    part: &Path,
    progress: &Progress,
) -> LauncherResult<()> {
    let result = stream_to_file(transport, archive, part, progress).await;
    if result.is_err() {
        // Best effort: the error being reported matters more than a leftover
        // file, which the next run overwrites anyway.
        let _ = std::fs::remove_file(part);
    }
    result
}

async fn stream_to_file<T: Transport>(
    transport: &T,
    archive: &PlatformArchive,
    part: &Path,
    progress: &Progress,
) -> LauncherResult<()> {
    let io_error = |source| LauncherError::Io {
        path: part.to_owned(),
        source,
    };
    if let Some(parent) = part.parent() {
        std::fs::create_dir_all(parent).map_err(io_error)?;
    }
    let mut file = File::create(part).map_err(io_error)?;
    let mut hasher = ArchiveHasher::default();
    progress.set_bytes_total(archive.size);
    let mut sink = |chunk: &[u8]| {
        if hasher.size() + chunk.len() as u64 > archive.size {
            return Err(LauncherError::TooLarge {
                url: archive.url.clone(),
                limit: archive.size,
            });
        }
        file.write_all(chunk).map_err(io_error)?;
        hasher.update(chunk);
        progress.add_bytes(chunk.len() as u64);
        Ok(())
    };
    transport.get(&archive.url, &mut sink).await?;
    file.sync_all().map_err(io_error)?;

    let (sha256, size) = hasher.finish();
    if size != archive.size {
        return Err(LauncherError::SizeMismatch {
            url: archive.url.clone(),
            expected: archive.size,
            actual: size,
        });
    }
    if sha256 != archive.sha256 {
        return Err(LauncherError::HashMismatch {
            url: archive.url.clone(),
        });
    }
    Ok(())
}

/// Extracts the verified archive `zip_path` as version `version`.
///
/// # Errors
///
/// [`LauncherError::Archive`] for an unreadable zip,
/// [`LauncherError::UnsafeArchivePath`], [`LauncherError::MissingClientBinary`]
/// and [`LauncherError::Io`].
pub fn extract_archive(
    zip_path: &Path,
    dirs: &LauncherDirs,
    version: &Version,
    platform: Platform,
) -> LauncherResult<PathBuf> {
    let target = dirs.version_dir(version);
    // Not `with_extension`: it would replace the `.1` of `0.4.0-beta.1`.
    let staging = dirs.versions_dir().join(format!("{version}.extracting"));
    remove_dir_if_present(&staging)?;
    let result = extract_into(zip_path, &staging, platform).and_then(|()| {
        remove_dir_if_present(&target)?;
        std::fs::rename(&staging, &target).map_err(|source| LauncherError::Io {
            path: target.clone(),
            source,
        })
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    result.map(|()| target)
}

fn extract_into(zip_path: &Path, staging: &Path, platform: Platform) -> LauncherResult<()> {
    let file = File::open(zip_path).map_err(|source| LauncherError::Io {
        path: zip_path.to_owned(),
        source,
    })?;
    let mut archive = zip::ZipArchive::new(file)?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        let relative = entry.enclosed_name().ok_or_else(|| {
            LauncherError::UnsafeArchivePath(String::from_utf8_lossy(entry.name_raw()).into_owned())
        })?;
        let path = staging.join(relative);
        let io_error = |source| LauncherError::Io {
            path: path.clone(),
            source,
        };
        if entry.is_dir() {
            std::fs::create_dir_all(&path).map_err(io_error)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error)?;
        }
        let mut out = File::create(&path).map_err(io_error)?;
        std::io::copy(&mut entry, &mut out).map_err(io_error)?;
    }

    let binary = staging.join(platform.client_binary());
    if !binary.is_file() {
        return Err(LauncherError::MissingClientBinary(platform.client_binary()));
    }
    make_executable(&binary)
}

/// A zip made on Windows carries no Unix mode, so the client is marked
/// executable explicitly.
#[cfg(unix)]
fn make_executable(binary: &Path) -> LauncherResult<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(binary, std::fs::Permissions::from_mode(0o755)).map_err(|source| {
        LauncherError::Io {
            path: binary.to_owned(),
            source,
        }
    })
}

#[cfg(not(unix))]
fn make_executable(_binary: &Path) -> LauncherResult<()> {
    Ok(())
}

fn remove_dir_if_present(path: &Path) -> LauncherResult<()> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(LauncherError::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Deletes every version directory the state no longer keeps, and leftover
/// downloads. Failures are ignored: a stale directory only costs disk space and
/// is retried on the next install.
pub fn prune(dirs: &LauncherDirs, keeps: impl Fn(&str) -> bool) {
    if let Ok(entries) = std::fs::read_dir(dirs.versions_dir()) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_str().is_some_and(&keeps) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let _ = std::fs::remove_dir_all(dirs.downloads_dir());
}
