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
mod tools;
mod uv;
mod xcode;

use std::ops::{Deref, DerefMut};
use std::process::Command;
#[cfg(unix)]
use std::{fs, io::Write, os::unix::fs::PermissionsExt, process::Stdio};

/// A `manul` command together with the sandbox directory it runs in.
///
/// Dereferences to the inner [`Command`], so it is configured and run like
/// one. The sandbox (its `HOME` and its empty tools directory) is removed when
/// the guard is dropped, so test runs do not leave directories behind in
/// Cargo's temp dir.
pub struct Sandbox {
    command: Command,
    root: tempfile::TempDir,
}

impl Sandbox {
    /// The sandbox `HOME` this command runs with by default.
    pub fn home(&self) -> std::path::PathBuf {
        self.root.path().join("home")
    }

    /// The empty tools directory that is the command's default `PATH`.
    pub fn tools(&self) -> std::path::PathBuf {
        self.root.path().join("bin")
    }
}

impl Deref for Sandbox {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.command
    }
}

impl DerefMut for Sandbox {
    fn deref_mut(&mut self) -> &mut Command {
        &mut self.command
    }
}

/// Builds a `manul` command isolated from the developer's machine.
///
/// Every invocation gets its own fresh `HOME` (under Cargo's per-target temp
/// dir, so it is never the real home), runs from inside it, has a `PATH` that
/// is a single empty tools directory (so a test that forgets a fake cannot
/// reach a real tool such as `curl` or `git`), and has the variables that
/// could redirect config or data lookups, pick an editor or change the output
/// styling removed. As a result the default
/// config dir is `$HOME/.config/manul` inside that sandbox and `.manul.conf`
/// auto-discovery never walks the real home. Tests override any of this with
/// later `.env(...)`, `.env_remove(...)` or `.current_dir(...)` calls, e.g.
/// pointing `PATH` at a directory holding only the fakes they need. The
/// sandbox is deleted when the returned guard is dropped.
pub fn manul() -> Sandbox {
    sandboxed(env!("CARGO_BIN_EXE_manul"))
}

/// Like [`manul`], but runs `program` (e.g. a copy of the binary placed at a
/// configured install path) in the same isolated environment.
pub fn sandboxed(program: impl AsRef<std::ffi::OsStr>) -> Sandbox {
    let root = tempfile::Builder::new()
        .prefix("manul-home-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    let home = root.path().join("home");
    let tools = root.path().join("bin");
    std::fs::create_dir(&home).unwrap();
    std::fs::create_dir(&tools).unwrap();
    let mut command = Command::new(program);
    command
        .env("HOME", &home)
        .env("PATH", &tools)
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
        "VISUAL",
        "EDITOR",
        "MANUL_INIT_SYSTEM_PATH",
        "PIPX_HOME",
        "NO_COLOR",
        "COLORTERM",
    ] {
        command.env_remove(var);
    }
    Sandbox { command, root }
}

/// Runs `command` like `output()`, retrying while its program is busy.
/// Executing a file this process just wrote can fail with ETXTBSY on Linux:
/// another test thread forking at that moment briefly holds a copy of the
/// write descriptor until its child execs.
pub fn output_when_free(command: &mut Command) -> std::process::Output {
    let mut attempts = 0;
    loop {
        match command.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 50 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            result => return result.unwrap(),
        }
    }
}

/// The lowercase hex SHA-256 digest of `bytes`.
#[cfg(unix)]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Writes a fake tool that can be executed right away. A child process does the
/// writing: a write descriptor of this process could be inherited by a child
/// another test thread forks meanwhile, and `manul` would then fail to run the
/// tool with ETXTBSY (see [`output_when_free`]).
#[cfg(unix)]
pub fn make_executable(path: &std::path::Path, contents: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "exec /bin/cat > \"$1\"", "sh"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = writer.stdin.take().unwrap();
    stdin.write_all(contents.as_bytes()).unwrap();
    drop(stdin);
    assert!(writer.wait().unwrap().success(), "{}", path.display());
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}
