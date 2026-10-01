//! End-to-end tests driving the compiled `manul` binary with fake tools on
//! `PATH`.

mod brew;
mod cargo;
mod chezmoi;
mod cleanup;
mod flutter;
mod general;
mod init;
mod macos;
mod mise;
mod npm;
mod pins;
mod projects;
mod sdkman;
mod self_update;
mod uv;
mod xcode;

use std::process::Command;
#[cfg(unix)]
use std::{fs, os::unix::fs::PermissionsExt};

pub fn manul() -> Command {
    Command::new(env!("CARGO_BIN_EXE_manul"))
}

#[cfg(unix)]
pub fn make_executable(path: &std::path::Path, contents: &str) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
