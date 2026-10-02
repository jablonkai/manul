//! End-to-end tests driving the compiled `manul` binary with fake tools on
//! `PATH`.

mod brew;
mod cargo;
mod chezmoi;
mod cleanup;
mod flutter;
mod general;
mod harness;
mod init;
mod macos;
mod mise;
mod npm;
mod pins;
mod projects;
mod sdkman;
mod self_rollback;
mod self_update;
mod self_update_branches;
mod uv;
mod xcode;

use std::process::Command;
#[cfg(unix)]
use std::{fs, os::unix::fs::PermissionsExt};

/// Builds a `manul` command isolated from the developer's machine.
///
/// Every invocation gets its own fresh `HOME` (under Cargo's per-target temp
/// dir, so it is never the real home), runs from inside it, sees only the
/// system `PATH`, and has the variables that could redirect config or data
/// lookups removed. As a result the default config dir is
/// `$HOME/.config/manul` inside that sandbox and `.manul.conf` auto-discovery
/// never walks the real home. Tests override any of this with later
/// `.env(...)`, `.env_remove(...)` or `.current_dir(...)` calls.
pub fn manul() -> Command {
    sandboxed(env!("CARGO_BIN_EXE_manul"))
}

/// Like [`manul`], but runs `program` (e.g. a copy of the binary placed at a
/// configured install path) in the same isolated environment.
pub fn sandboxed(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let home = tempfile::Builder::new()
        .prefix("manul-home-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap()
        .keep();
    let mut command = Command::new(program);
    command
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin")
        .current_dir(&home);
    for var in [
        "MANUL_CONFIG_DIR",
        "MANUL_FLUTTER_DIR",
        "MANUL_SELF_UPDATE_GUARD",
        "MANUL_SELF_UPDATE_MARKER",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "HOMEBREW_PREFIX",
        "CARGO_HOME",
        "GH_TOKEN",
        "GITHUB_TOKEN",
    ] {
        command.env_remove(var);
    }
    command
}

#[cfg(unix)]
pub fn make_executable(path: &std::path::Path, contents: &str) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
