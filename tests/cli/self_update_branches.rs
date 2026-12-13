//! `self` step branches that end before a replacement is built: a binary
//! that is not the configured install, a missing `cargo`, and a failing
//! `cargo install`. In every case the installed executable is untouched.

use super::*;
use std::path::{Path, PathBuf};

#[cfg(unix)]
struct Sandbox {
    _dir: tempfile::TempDir,
    root: PathBuf,
    bin: PathBuf,
    config: PathBuf,
    installed: PathBuf,
}

/// Copies the binary to `<root>/install/manul`, configures `install_path`
/// (the copy when `None`) as `manul_install_path`, and provides a fake `curl`
/// answering the latest-release lookup with a newer release.
#[cfg(unix)]
fn sandbox(install_path: Option<&Path>) -> Sandbox {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let bin = root.join("bin");
    let config = root.join("config");
    let install = root.join("install");
    for d in [&bin, &config, &install] {
        fs::create_dir_all(d).unwrap();
    }
    let installed = install.join("manul");
    fs::copy(env!("CARGO_BIN_EXE_manul"), &installed).unwrap();
    fs::write(
        config.join("config.toml"),
        format!(
            "manul_repo = \"example/manul\"\nmanul_install_path = \"{}\"\n",
            install_path.unwrap_or(&installed).display()
        ),
    )
    .unwrap();
    make_executable(
        &bin.join("curl"),
        "#!/bin/sh\nprintf '%s\\n200' \
         '{\"tag_name\":\"v999.0.0\",\"draft\":false,\"prerelease\":false,\"assets\":[]}'\n",
    );
    Sandbox {
        _dir: dir,
        root,
        bin,
        config,
        installed,
    }
}

#[cfg(unix)]
fn run(sandbox: &Sandbox, program: &Path) -> (std::process::Output, String) {
    let original = fs::read(&sandbox.installed).unwrap();
    let output = output_when_free(
        sandboxed(program)
            .env("MANUL_CONFIG_DIR", &sandbox.config)
            .env("PATH", &sandbox.bin)
            .env("MANUL_TEST_LOG", sandbox.root.join("cargo.log"))
            .args(["--only", "self"]),
    );
    assert_eq!(
        fs::read(&sandbox.installed).unwrap(),
        original,
        "installed binary changed"
    );
    let log = fs::read_to_string(sandbox.root.join("cargo.log")).unwrap_or_default();
    (output, log)
}

#[cfg(unix)]
#[test]
fn self_update_skips_when_not_running_the_configured_install() {
    let elsewhere = PathBuf::from("/nonexistent/manul");
    let sandbox = sandbox(Some(&elsewhere));
    make_executable(
        &sandbox.bin.join("cargo"),
        "#!/bin/sh\necho cargo >> \"$MANUL_TEST_LOG\"\n",
    );
    let (output, log) = run(&sandbox, &sandbox.installed);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(
        stdout.contains("not installed /nonexistent/manul"),
        "{stdout}"
    );
    assert_eq!(log, "");
}

#[cfg(unix)]
#[test]
fn self_update_skips_when_cargo_is_missing() {
    let sandbox = sandbox(None);
    let (output, _) = run(&sandbox, &sandbox.installed);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("cargo not installed"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn self_update_fails_without_touching_install_when_cargo_fails() {
    let sandbox = sandbox(None);
    make_executable(
        &sandbox.bin.join("cargo"),
        "#!/bin/sh\necho \"cargo $1\" >> \"$MANUL_TEST_LOG\"\nexit 101\n",
    );
    let (output, log) = run(&sandbox, &sandbox.installed);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stdout}\n{stderr}");
    assert_eq!(log, "cargo install\n");
    assert!(
        !stdout.contains("restarting the updated binary"),
        "{stdout}"
    );
    let mut entries: Vec<_> = fs::read_dir(sandbox.installed.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    entries.sort();
    assert_eq!(entries, ["manul"]);
}
