use std::process::Command;
#[cfg(unix)]
use std::{fs, os::unix::fs::PermissionsExt};

fn manul() -> Command {
    Command::new(env!("CARGO_BIN_EXE_manul"))
}

#[test]
fn reports_cargo_package_version() {
    let output = manul().arg("--version").output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        format!("manul {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn lists_split_brew_steps() {
    let output = manul().arg("--list").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for id in [
        "brew-install",
        "brew-update",
        "brew-upgrade",
        "brew-casks",
        "brew-cleanup",
        "brew-doctor",
    ] {
        assert!(stdout.contains(id), "missing {id}");
    }
}

#[test]
fn rejects_unknown_steps() {
    let output = manul()
        .arg("--only")
        .arg("does-not-exist")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unknown step id"));
}

#[test]
fn prints_config_path_without_creating_it() {
    let dir = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .args(["config", "--path"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        dir.path().join("config.toml").to_string_lossy()
    );
    assert!(!dir.path().join("config.toml").exists());
}

#[test]
fn legacy_brew_alias_selects_four_steps_but_not_doctor() {
    let dir = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", "")
        .args(["--dry-run", "--only", "brew"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for title in [
        "Homebrew: refresh metadata",
        "Homebrew: upgrade formulae",
        "Homebrew: upgrade casks",
        "Homebrew: remove all cached downloads",
    ] {
        assert!(stdout.contains(title), "missing {title}");
    }
    assert!(!stdout.contains("diagnostic checks"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("deprecated"));
}

#[test]
fn dry_run_does_not_auto_register_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(project.join(".manul.conf"), "SKILL_GROUPS=()\n").unwrap();
    let config = dir.path().join("config");
    let output = manul()
        .current_dir(&project)
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", "")
        .args(["--dry-run", "--only", "rust"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(!config.join("projects").exists());
    assert!(String::from_utf8_lossy(&output.stdout).contains("would register project"));
}

#[cfg(unix)]
#[test]
fn brew_installed_check_does_not_print_package_files() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    let brew = bin.join("brew");
    fs::write(
        &brew,
        "#!/bin/sh\nif [ \"$1 $2 $3\" = \"list --formula demo\" ]; then\n  echo /opt/homebrew/Cellar/demo/1.0/bin/demo\n  exit 0\nfi\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&brew, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[\"demo\"]\ncasks=[]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "brew-install"])
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("/opt/homebrew/Cellar/demo"));
    assert!(stdout.contains("already installed"));
}
