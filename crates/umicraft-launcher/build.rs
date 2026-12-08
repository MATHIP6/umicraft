// SPDX-License-Identifier: MIT OR Apache-2.0

//! Gives the Windows launcher its icon and version details (ADR-0101).
//!
//! The window's own icon is set at run time (`app::viewport`), but Explorer,
//! the Start menu and shortcuts read the icon from the executable's
//! resources. They are linked into `umicraft-launcher.exe` only: the release
//! tool is a developer command and keeps the default.

use std::io;

const ICON: &str = "assets/app-icon.ico";

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed={ICON}");
    // The target, not the host: `cfg!(windows)` would describe the machine
    // running this script.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon(ICON)
        // Windows shows FileDescription as the application's name (Task
        // Manager, "Open with"); the default would be the package name.
        .set("FileDescription", "Umicraft launcher")
        .set("ProductName", "Umicraft launcher")
        .set("CompanyName", "Umicraft")
        .set("LegalCopyright", "MIT OR Apache-2.0");
    resource.compile_for("umicraft-launcher")
}
