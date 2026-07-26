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

#[cfg(unix)]
#[test]
fn groups_brew_results_in_the_final_summary() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    let brew = bin.join("brew");
    fs::write(
        &brew,
        r#"#!/bin/sh
case "$*" in
  "list --formula old"|"list --cask installed-app")
    exit 0
    ;;
  "outdated --formula --quiet")
    printf 'old\n'
    exit 0
    ;;
  "outdated --cask --quiet")
    printf 'old-app\n'
    exit 0
    ;;
  list\ *)
    exit 1
    ;;
esac
exit 0
"#,
    )
    .unwrap();
    fs::set_permissions(&brew, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[\"old\", \"fresh\"]\ncasks=[\"installed-app\"]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "brew-install,brew-update,brew-upgrade,brew-casks"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(summary.contains("Brew installed: fresh (formula)"));
    assert!(summary.contains("Brew upgraded: old, old-app"));
    assert!(summary.contains("Brew update: metadata, outdated packages checked"));
    assert!(summary.contains("Brew already installed: old (formula), installed-app (cask)"));
    for old_line in [
        "brew brew fresh (",
        "brew brew old (",
        "brew cask installed-app (",
        "brew upgrade (",
        "brew casks (",
        "brew outdated (",
    ] {
        assert!(
            !summary.contains(old_line),
            "summary still contains ungrouped line: {old_line}"
        );
    }
}

#[cfg(unix)]
#[test]
fn brew_install_migrates_malformed_legacy_config_to_typed_toml() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    let brew = bin.join("brew");
    fs::write(
        &brew,
        "#!/bin/sh\nif [ \"$1 $2 $3\" = \"list --formula chezmoi\" ]; then\n  exit 0\nfi\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&brew, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        config.join("config.toml"),
        "[brew]\ntap = [\n  \"homebrew/cask\"\n]\npackages = [\n  brew \"gh\"\n]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["brew", "install", "chezmoi"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved = fs::read_to_string(config.join("config.toml")).unwrap();
    let parsed: toml::Table = toml::from_str(&saved).unwrap();
    let brew = parsed["brew"].as_table().unwrap();
    assert!(brew.contains_key("taps"));
    assert!(brew.contains_key("brews"));
    assert!(brew.contains_key("casks"));
    assert!(!brew.contains_key("tap"));
    assert!(!brew.contains_key("packages"));
    assert!(saved.contains("\"homebrew/cask\""));
    assert!(saved.contains("\"gh\""));
    assert!(saved.contains("\"chezmoi\""));
}

#[cfg(unix)]
#[test]
fn brew_install_reports_package_already_in_config() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    let brew = bin.join("brew");
    fs::write(
        &brew,
        "#!/bin/sh\nif [ \"$1 $2 $3\" = \"list --formula jq\" ]; then\n  exit 0\nfi\nexit 1\n",
    )
    .unwrap();
    fs::set_permissions(&brew, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[\"jq\"]\ncasks=[]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["brew", "install", "jq"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains(&format!(
        "already in {}: jq",
        config.join("config.toml").display()
    )));
}

#[cfg(unix)]
#[test]
fn brew_uninstall_reports_package_not_in_config() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    let brew = bin.join("brew");
    fs::write(&brew, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&brew, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["brew", "uninstall", "jq"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains(&format!(
        "not in {}: jq",
        config.join("config.toml").display()
    )));
}
