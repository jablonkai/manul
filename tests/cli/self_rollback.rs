//! `manul self rollback`: restoring the `.bak` copy kept by the last
//! self-update over `manul_install_path`.

use super::*;
#[cfg(unix)]
use std::path::{Path, PathBuf};

#[cfg(unix)]
const OLD: &str = "#!/bin/sh\necho 'manul 0.0.1'\n";
#[cfg(unix)]
const NEW: &str = "#!/bin/sh\necho 'manul 9.9.9'\n";

/// A temp root with a config dir whose `manul_install_path` is `install`
/// (relative to the root), holding an executable `NEW` binary at
/// `<root>/install/manul`.
#[cfg(unix)]
fn setup(install: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    fs::create_dir_all(root.join("config")).unwrap();
    fs::create_dir_all(root.join("install")).unwrap();
    make_executable(&root.join("install/manul"), NEW);
    fs::write(
        root.join("config/config.toml"),
        format!(
            "manul_install_path = \"{}\"\n",
            root.join(install).display()
        ),
    )
    .unwrap();
    (dir, root)
}

#[cfg(unix)]
fn rollback(root: &Path, extra: &[&str]) -> std::process::Output {
    manul()
        .env("MANUL_CONFIG_DIR", root.join("config"))
        .args(["self", "rollback"])
        .args(extra)
        .output()
        .unwrap()
}

#[cfg(unix)]
#[test]
fn self_rollback_restores_and_verifies_the_backup() {
    let (_dir, root) = setup("install/manul");
    make_executable(&root.join("install/manul.bak"), OLD);
    let out = rollback(&root, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{out:?}");
    assert!(stdout.contains("to manul 0.0.1"), "{stdout}");
    assert_eq!(fs::read_to_string(root.join("install/manul")).unwrap(), OLD);
    // The backup is kept, so the rollback can be repeated.
    assert_eq!(
        fs::read_to_string(root.join("install/manul.bak")).unwrap(),
        OLD
    );
}

#[cfg(unix)]
#[test]
fn self_rollback_dry_run_only_reports() {
    let (_dir, root) = setup("install/manul");
    make_executable(&root.join("install/manul.bak"), OLD);
    let out = rollback(&root, &["--dry-run"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{out:?}");
    assert!(
        stdout.contains("[dry-run] would restore manul 0.0.1"),
        "{stdout}"
    );
    assert_eq!(fs::read_to_string(root.join("install/manul")).unwrap(), NEW);
}

#[cfg(unix)]
#[test]
fn self_rollback_fails_without_a_usable_backup() {
    let (_dir, root) = setup("install/manul");
    let out = rollback(&root, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(stderr.contains("no backup to roll back to"), "{stderr}");

    make_executable(&root.join("install/manul.bak"), "#!/bin/sh\nexit 1\n");
    let out = rollback(&root, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(stderr.contains("is not a usable manul"), "{stderr}");
    assert_eq!(fs::read_to_string(root.join("install/manul")).unwrap(), NEW);
}

#[cfg(unix)]
#[test]
fn self_rollback_follows_a_symlinked_install_path() {
    let (_dir, root) = setup("bin/manul");
    fs::create_dir_all(root.join("bin")).unwrap();
    std::os::unix::fs::symlink(root.join("install/manul"), root.join("bin/manul")).unwrap();
    make_executable(&root.join("install/manul.bak"), OLD);
    let out = rollback(&root, &[]);
    assert!(out.status.success(), "{out:?}");
    assert!(
        fs::symlink_metadata(root.join("bin/manul"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(root.join("install/manul")).unwrap(), OLD);
}

#[test]
fn self_rollback_rejects_unknown_arguments() {
    let out = manul()
        .args(["self", "rollback", "--bogus"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(stderr.contains("usage: manul self rollback"), "{stderr}");
}
