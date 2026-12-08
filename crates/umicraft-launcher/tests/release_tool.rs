// SPDX-License-Identifier: MIT OR Apache-2.0

//! End-to-end run of the `umicraft-release` binary, in the order the release
//! workflow uses it: keygen, channel, manifest, sign, verify.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn tool(args: &[&str], secret: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_umicraft-release"));
    command
        .args(args)
        .env_remove("UMICRAFT_RELEASE_SIGNING_KEY");
    if let Some(secret) = secret {
        command.env("UMICRAFT_RELEASE_SIGNING_KEY", secret);
    }
    command
        .output()
        .unwrap_or_else(|err| panic!("run umicraft-release: {err}"))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("umicraft-release-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_else(|err| panic!("{err}"));
    dir
}

fn path(dir: &Path, file: &str) -> String {
    dir.join(file).to_string_lossy().into_owned()
}

#[test]
fn channel_prints_the_channel_of_a_version() {
    let output = tool(&["channel", "0.4.0-nightly.20261128+g1a2b3c4"], None);
    assert!(output.status.success());
    assert_eq!(stdout(&output).trim(), "nightly");

    let output = tool(&["channel", "0.4.0-alpha.1"], None);
    assert!(!output.status.success());
}

#[test]
fn keygen_manifest_sign_verify_and_tamper() {
    let dir = scratch_dir("flow");
    let (secret, public) = (path(&dir, "release.key"), path(&dir, "release-key.pub"));
    assert!(tool(&["keygen", &secret, &public], None).status.success());
    // Never overwrite an existing key.
    assert!(!tool(&["keygen", &secret, &public], None).status.success());

    let archive = path(&dir, "umicraft-0.4.0-beta.1-linux-x86_64.zip");
    std::fs::write(&archive, b"archive").unwrap_or_else(|err| panic!("{err}"));
    let manifest = path(&dir, "beta.json");
    let archive_arg = format!("linux-x86_64={archive}");
    let output = tool(
        &[
            "manifest",
            "--version",
            "0.4.0-beta.1",
            "--commit",
            "1a2b3c4",
            "--date",
            "2026-11-28",
            "--min-launcher",
            "0.1.0",
            "--notes-url",
            "https://github.com/MATHIP6/umicraft/releases/tag/v0.4.0-beta.1",
            "--url-base",
            "https://github.com/MATHIP6/umicraft/releases/download/v0.4.0-beta.1/",
            "--archive",
            &archive_arg,
            "--out",
            &manifest,
        ],
        None,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = std::fs::read_to_string(&manifest).unwrap_or_else(|err| panic!("{err}"));
    assert!(text.contains(
        "\"url\": \"https://github.com/MATHIP6/umicraft/releases/download/v0.4.0-beta.1/umicraft-0.4.0-beta.1-linux-x86_64.zip\""
    ));

    assert!(
        !tool(&["sign", &manifest], None).status.success(),
        "no secret in env"
    );
    let secret_hex = std::fs::read_to_string(&secret).unwrap_or_else(|err| panic!("{err}"));
    assert!(tool(&["sign", &manifest], Some(secret_hex.trim()))
        .status
        .success());

    assert!(tool(&["verify", &manifest, "beta", &public], None)
        .status
        .success());
    assert!(!tool(&["verify", &manifest, "stable", &public], None)
        .status
        .success());

    std::fs::write(&manifest, text.replace("\"size\": 7", "\"size\": 8"))
        .unwrap_or_else(|err| panic!("{err}"));
    assert!(!tool(&["verify", &manifest, "beta", &public], None)
        .status
        .success());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bad_arguments_exit_with_usage_code_2() {
    let output = tool(&["manifest", "--version"], None);
    assert_eq!(output.status.code(), Some(2));
    let output = tool(&["unknown"], None);
    assert_eq!(output.status.code(), Some(2));
}
