// SPDX-License-Identifier: MIT OR Apache-2.0

//! `umicraft-release`: the release tool of the update channels (ADR-0099).
//!
//! ```text
//! umicraft-release keygen <secret-file> <public-file>
//! umicraft-release channel <version>
//! umicraft-release manifest --version V --commit SHA --date YYYY-MM-DD
//!     --min-launcher V --notes-url URL --url-base URL
//!     --archive <platform>=<path> [--archive ...] --out FILE
//! umicraft-release sign <manifest>            (key in UMICRAFT_RELEASE_SIGNING_KEY)
//! umicraft-release verify <manifest> <channel> <public-file>
//! ```
//!
//! `keygen` is run once by the project owner; the other commands run in the
//! release workflows (`.github/workflows/publish.yml`).

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use semver::Version;
use thiserror::Error;
use umicraft_launcher::channel::Channel;
use umicraft_launcher::publish::{self, ManifestInput, SigningSecret};
use umicraft_launcher::signature::ReleaseKey;
use umicraft_launcher::LauncherError;

/// The environment variable that holds the secret key in CI.
const SECRET_ENV: &str = "UMICRAFT_RELEASE_SIGNING_KEY";

const USAGE: &str = "usage:
  umicraft-release keygen <secret-file> <public-file>
  umicraft-release channel <version>
  umicraft-release manifest --version V --commit SHA --date YYYY-MM-DD
      --min-launcher V --notes-url URL --url-base URL
      --archive <platform>=<path> [--archive ...] --out FILE
  umicraft-release sign <manifest>      (secret key in UMICRAFT_RELEASE_SIGNING_KEY)
  umicraft-release verify <manifest> <channel> <public-file>";

#[derive(Debug, Error)]
enum ToolError {
    #[error("{0}\n\n{USAGE}")]
    Usage(String),
    #[error("{SECRET_ENV} is not set")]
    MissingSecret,
    #[error(transparent)]
    Launcher(#[from] LauncherError),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("umicraft-release: {error}");
            match error {
                ToolError::Usage(_) => ExitCode::from(2),
                _ => ExitCode::FAILURE,
            }
        }
    }
}

fn run(args: &[String]) -> Result<(), ToolError> {
    let (command, rest) = args
        .split_first()
        .ok_or_else(|| ToolError::Usage("missing command".to_owned()))?;
    match (command.as_str(), rest) {
        ("keygen", [secret, public]) => keygen(Path::new(secret), Path::new(public)),
        ("channel", [version]) => {
            let version = parse_version(version)?;
            let channel = Channel::of(&version).ok_or(LauncherError::NoChannel(version))?;
            println!("{channel}");
            Ok(())
        }
        ("manifest", options) => manifest(options),
        ("sign", [manifest]) => sign(Path::new(manifest)),
        ("verify", [manifest, channel, public]) => {
            verify(Path::new(manifest), channel, Path::new(public))
        }
        _ => Err(ToolError::Usage(format!(
            "bad command or arguments: {command}"
        ))),
    }
}

/// Writes a new key pair. Refuses to overwrite either file, so an existing release
/// key is never lost by mistake; the secret file is readable by its owner only.
fn keygen(secret_path: &Path, public_path: &Path) -> Result<(), ToolError> {
    let secret = SigningSecret::generate()?;
    write_new(
        secret_path,
        format!("{}\n", secret.to_hex()).as_bytes(),
        true,
    )?;
    write_new(
        public_path,
        format!("{}\n", secret.public_hex()).as_bytes(),
        false,
    )?;
    println!(
        "secret key: {} (store it as the {SECRET_ENV} secret, then delete it)",
        secret_path.display()
    );
    println!("public key: {}", public_path.display());
    Ok(())
}

fn manifest(options: &[String]) -> Result<(), ToolError> {
    let mut values: BTreeMap<&str, &str> = BTreeMap::new();
    let mut archives = Vec::new();
    for pair in options.chunks(2) {
        let [flag, value] = pair else {
            return Err(ToolError::Usage(format!("{} needs a value", pair[0])));
        };
        match flag.as_str() {
            "--archive" => archives.push(value.as_str()),
            "--version" | "--commit" | "--date" | "--min-launcher" | "--notes-url"
            | "--url-base" | "--out" => {
                if values.insert(flag.as_str(), value.as_str()).is_some() {
                    return Err(ToolError::Usage(format!("{flag} given twice")));
                }
            }
            _ => return Err(ToolError::Usage(format!("unknown option {flag}"))),
        }
    }
    let required = |flag: &str| {
        values
            .get(flag)
            .copied()
            .ok_or_else(|| ToolError::Usage(format!("missing {flag}")))
    };
    if archives.is_empty() {
        return Err(ToolError::Usage("missing --archive".to_owned()));
    }
    let url_base = required("--url-base")?.trim_end_matches('/');
    let mut entries = BTreeMap::new();
    for archive in archives {
        let (platform, path) = archive.split_once('=').ok_or_else(|| {
            ToolError::Usage(format!("--archive {archive}: expected <platform>=<path>"))
        })?;
        let path = PathBuf::from(path);
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| ToolError::Usage(format!("--archive {archive}: no file name")))?;
        let entry = publish::archive_entry(&path, format!("{url_base}/{file_name}"))?;
        entries.insert(platform.to_owned(), entry);
    }
    let manifest = publish::build_manifest(ManifestInput {
        version: parse_version(required("--version")?)?,
        commit: required("--commit")?.to_owned(),
        date: required("--date")?.to_owned(),
        min_launcher: parse_version(required("--min-launcher")?)?,
        notes_url: required("--notes-url")?.to_owned(),
        archives: entries,
    })?;
    let out = Path::new(required("--out")?);
    write_file(out, &publish::manifest_bytes(&manifest)?)?;
    println!(
        "{} manifest {} written to {}",
        manifest.channel,
        manifest.version,
        out.display()
    );
    Ok(())
}

fn sign(manifest: &Path) -> Result<(), ToolError> {
    let secret_hex = std::env::var(SECRET_ENV).map_err(|_| ToolError::MissingSecret)?;
    let secret = SigningSecret::from_hex(&secret_hex)?;
    let bytes = read_file(manifest)?;
    let signature_path = signature_path(manifest);
    write_file(
        &signature_path,
        format!("{}\n", secret.sign_hex(&bytes)).as_bytes(),
    )?;
    println!("signature written to {}", signature_path.display());
    Ok(())
}

/// Checks a signed manifest exactly as the launcher will, against the public key
/// file the launcher is built with: a secret that does not match it fails here
/// instead of on every player's machine.
fn verify(manifest: &Path, channel: &str, public: &Path) -> Result<(), ToolError> {
    let channel = Channel::ALL
        .into_iter()
        .find(|candidate| candidate.name() == channel)
        .ok_or_else(|| ToolError::Usage(format!("unknown channel {channel}")))?;
    let key = ReleaseKey::from_hex(&read_text(public)?)?;
    let signature = read_text(&signature_path(manifest))?;
    let verified = key.verify_manifest(&read_file(manifest)?, &signature, channel)?;
    println!(
        "{} manifest {} verifies",
        verified.channel, verified.version
    );
    Ok(())
}

fn signature_path(manifest: &Path) -> PathBuf {
    let mut path = manifest.as_os_str().to_owned();
    path.push(".sig");
    PathBuf::from(path)
}

fn parse_version(text: &str) -> Result<Version, ToolError> {
    Version::parse(text).map_err(|err| ToolError::Usage(format!("bad version {text:?}: {err}")))
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> ToolError + '_ {
    move |source| {
        ToolError::Launcher(LauncherError::Io {
            path: path.to_owned(),
            source,
        })
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>, ToolError> {
    std::fs::read(path).map_err(io_error(path))
}

fn read_text(path: &Path) -> Result<String, ToolError> {
    std::fs::read_to_string(path).map_err(io_error(path))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), ToolError> {
    std::fs::write(path, bytes).map_err(io_error(path))
}

fn write_new(path: &Path, bytes: &[u8], private: bool) -> Result<(), ToolError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut file = options.open(path).map_err(io_error(path))?;
    file.write_all(bytes).map_err(io_error(path))
}
