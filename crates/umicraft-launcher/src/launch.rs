// SPDX-License-Identifier: MIT OR Apache-2.0

//! Starting the installed client (ADR-0099).
//!
//! The client is a separate process: the launcher spawns it and exits, and the
//! client outlives it on Linux and on Windows. It runs from the Umicraft data
//! directory, which no update deletes, so that any relative path it writes stays
//! put across versions.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command};

use crate::error::{LauncherError, LauncherResult};

/// Spawns `binary` with `args`, from `working_dir`.
///
/// # Errors
///
/// [`LauncherError::Launch`] when the process cannot be started (missing or not
/// executable binary, bad working directory).
pub fn launch_client(
    binary: &Path,
    working_dir: &Path,
    args: &[OsString],
) -> LauncherResult<Child> {
    Command::new(binary)
        .args(args)
        .current_dir(working_dir)
        .spawn()
        .map_err(|source| LauncherError::Launch {
            path: binary.to_owned(),
            source,
        })
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn runs_the_binary_with_its_arguments_from_the_working_directory() {
        let dir = std::env::temp_dir().join(format!("umicraft-launch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let binary = dir.join("fake-client");
        std::fs::write(&binary, "#!/bin/sh\necho \"$PWD $*\" > out.txt\n")
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| panic!("{e}"));

        let args = [OsString::from("--name"), OsString::from("tester")];
        let status = launch_client(&binary, &dir, &args).and_then(|mut child| {
            child.wait().map_err(|source| LauncherError::Launch {
                path: binary.clone(),
                source,
            })
        });
        let out = std::fs::read_to_string(dir.join("out.txt")).unwrap_or_default();
        let canonical = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        let _ = std::fs::remove_dir_all(&dir);

        assert!(status.is_ok_and(|status| status.success()));
        assert_eq!(out.trim(), format!("{} --name tester", canonical.display()));
    }

    #[test]
    fn a_missing_binary_is_a_launch_error() {
        let result = launch_client(
            Path::new("/nonexistent/umicraft-client"),
            Path::new("/"),
            &[],
        );
        assert!(matches!(result, Err(LauncherError::Launch { .. })));
    }
}
