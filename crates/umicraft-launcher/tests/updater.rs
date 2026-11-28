// SPDX-License-Identifier: MIT OR Apache-2.0

//! The automatic update end to end (ADR-0099, L1 phase 4), over an in-memory
//! transport: real signed manifests, real zip archives, a real directory tree in
//! a temporary folder. The suite never touches the network.

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use semver::Version;
use sha2::{Digest, Sha256};
use umicraft_assets::progress::Progress;
use umicraft_launcher::channel::Channel;
use umicraft_launcher::decision::Installed;
use umicraft_launcher::dirs::LauncherDirs;
use umicraft_launcher::manifest::{Platform, PlatformArchive, ReleaseManifest, Sha256Digest};
use umicraft_launcher::publish::{self, ManifestInput, SigningSecret};
use umicraft_launcher::signature::ReleaseKey;
use umicraft_launcher::state::LauncherState;
use umicraft_launcher::transport::{BodySink, Transport};
use umicraft_launcher::update::{UpdateOutcome, Updater, UpdaterConfig};
use umicraft_launcher::{LauncherError, LauncherResult};

const BASE: &str = "https://test.invalid/channels";
const PLATFORM: Platform = Platform::LinuxX86_64;

/// What the in-memory server answers for one URL.
#[derive(Debug, Clone)]
enum Route {
    Body(Vec<u8>),
    /// Sends the first `n` bytes, then the connection drops.
    CutAfter(Vec<u8>, usize),
}

#[derive(Debug, Default)]
struct MemoryTransport {
    routes: Mutex<HashMap<String, Route>>,
    requests: Mutex<Vec<String>>,
}

impl MemoryTransport {
    fn set(&self, url: &str, route: Route) {
        if let Ok(mut routes) = self.routes.lock() {
            routes.insert(url.to_owned(), route);
        }
    }

    fn clear(&self) {
        if let Ok(mut routes) = self.routes.lock() {
            routes.clear();
        }
    }

    fn requested(&self, url: &str) -> usize {
        self.requests
            .lock()
            .map(|requests| requests.iter().filter(|r| r.as_str() == url).count())
            .unwrap_or_default()
    }
}

impl Transport for MemoryTransport {
    async fn get<'a>(&'a self, url: &'a str, sink: &'a mut BodySink<'_>) -> LauncherResult<()> {
        if let Ok(mut requests) = self.requests.lock() {
            requests.push(url.to_owned());
        }
        let route = self
            .routes
            .lock()
            .ok()
            .and_then(|routes| routes.get(url).cloned());
        let not_found = LauncherError::HttpStatus {
            url: url.to_owned(),
            status: 404,
        };
        match route {
            Some(Route::Body(body)) => body.chunks(7).try_for_each(sink),
            Some(Route::CutAfter(body, n)) => {
                sink(&body[..n])?;
                Err(LauncherError::HttpStatus {
                    url: url.to_owned(),
                    status: 599,
                })
            }
            None => Err(not_found),
        }
    }
}

/// A test release server: signs manifests with a test key.
struct Fixture {
    root: PathBuf,
    secret: SigningSecret,
    transport: Arc<MemoryTransport>,
    updater: Updater<Arc<MemoryTransport>>,
}

fn fixture(name: &str) -> Fixture {
    let root = std::env::temp_dir().join(format!("umicraft-updater-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let secret = SigningSecret::from_hex(&"42".repeat(32)).unwrap_or_else(|e| panic!("{e}"));
    let key = ReleaseKey::from_hex(&secret.public_hex()).unwrap_or_else(|e| panic!("{e}"));
    let config = UpdaterConfig {
        dirs: LauncherDirs::new(&root),
        platform: PLATFORM,
        key,
        channel_base: BASE.to_owned(),
        launcher_version: Version::new(0, 1, 0),
    };
    let transport = Arc::new(MemoryTransport::default());
    Fixture {
        root,
        secret,
        updater: Updater::new(config, Arc::clone(&transport)),
        transport,
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in files {
        writer
            .start_file(*name, options)
            .unwrap_or_else(|e| panic!("{e}"));
        writer.write_all(bytes).unwrap_or_else(|e| panic!("{e}"));
    }
    writer
        .finish()
        .unwrap_or_else(|e| panic!("{e}"))
        .into_inner()
}

fn client_zip(version: &str) -> Vec<u8> {
    zip_of(&[
        ("umicraft-client", format!("client {version}").as_bytes()),
        ("LICENSE-MIT", b"MIT"),
    ])
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap_or_else(|e| panic!("{e}"))
}

fn installed(channel: Channel, text: &str) -> Installed {
    Installed {
        channel,
        version: version(text),
    }
}

impl Fixture {
    fn transport(&self) -> &MemoryTransport {
        &self.transport
    }

    fn dirs(&self) -> &LauncherDirs {
        &self.updater.config().dirs
    }

    fn archive_url(text: &str) -> String {
        format!("https://test.invalid/files/umicraft-{text}-linux-x86_64.zip")
    }

    /// Publishes `text` on its channel: manifest, signature and archive.
    fn publish(&self, text: &str, archive: Vec<u8>) -> ReleaseManifest {
        let url = Self::archive_url(text);
        let entry = PlatformArchive {
            url: url.clone(),
            sha256: Sha256Digest(Sha256::digest(&archive).into()),
            size: archive.len() as u64,
        };
        let manifest = publish::build_manifest(ManifestInput {
            version: version(text),
            commit: "1a2b3c4".to_owned(),
            date: "2026-11-28".to_owned(),
            min_launcher: Version::new(0, 1, 0),
            notes_url: "https://test.invalid/notes".to_owned(),
            archives: BTreeMap::from([(PLATFORM.key().to_owned(), entry)]),
        })
        .unwrap_or_else(|e| panic!("{e}"));
        self.serve_manifest(&manifest);
        self.transport().set(&url, Route::Body(archive));
        manifest
    }

    fn serve_manifest(&self, manifest: &ReleaseManifest) {
        let bytes = publish::manifest_bytes(manifest).unwrap_or_else(|e| panic!("{e}"));
        let url = format!("{BASE}/{}.json", manifest.channel);
        self.transport().set(
            &format!("{url}.sig"),
            Route::Body(self.secret.sign_hex(&bytes).into_bytes()),
        );
        self.transport().set(&url, Route::Body(bytes));
    }

    async fn update(&self, channel: Channel) -> UpdateOutcome {
        self.updater.update(channel, &Progress::new()).await
    }

    fn version_dirs(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dirs().versions_dir())
            .map(|entries| {
                entries
                    .flatten()
                    .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    fn client_text(&self, text: &str) -> String {
        std::fs::read_to_string(self.dirs().client_binary(&version(text), PLATFORM))
            .unwrap_or_default()
    }

    fn state(&self) -> LauncherState {
        LauncherState::load(&self.dirs().state_file()).unwrap_or_else(|e| panic!("{e}"))
    }
}

fn assert_ready(outcome: &UpdateOutcome, expected: &Installed, expected_updated: bool) {
    match outcome {
        UpdateOutcome::Ready {
            installed,
            updated,
            release,
        } => {
            assert_eq!(installed, expected);
            assert_eq!(*updated, expected_updated);
            // The offered release is the channel's, even when it is not installed.
            assert_eq!(release.channel, expected.channel);
            if expected_updated {
                assert_eq!(release.version, expected.version);
            }
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

fn assert_offline(outcome: &UpdateOutcome, expected: &Installed) -> String {
    match outcome {
        UpdateOutcome::Offline { installed, reason } => {
            assert_eq!(installed, expected);
            reason.to_string()
        }
        other => panic!("expected Offline, got {other:?}"),
    }
}

fn no_part_files(dirs: &LauncherDirs) -> bool {
    std::fs::read_dir(dirs.downloads_dir()).map_or(true, |mut entries| entries.next().is_none())
}

#[tokio::test]
async fn a_fresh_machine_installs_the_channel_release() {
    let fx = fixture("fresh");
    fx.publish("0.3.0", client_zip("0.3.0"));

    let outcome = fx.update(Channel::Stable).await;
    assert_ready(&outcome, &installed(Channel::Stable, "0.3.0"), true);
    assert_eq!(fx.client_text("0.3.0"), "client 0.3.0");
    assert_eq!(
        fx.state().current,
        Some(installed(Channel::Stable, "0.3.0"))
    );
    assert!(no_part_files(fx.dirs()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let binary = fx.dirs().client_binary(&version("0.3.0"), PLATFORM);
        let mode = std::fs::metadata(binary)
            .map(|m| m.permissions().mode())
            .unwrap_or(0);
        assert_eq!(mode & 0o111, 0o111, "client must be executable");
    }
}

#[tokio::test]
async fn an_up_to_date_client_is_not_downloaded_again() {
    let fx = fixture("uptodate");
    fx.publish("0.3.0", client_zip("0.3.0"));
    fx.update(Channel::Stable).await;
    let outcome = fx.update(Channel::Stable).await;
    assert_ready(&outcome, &installed(Channel::Stable, "0.3.0"), false);
    assert_eq!(fx.transport().requested(&Fixture::archive_url("0.3.0")), 1);
}

#[tokio::test]
async fn updates_keep_the_previous_version_and_prune_older_ones() {
    let fx = fixture("prune");
    for (index, text) in ["0.4.0-beta.1", "0.4.0-beta.2", "0.4.0-beta.3"]
        .into_iter()
        .enumerate()
    {
        fx.publish(text, client_zip(text));
        let outcome = fx.update(Channel::Beta).await;
        assert_ready(&outcome, &installed(Channel::Beta, text), true);
        assert_eq!(fx.version_dirs().len(), (index + 1).min(2));
    }
    assert_eq!(fx.version_dirs(), ["0.4.0-beta.2", "0.4.0-beta.3"]);
    assert_eq!(
        fx.state().previous,
        Some(installed(Channel::Beta, "0.4.0-beta.2"))
    );
}

#[tokio::test]
async fn a_bad_signature_installs_nothing() {
    let fx = fixture("badsig");
    let manifest = fx.publish("0.3.0", client_zip("0.3.0"));
    let mut forged = manifest.clone();
    forged.commit = "evil".to_owned();
    // Serve the forged bytes under the genuine signature.
    let genuine = fx
        .secret
        .sign_hex(&publish::manifest_bytes(&manifest).unwrap_or_default());
    let url = format!("{BASE}/stable.json");
    fx.transport().set(
        &url,
        Route::Body(publish::manifest_bytes(&forged).unwrap_or_default()),
    );
    fx.transport()
        .set(&format!("{url}.sig"), Route::Body(genuine.into_bytes()));

    let outcome = fx.update(Channel::Stable).await;
    assert!(
        matches!(
            outcome,
            UpdateOutcome::Unavailable(LauncherError::BadSignature)
        ),
        "{outcome:?}"
    );
    assert!(fx.version_dirs().is_empty());
    assert_eq!(fx.transport().requested(&Fixture::archive_url("0.3.0")), 0);
}

#[tokio::test]
async fn a_corrupted_archive_is_refused_and_the_installed_version_still_launches() {
    let fx = fixture("hash");
    fx.publish("0.3.0", client_zip("0.3.0"));
    fx.update(Channel::Stable).await;

    fx.publish("0.3.1", client_zip("0.3.1"));
    let mut tampered = client_zip("0.3.1");
    let last = tampered.len() - 1;
    tampered[last] ^= 0xff;
    fx.transport()
        .set(&Fixture::archive_url("0.3.1"), Route::Body(tampered));

    let outcome = fx.update(Channel::Stable).await;
    let reason = assert_offline(&outcome, &installed(Channel::Stable, "0.3.0"));
    assert!(reason.contains("SHA-256"), "{reason}");
    assert_eq!(fx.version_dirs(), ["0.3.0"]);
    assert_eq!(
        fx.state().current,
        Some(installed(Channel::Stable, "0.3.0"))
    );
    assert!(no_part_files(fx.dirs()));
}

#[tokio::test]
async fn an_interrupted_download_changes_nothing_and_the_next_run_completes() {
    let fx = fixture("cut");
    let archive = client_zip("0.3.0");
    fx.publish("0.3.0", archive.clone());
    fx.transport().set(
        &Fixture::archive_url("0.3.0"),
        Route::CutAfter(archive.clone(), 10),
    );

    let outcome = fx.update(Channel::Stable).await;
    assert!(
        matches!(
            outcome,
            UpdateOutcome::Unavailable(LauncherError::HttpStatus { .. })
        ),
        "{outcome:?}"
    );
    assert!(fx.version_dirs().is_empty());
    assert!(no_part_files(fx.dirs()));

    fx.transport()
        .set(&Fixture::archive_url("0.3.0"), Route::Body(archive));
    assert_ready(
        &fx.update(Channel::Stable).await,
        &installed(Channel::Stable, "0.3.0"),
        true,
    );
}

#[tokio::test]
async fn a_body_larger_than_announced_is_cut_off() {
    let fx = fixture("oversize");
    let manifest = fx.publish("0.3.0", client_zip("0.3.0"));
    let mut bigger = client_zip("0.3.0");
    bigger.extend_from_slice(&[0; 4096]);
    fx.transport()
        .set(&Fixture::archive_url("0.3.0"), Route::Body(bigger));

    let outcome = fx.update(Channel::Stable).await;
    let expected_limit = manifest
        .archive(PLATFORM)
        .map(|a| a.size)
        .unwrap_or_default();
    assert!(
        matches!(outcome, UpdateOutcome::Unavailable(LauncherError::TooLarge { limit, .. }) if limit == expected_limit),
        "{outcome:?}"
    );
}

#[tokio::test]
async fn offline_launches_the_installed_version() {
    let fx = fixture("offline");
    fx.publish("0.3.0", client_zip("0.3.0"));
    fx.update(Channel::Stable).await;
    fx.transport().clear();

    let outcome = fx.update(Channel::Stable).await;
    assert_offline(&outcome, &installed(Channel::Stable, "0.3.0"));
}

#[tokio::test]
async fn an_older_release_on_the_same_channel_is_ignored() {
    let fx = fixture("stale");
    fx.publish("0.3.1", client_zip("0.3.1"));
    fx.update(Channel::Stable).await;
    fx.publish("0.3.0", client_zip("0.3.0"));

    let outcome = fx.update(Channel::Stable).await;
    assert_ready(&outcome, &installed(Channel::Stable, "0.3.1"), false);
    assert_eq!(fx.transport().requested(&Fixture::archive_url("0.3.0")), 0);
}

#[tokio::test]
async fn switching_to_an_older_channel_asks_before_installing() {
    let fx = fixture("downgrade");
    fx.publish("0.4.0-nightly.20261128", client_zip("nightly"));
    fx.update(Channel::Nightly).await;
    fx.publish("0.3.0", client_zip("0.3.0"));

    let outcome = fx.update(Channel::Stable).await;
    let UpdateOutcome::NeedsDowngrade {
        installed: current,
        manifest,
    } = outcome
    else {
        panic!("expected NeedsDowngrade, got {outcome:?}");
    };
    assert_eq!(
        current,
        installed(Channel::Nightly, "0.4.0-nightly.20261128")
    );
    assert_eq!(
        fx.state().channel,
        Channel::Stable,
        "the choice is remembered"
    );

    let confirmed = fx.updater.install(&manifest, &Progress::new()).await;
    assert_eq!(confirmed.ok(), Some(installed(Channel::Stable, "0.3.0")));
    assert_ready(
        &fx.update(Channel::Stable).await,
        &installed(Channel::Stable, "0.3.0"),
        false,
    );
}

#[tokio::test]
async fn a_release_for_a_newer_launcher_keeps_the_installed_client() {
    let fx = fixture("minlauncher");
    fx.publish("0.3.0", client_zip("0.3.0"));
    fx.update(Channel::Stable).await;
    let mut manifest = fx.publish("0.4.0", client_zip("0.4.0"));
    manifest.min_launcher = Version::new(9, 0, 0);
    fx.serve_manifest(&manifest);

    let outcome = fx.update(Channel::Stable).await;
    match outcome {
        UpdateOutcome::LauncherTooOld {
            installed: current,
            required,
        } => {
            assert_eq!(current, Some(installed(Channel::Stable, "0.3.0")));
            assert_eq!(required, Version::new(9, 0, 0));
        }
        other => panic!("expected LauncherTooOld, got {other:?}"),
    }
}

#[tokio::test]
async fn a_damaged_current_install_falls_back_and_is_repaired() {
    let fx = fixture("repair");
    fx.publish("0.3.0", client_zip("0.3.0"));
    fx.update(Channel::Stable).await;
    fx.publish("0.3.1", client_zip("0.3.1"));
    fx.update(Channel::Stable).await;
    let _ = std::fs::remove_dir_all(fx.dirs().version_dir(&version("0.3.1")));

    // Offline: the previous version is what can be launched.
    let manifest_url = format!("{BASE}/stable.json");
    let saved = fx
        .transport()
        .routes
        .lock()
        .ok()
        .and_then(|r| r.get(&manifest_url).cloned());
    fx.transport().clear();
    assert_offline(
        &fx.update(Channel::Stable).await,
        &installed(Channel::Stable, "0.3.0"),
    );

    // Back online: 0.3.1 is installed again.
    if let Some(route) = saved {
        fx.transport().set(&manifest_url, route);
    }
    fx.publish("0.3.1", client_zip("0.3.1"));
    assert_ready(
        &fx.update(Channel::Stable).await,
        &installed(Channel::Stable, "0.3.1"),
        true,
    );
    assert_eq!(fx.client_text("0.3.1"), "client 0.3.1");
}

#[tokio::test]
async fn a_corrupt_state_file_starts_fresh() {
    let fx = fixture("corruptstate");
    let state_file = fx.dirs().state_file();
    std::fs::create_dir_all(fx.dirs().root()).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&state_file, "not = [valid").unwrap_or_else(|e| panic!("{e}"));
    fx.publish("0.3.0", client_zip("0.3.0"));
    assert_ready(
        &fx.update(Channel::Stable).await,
        &installed(Channel::Stable, "0.3.0"),
        true,
    );
}

#[tokio::test]
async fn an_archive_escaping_its_directory_is_refused() {
    let fx = fixture("zipslip");
    let evil = zip_of(&[("umicraft-client", b"client"), ("../../escaped", b"evil")]);
    fx.publish("0.3.0", evil);

    let outcome = fx.update(Channel::Stable).await;
    assert!(
        matches!(
            outcome,
            UpdateOutcome::Unavailable(LauncherError::UnsafeArchivePath(_))
        ),
        "{outcome:?}"
    );
    assert!(
        !fx.root.join("escaped").exists() && !fx.dirs().versions_dir().join("../escaped").exists()
    );
    assert!(
        fx.version_dirs().is_empty(),
        "the staging directory is removed"
    );
}

#[tokio::test]
async fn an_archive_without_the_client_is_refused() {
    let fx = fixture("nobinary");
    fx.publish("0.3.0", zip_of(&[("LICENSE-MIT", b"MIT")]));
    let outcome = fx.update(Channel::Stable).await;
    assert!(
        matches!(
            outcome,
            UpdateOutcome::Unavailable(LauncherError::MissingClientBinary(_))
        ),
        "{outcome:?}"
    );
}

#[test]
fn version_dir_names_keep_pre_release_and_build_metadata() {
    let dirs = LauncherDirs::new(Path::new("/x"));
    let dir = dirs.version_dir(&version("0.4.0-beta.1"));
    assert!(dir.ends_with("0.4.0-beta.1"));
}
