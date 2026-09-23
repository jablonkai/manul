use std::process::Command;
#[cfg(unix)]
use std::{fs, os::unix::fs::PermissionsExt};

fn manul() -> Command {
    Command::new(env!("CARGO_BIN_EXE_manul"))
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path, contents: &str) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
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
        "brew-mas",
        "brew-vscode",
        "brew-whalebrew",
        "brew-cleanup",
        "brew-doctor",
    ] {
        assert!(stdout.contains(id), "missing {id}");
    }
}

#[test]
fn lists_opt_in_mole_steps() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for id in ["mo-purge", "mo-installer"] {
        assert!(stdout.contains(id), "missing {id}");
        let line = stdout.lines().find(|line| line.starts_with(id)).unwrap();
        assert!(
            line.contains("(skipped by config)"),
            "{id} should be opt-in"
        );
    }
}

#[test]
fn lists_cleanmymac_steps_with_safe_defaults() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);

    for id in ["cleanmymac-clean", "cleanmymac-optimize"] {
        let line = stdout.lines().find(|line| line.starts_with(id)).unwrap();
        assert!(
            !line.contains("(skipped by config)"),
            "{id} should run by default"
        );
    }

    let purge = stdout
        .lines()
        .find(|line| line.starts_with("cleanmymac-purge"))
        .unwrap();
    assert!(
        purge.contains("(skipped by config)"),
        "cleanmymac-purge should be opt-in"
    );
}

#[test]
fn uses_recommended_steps_with_no_config_or_without_steps() {
    let no_config = tempfile::tempdir().unwrap();
    let without_steps = tempfile::tempdir().unwrap();
    std::fs::write(
        without_steps.path().join("config.toml"),
        "enabled_groups = []\n",
    )
    .unwrap();

    let outputs = [no_config.path(), without_steps.path()].map(|config_dir| {
        manul()
            .env("MANUL_CONFIG_DIR", config_dir)
            .arg("--list")
            .output()
            .unwrap()
    });
    for output in &outputs {
        assert!(output.status.success());
    }
    assert_eq!(outputs[0].stdout, outputs[1].stdout);

    let stdout = String::from_utf8_lossy(&outputs[0].stdout);
    let lines = stdout.lines().collect::<Vec<_>>();
    assert!(lines.first().unwrap().starts_with("self"));
    let macos = lines
        .iter()
        .position(|line| line.starts_with("macos"))
        .unwrap();
    let brew_cleanup = lines
        .iter()
        .position(|line| line.starts_with("brew-cleanup"))
        .unwrap();
    assert!(macos < brew_cleanup);
    assert!(lines[brew_cleanup].contains("(skipped by config)"));
}

#[cfg(unix)]
#[test]
fn runs_explicit_mole_maintenance_steps() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("mo"),
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$MANUL_TEST_LOG\"\n",
    );

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "mo-purge,mo-installer"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(log).unwrap(), "purge\ninstaller\n");
}

#[cfg(unix)]
#[test]
fn runs_explicit_cleanmymac_maintenance_steps() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("cleanmymac"),
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$MANUL_TEST_LOG\"\n",
    );

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args([
            "--only",
            "cleanmymac-clean,cleanmymac-purge,cleanmymac-optimize",
        ])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(log).unwrap(), "clean\noptimize\npurge\n");
}

#[cfg(unix)]
fn run_flutter_step(config_toml: Option<&str>) -> (std::process::Output, String) {
    run_flutter_step_with(config_toml, &[], false)
}

/// Runs the `flutter` step against a fake `flutter` that logs its argv. With
/// `fail_channel`, `flutter channel ...` exits non-zero.
#[cfg(unix)]
fn run_flutter_step_with(
    config_toml: Option<&str>,
    extra_args: &[&str],
    fail_channel: bool,
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("flutter"),
        "#!/bin/sh\nprintf 'flutter %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         if [ \"$1\" = channel ]; then\n\
           [ \"$#\" -eq 2 ] || exit 3\n\
           [ -z \"$FAKE_FLUTTER_FAIL_CHANNEL\" ] || exit 1\n\
         fi\n",
    );
    if let Some(text) = config_toml {
        fs::write(config.join("config.toml"), text).unwrap();
    }
    let mut cmd = manul();
    cmd.env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "flutter"])
        .args(extra_args);
    if fail_channel {
        cmd.env("FAKE_FLUTTER_FAIL_CHANNEL", "1");
    }
    let output = cmd.output().unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

#[cfg(unix)]
#[test]
fn flutter_upgrade_is_safe_by_default() {
    let (output, log) = run_flutter_step(None);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(log, "flutter upgrade\n");
}

#[cfg(unix)]
#[test]
fn flutter_upgrade_force_is_opt_in() {
    let (output, log) = run_flutter_step(Some("flutter_upgrade_mode = \"force\"\n"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(log, "flutter upgrade --force\n");
}

#[cfg(unix)]
#[test]
fn rejects_unknown_flutter_upgrade_mode() {
    let (output, log) = run_flutter_step(Some("flutter_upgrade_mode = \"yolo\"\n"));
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("invalid flutter_upgrade_mode 'yolo'")
    );
    assert!(log.is_empty());
}

#[cfg(unix)]
#[test]
fn flutter_channel_is_left_unchanged_by_default() {
    let (output, log) = run_flutter_step(Some("flutter_channel = \"\"\n"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(log, "flutter upgrade\n");
}

#[cfg(unix)]
#[test]
fn flutter_channel_is_selected_before_upgrade() {
    let (output, log) = run_flutter_step(Some(
        "flutter_channel = \"beta\"\nflutter_upgrade_mode = \"force\"\n",
    ));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(log, "flutter channel beta\nflutter upgrade --force\n");
}

#[cfg(unix)]
#[test]
fn flutter_channel_failure_skips_upgrade() {
    let (output, log) = run_flutter_step_with(Some("flutter_channel = \"beta\"\n"), &[], true);
    assert!(!output.status.success());
    assert_eq!(log, "flutter channel beta\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("flutter channel selection failed"));
}

#[cfg(unix)]
#[test]
fn flutter_channel_dry_run_shows_both_commands() {
    let (output, log) = run_flutter_step_with(
        Some("flutter_channel = \"stable\"\n"),
        &["--dry-run"],
        false,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(log.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let channel = stdout.find("$ flutter channel stable").expect("channel");
    let upgrade = stdout.find("$ flutter upgrade").expect("upgrade");
    assert!(channel < upgrade, "{stdout}");
}

#[cfg(unix)]
#[test]
fn rejects_invalid_flutter_channel() {
    for bad in ["--force", "-beta", "be ta", "beta;id", "beta/x"] {
        let (output, log) = run_flutter_step(Some(&format!("flutter_channel = \"{bad}\"\n")));
        assert!(!output.status.success(), "{bad}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("invalid flutter_channel"),
            "{bad}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(log.is_empty(), "{bad}");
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
fn lists_steps_in_configured_order_and_enablement() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(
        dir.path().join("config.toml"),
        "steps = [\n  { id = \"pipx\", enabled = true },\n  { id = \"rust\", enabled = false },\n]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines();
    assert!(lines.next().unwrap().starts_with("pipx"));
    let rust = lines.next().unwrap();
    assert!(rust.starts_with("rust"));
    assert!(rust.contains("(skipped by config)"));
    assert!(
        stdout
            .lines()
            .find(|line| line.starts_with("mo-purge"))
            .unwrap()
            .contains("(skipped by config)")
    );
}

#[test]
fn accepts_the_recommended_example_config() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("config.toml"),
        include_str!("../config.example.toml"),
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.lines().next().unwrap().starts_with("self"));
    assert!(
        stdout
            .lines()
            .find(|line| line.starts_with("cleanup"))
            .unwrap()
            .contains("(skipped by config)")
    );
}

#[test]
fn rejects_unknown_or_duplicate_configured_steps() {
    for steps in [
        "steps = [{ id = \"does-not-exist\", enabled = true }]\n",
        "steps = [{ id = \"rust\", enabled = true }, { id = \"rust\", enabled = false }]\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), steps).unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .arg("--list")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("step id"));
    }
}

/// Two ways a user config can be broken: unparsable TOML, and valid TOML
/// with a key manul doesn't recognize. Regression coverage for issue #118:
/// recovery commands must keep working against either.
const INVALID_CONFIGS: [&str; 2] = ["this is not valid toml [[[", "wat = [1, 2, 3]\n"];

#[test]
fn version_ignores_invalid_user_config() {
    for invalid in INVALID_CONFIGS {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), invalid).unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .arg("--version")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            format!("manul {}", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn help_ignores_invalid_user_config_but_warns() {
    for invalid in INVALID_CONFIGS {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), invalid).unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .arg("--help")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("Usage: manul"));
        assert!(stdout.contains("Available steps:"));
        assert!(stdout.lines().any(|line| line.starts_with("self")));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("warning:"),
            "expected a non-fatal warning about the broken config: {stderr}"
        );
    }
}

#[test]
fn config_path_ignores_invalid_user_config() {
    for invalid in INVALID_CONFIGS {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), invalid).unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .args(["config", "--path"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            dir.path().join("config.toml").to_string_lossy()
        );
    }
}

#[cfg(unix)]
#[test]
fn config_editor_opens_despite_invalid_user_config() {
    for invalid in INVALID_CONFIGS {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        let config = dir.path().join("config");
        let marker = dir.path().join("editor-ran");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("config.toml"), invalid).unwrap();
        make_executable(
            &bin.join("fake-editor"),
            "#!/bin/sh\ntouch \"$MANUL_TEST_MARKER\"\n",
        );

        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("EDITOR", bin.join("fake-editor"))
            .env("MANUL_TEST_MARKER", &marker)
            .args(["config"])
            .output()
            .unwrap();

        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(marker.exists(), "editor was never invoked");
        // The broken file is opened as-is, not overwritten with the template.
        assert_eq!(
            fs::read_to_string(config.join("config.toml")).unwrap(),
            invalid
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("warning:"),
            "expected a non-fatal warning about the broken config: {stderr}"
        );
    }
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
    assert!(!summary.contains("Brew already installed:"));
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

#[cfg(unix)]
#[test]
fn brew_install_installs_configured_mas_vscode_and_whalebrew_packages() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("brew"), "#!/bin/sh\nexit 1\n");
    make_executable(
        &bin.join("mas"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then exit 1; fi\nprintf 'mas %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(
        &bin.join("code"),
        "#!/bin/sh\nif [ \"$1\" = --list-extensions ]; then exit 0; fi\nprintf 'code %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(
        &bin.join("whalebrew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf 'COMMAND IMAGE\\n'; exit 0; fi\nprintf 'whalebrew %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[\"497799835\"]\nvscode=[\"editorconfig.editorconfig\"]\nwhalebrew=[\"whalebrew/wget\"]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "brew-install"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let commands = fs::read_to_string(log).unwrap();
    assert!(commands.contains("mas install 497799835"));
    assert!(commands.contains("code --install-extension editorconfig.editorconfig"));
    assert!(commands.contains("whalebrew install whalebrew/wget"));
}

#[cfg(unix)]
#[test]
fn typed_brew_commands_accept_package_types_with_and_without_dashes() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then exit 1; fi\nexit 0\n",
    );
    make_executable(
        &bin.join("mas"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then exit 1; fi\nexit 0\n",
    );
    make_executable(
        &bin.join("code"),
        "#!/bin/sh\nif [ \"$1\" = --list-extensions ]; then exit 0; fi\nexit 0\n",
    );
    make_executable(
        &bin.join("whalebrew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf 'COMMAND IMAGE\\n'; exit 0; fi\nexit 0\n",
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[]\nvscode=[]\nwhalebrew=[]\n",
    )
    .unwrap();

    for args in [
        ["brew", "install", "cask", "app-one"],
        ["brew", "install", "--cask", "app-two"],
        ["brew", "install", "mas", "497799835"],
        ["brew", "install", "--mas", "497799836"],
        ["brew", "install", "vscode", "publisher.one"],
        ["brew", "install", "--vscode", "publisher.two"],
        ["brew", "install", "whalebrew", "whalebrew/one"],
        ["brew", "install", "--whalebrew", "whalebrew/two"],
    ] {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("PATH", &bin)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let saved: toml::Table =
        toml::from_str(&fs::read_to_string(config.join("config.toml")).unwrap()).unwrap();
    let brew = saved["brew"].as_table().unwrap();
    for (key, expected) in [
        ("casks", ["app-one", "app-two"]),
        ("mas", ["497799835", "497799836"]),
        ("vscode", ["publisher.one", "publisher.two"]),
        ("whalebrew", ["whalebrew/one", "whalebrew/two"]),
    ] {
        let values: Vec<_> = brew[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert_eq!(values, expected);
    }
}

#[cfg(unix)]
#[test]
fn dedicated_steps_update_configured_mas_vscode_and_whalebrew_packages() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("mas"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf '497799835 Xcode\\n'; exit 0; fi\nprintf 'mas %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(
        &bin.join("code"),
        "#!/bin/sh\nif [ \"$1\" = --list-extensions ]; then printf 'editorconfig.editorconfig\\n'; exit 0; fi\nprintf 'code %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(
        &bin.join("whalebrew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf 'COMMAND IMAGE\\nwget whalebrew/wget\\n'; exit 0; fi\n",
    );
    make_executable(
        &bin.join("docker"),
        "#!/bin/sh\nprintf 'docker %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[\"497799835\"]\nvscode=[\"editorconfig.editorconfig\"]\nwhalebrew=[\"whalebrew/wget\"]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "brew-mas,brew-vscode,brew-whalebrew"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let commands = fs::read_to_string(log).unwrap();
    assert!(commands.contains("mas update 497799835"));
    assert!(commands.contains("code --install-extension editorconfig.editorconfig --force"));
    assert!(commands.contains("docker pull whalebrew/wget"));
}

#[test]
fn empty_companion_updates_are_omitted_from_the_final_summary() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[]\nvscode=[]\nwhalebrew=[]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .args(["--only", "brew-mas,brew-vscode,brew-whalebrew"])
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    for kind in ["mas", "vscode", "whalebrew"] {
        assert!(stdout.contains(&format!("{kind} update — no packages configured")));
        assert!(!summary.contains(&format!("{kind} update (no packages configured)")));
    }
}

#[test]
fn refuses_to_run_without_a_trustworthy_home_directory() {
    // Regression test for the bug where an unresolvable $HOME silently fell
    // back to `/`, and cleanup then joined cache paths onto that root value
    // (see `env -u HOME manul --dry-run --only cleanup` in the issue).
    let output = manul()
        .env_remove("HOME")
        .env_remove("MANUL_CONFIG_DIR")
        .args(["--dry-run", "--only", "cleanup"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("HOME"), "stderr: {stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("rm -rf"),
        "no destructive command should ever be printed: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn cleanup_step_skips_cleanly_and_never_invokes_rm_when_home_is_unresolvable() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("rm"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );

    // MANUL_CONFIG_DIR bypasses the user-scoped-configuration refusal so we
    // can exercise the cleanup step's own home-directory guard directly.
    let output = manul()
        .env_remove("HOME")
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "cleanup"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("rm -rf"),
        "no destructive command should ever be printed: {stdout}"
    );
    assert!(
        stdout.contains("developer cache cleanup"),
        "expected a clean skip of the home-scoped cleanup portion: {stdout}"
    );
    assert!(!log.exists(), "rm must never be invoked: {stdout}");
}

#[cfg(unix)]
#[test]
fn unknown_skill_group_in_project_config_fails_the_projects_step() {
    // Regression test for #119: an unknown skill group used to be recorded
    // as a Skipped RunResult, so `manul --only projects` could exit 0 even
    // though the requested project skill sync never actually ran.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let project = dir.path().join("project");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&project).unwrap();
    make_executable(&bin.join("gh"), "#!/bin/sh\nexit 0\n");
    fs::write(
        project.join(".manul.conf"),
        "SKILL_GROUPS=(totally-bogus-group)\n",
    )
    .unwrap();
    fs::write(
        config.join("projects"),
        format!("{}\n", project.canonicalize().unwrap().display()),
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "projects"])
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("unknown skill group: totally-bogus-group"),
        "stdout: {stdout}"
    );
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(
        summary.contains("0 ok · 1 failed · 0 skipped"),
        "expected the failure to be tallied: {summary}"
    );
}

#[cfg(unix)]
#[test]
fn malformed_registered_project_config_fails_the_projects_step() {
    // Regression test for #119: a malformed .manul.conf for a registered
    // project used to be recorded as Skipped, hiding a real error behind a
    // zero exit code.
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let project = dir.path().join("project");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".manul.conf"), "NOT_A_REAL_VARIABLE=(x)\n").unwrap();
    fs::write(
        config.join("projects"),
        format!("{}\n", project.canonicalize().unwrap().display()),
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", "")
        .args(["--only", "projects"])
        .output()
        .unwrap();

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("is not a literal SKILL_GROUPS/EXTRA_SKILLS/TARGETS assignment"),
        "stdout: {stdout}"
    );
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(
        summary.contains("0 ok · 1 failed · 0 skipped"),
        "expected the failure to be tallied: {summary}"
    );
}

#[test]
fn missing_gh_cli_still_reports_a_clean_skip_not_a_failure() {
    // Legitimate "tool not installed" skips must stay Skipped/exit-0 — this
    // guards against over-correcting #119 into treating every skip as an
    // error.
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", "")
        .args(["--only", "skills"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("skills — gh CLI not installed"));
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(
        summary.contains("0 ok · 0 failed · 1 skipped"),
        "summary: {summary}"
    );
}

#[cfg(unix)]
#[test]
fn typed_uninstall_uses_native_tools_and_removes_config_entries() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\nif [ \"$1 $2\" = \"list --cask\" ]; then exit 0; fi\nprintf 'brew %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(
        &bin.join("mas"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf '%s App\\n' \"$2\"; exit 0; fi\nprintf 'mas %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(
        &bin.join("code"),
        "#!/bin/sh\nif [ \"$1\" = --list-extensions ]; then printf 'publisher.one\\npublisher.two\\n'; exit 0; fi\nprintf 'code %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(
        &bin.join("whalebrew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf 'COMMAND IMAGE\\none whalebrew/one\\ntwo whalebrew/two\\n'; exit 0; fi\nprintf 'whalebrew %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[\"app-one\", \"app-two\"]\nmas=[\"497799835\", \"497799836\"]\nvscode=[\"publisher.one\", \"publisher.two\"]\nwhalebrew=[\"whalebrew/one\", \"whalebrew/two\"]\n",
    )
    .unwrap();

    for args in [
        ["brew", "uninstall", "cask", "app-one"],
        ["brew", "uninstall", "--cask", "app-two"],
        ["brew", "uninstall", "mas", "497799835"],
        ["brew", "uninstall", "--mas", "497799836"],
        ["brew", "uninstall", "vscode", "publisher.one"],
        ["brew", "uninstall", "--vscode", "publisher.two"],
        ["brew", "uninstall", "whalebrew", "whalebrew/one"],
        ["brew", "uninstall", "--whalebrew", "whalebrew/two"],
    ] {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("PATH", &bin)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let commands = fs::read_to_string(log).unwrap();
    assert!(commands.contains("brew uninstall --cask app-one"));
    assert!(commands.contains("brew uninstall --cask app-two"));
    assert!(commands.contains("mas uninstall 497799835"));
    assert!(commands.contains("mas uninstall 497799836"));
    assert!(commands.contains("code --uninstall-extension publisher.one"));
    assert!(commands.contains("code --uninstall-extension publisher.two"));
    assert!(commands.contains("whalebrew uninstall one"));
    assert!(commands.contains("whalebrew uninstall two"));
    let saved: toml::Table =
        toml::from_str(&fs::read_to_string(config.join("config.toml")).unwrap()).unwrap();
    let brew = saved["brew"].as_table().unwrap();
    for key in ["casks", "mas", "vscode", "whalebrew"] {
        assert!(
            brew[key].as_array().unwrap().is_empty(),
            "{key} was not empty"
        );
    }
}

/// Runs the `self` step from a copy of the binary configured as the installed
/// `manul_install_path`, with fake `curl` (answering GitHub's latest-release
/// API with `release_json`, or failing when it is `None`) and fake `cargo`
/// (logging its argv and "building" a replacement binary).
#[cfg(unix)]
fn run_self_step(release_json: Option<&str>, extra_args: &[&str], bad_build: bool) -> SelfStep {
    let envs: &[(&str, &str)] = if bad_build {
        &[("FAKE_BAD_BUILD", "1")]
    } else {
        &[]
    };
    run_self_step_env(release_json, extra_args, envs)
}

/// The body of the fake manul that the fake `cargo` builds (after a
/// `VERSION=` line). It logs its private handoff environment and argv, creates
/// the startup marker unless FAKE_CHILD_IGNORES_MARKER is set, and exits with
/// FAKE_CHILD_EXIT.
#[cfg(unix)]
const FAKE_CHILD: &str = "if [ \"$1\" = --version ]; then echo \"manul $VERSION\"; exit 0; fi\n\
printf 'child guard=%s\\n' \"$MANUL_SELF_UPDATE_GUARD\" >> \"$MANUL_TEST_LOG\"\n\
printf 'child marker=%s\\n' \"$MANUL_SELF_UPDATE_MARKER\" >> \"$MANUL_TEST_LOG\"\n\
for arg in \"$@\"; do printf 'child arg <%s>\\n' \"$arg\" >> \"$MANUL_TEST_LOG\"; done\n\
[ -n \"$FAKE_CHILD_IGNORES_MARKER\" ] || : > \"$MANUL_SELF_UPDATE_MARKER\"\n\
exit \"${FAKE_CHILD_EXIT:-0}\"\n";

#[cfg(unix)]
fn run_self_step_env(
    release_json: Option<&str>,
    extra_args: &[&str],
    envs: &[(&str, &str)],
) -> SelfStep {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let bin = root.join("bin");
    let config = root.join("config");
    let install = root.join("install");
    let log = root.join("commands.log");
    for d in [&bin, &config, &install] {
        fs::create_dir_all(d).unwrap();
    }
    let installed = install.join("manul");
    fs::copy(env!("CARGO_BIN_EXE_manul"), &installed).unwrap();
    let original = fs::read(&installed).unwrap();
    fs::write(
        config.join("config.toml"),
        format!(
            "manul_repo = \"example/manul\"\nmanul_install_path = \"{}\"\n",
            installed.display()
        ),
    )
    .unwrap();
    make_executable(
        &bin.join("curl"),
        "#!/bin/sh\nprintf 'curl %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         [ -n \"$FAKE_RELEASE\" ] || exit 22\nprintf '%s' \"$FAKE_RELEASE\"\n",
    );
    // The fake build reports the requested tag's version unless
    // FAKE_BAD_BUILD asks for a binary that fails verification.
    make_executable(
        &bin.join("cargo"),
        "#!/bin/sh\nprintf 'cargo %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         while [ \"$#\" -gt 0 ]; do\n\
           case \"$1\" in --tag) tag=\"$2\" ;; --root) root=\"$2\" ;; esac\n\
           shift\n\
         done\n\
         /bin/mkdir -p \"$root/bin\"\n\
         version=\"${tag#v}\"\n\
         [ -z \"$FAKE_BAD_BUILD\" ] || version=0.0.0\n\
         printf '#!/bin/sh\\nVERSION=%s\\n' \"$version\" > \"$root/bin/manul\"\n\
         /bin/cat \"$FAKE_CHILD_SCRIPT\" >> \"$root/bin/manul\"\n\
         /bin/chmod 755 \"$root/bin/manul\"\n",
    );
    let child = root.join("fake-child.sh");
    fs::write(&child, FAKE_CHILD).unwrap();
    let mut cmd = Command::new(&installed);
    cmd.env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("FAKE_CHILD_SCRIPT", &child)
        .env("PATH", &bin)
        .env_remove("MANUL_SELF_UPDATE_GUARD")
        .env_remove("MANUL_SELF_UPDATE_MARKER")
        .args(["--only", "self"])
        .args(extra_args)
        .envs(envs.iter().copied());
    if let Some(json) = release_json {
        cmd.env("FAKE_RELEASE", json);
    }
    let output = cmd.output().unwrap();
    let log = fs::read_to_string(log).unwrap_or_default();
    let after = fs::read(&installed).unwrap();
    let changed = if after == original {
        "unchanged".to_owned()
    } else {
        String::from_utf8_lossy(&after).into_owned()
    };
    let mut entries: Vec<String> = fs::read_dir(&install)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    let backup = match fs::read(install.join("manul.bak")) {
        Ok(bytes) if bytes == original => "original".to_owned(),
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => "none".to_owned(),
    };
    SelfStep {
        output,
        log,
        installed: changed,
        backup,
        entries,
    }
}

#[cfg(unix)]
struct SelfStep {
    output: std::process::Output,
    log: String,
    installed: String,
    backup: String,
    entries: Vec<String>,
}

#[cfg(unix)]
fn release_json(tag: &str) -> String {
    format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[]}}"#)
}

#[cfg(unix)]
#[test]
fn self_update_skips_build_when_latest_release_is_not_newer() {
    for tag in [format!("v{}", env!("CARGO_PKG_VERSION")), "v0.0.1".into()] {
        let SelfStep {
            output,
            log,
            installed,
            ..
        } = run_self_step(Some(&release_json(&tag)), &[], false);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}");
        assert!(stdout.contains("up to date"), "{stdout}");
        assert!(
            log.contains("https://api.github.com/repos/example/manul/releases/latest"),
            "{log}"
        );
        assert!(!log.contains("cargo"), "{log}");
        assert_eq!(installed, "unchanged");
    }
}

#[cfg(unix)]
#[test]
fn self_update_builds_newer_stable_release_tag() {
    let step = run_self_step(Some(&release_json("v999.10.0")), &[], false);
    assert!(
        step.output.status.success(),
        "{}",
        String::from_utf8_lossy(&step.output.stdout)
    );
    assert!(
        step.log
            .contains("cargo install --git https://github.com/example/manul.git --tag v999.10.0"),
        "{}",
        step.log
    );
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
    assert_eq!(step.backup, "original");
    assert_eq!(step.entries, ["manul", "manul.bak"]);
    // The run continues under the new binary with the private guard.
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(stdout.contains("restarting the updated binary"), "{stdout}");
    assert!(step.log.contains("child guard=1\n"), "{}", step.log);
    assert_eq!(child_args(&step.log), ["--only", "self"]);
    assert_marker_cleaned(&step.log);
}

/// The argv the handed-off fake manul logged, in order.
#[cfg(unix)]
fn child_args(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|line| line.strip_prefix("child arg <")?.strip_suffix('>'))
        .collect()
}

/// Asserts the child received a private marker path and that it is gone.
#[cfg(unix)]
fn assert_marker_cleaned(log: &str) {
    let marker = log
        .lines()
        .find_map(|line| line.strip_prefix("child marker="))
        .unwrap_or_else(|| panic!("no marker in {log}"));
    assert!(!marker.is_empty(), "{log}");
    assert!(!std::path::Path::new(marker).exists(), "{marker}");
    assert!(
        !std::path::Path::new(marker).parent().unwrap().exists(),
        "{marker}"
    );
}

#[cfg(unix)]
#[test]
fn self_update_handoff_preserves_arguments_exactly() {
    let step = run_self_step(
        Some(&release_json("v999.10.0")),
        &["--skip=brew-doctor", "-s", "macos,rust", "--", "self"],
        false,
    );
    assert!(step.output.status.success());
    assert_eq!(
        child_args(&step.log),
        [
            "--only",
            "self",
            "--skip=brew-doctor",
            "-s",
            "macos,rust",
            "--",
            "self"
        ]
    );
}

#[cfg(unix)]
#[test]
fn self_update_propagates_child_failures_after_startup_without_rollback() {
    let step = run_self_step_env(
        Some(&release_json("v999.10.0")),
        &[],
        &[("FAKE_CHILD_EXIT", "7")],
    );
    let stderr = String::from_utf8_lossy(&step.output.stderr);
    assert_eq!(step.output.status.code(), Some(7), "{stderr}");
    assert!(!stderr.contains("restoring"), "{stderr}");
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
    assert_eq!(step.backup, "original");
    assert_marker_cleaned(&step.log);
}

#[cfg(unix)]
#[test]
fn self_update_rolls_back_and_runs_previous_version_once_on_startup_failure() {
    for code in ["3", "0"] {
        let step = run_self_step_env(
            Some(&release_json("v999.10.0")),
            &[],
            &[
                ("FAKE_CHILD_EXIT", code),
                ("FAKE_CHILD_IGNORES_MARKER", "1"),
            ],
        );
        let stdout = String::from_utf8_lossy(&step.output.stdout);
        let stderr = String::from_utf8_lossy(&step.output.stderr);
        assert!(!step.output.status.success(), "{stdout}\n{stderr}");
        assert!(stderr.contains("updated manul failed to start"), "{stderr}");
        assert!(
            stderr.contains("restoring the previous version"),
            "{stderr}"
        );
        assert!(stdout.contains("restored previous version"), "{stdout}");
        // The restored binary ran once, under the guard: it resumed after
        // `self` (no second release query or build) and printed its summary.
        assert!(stdout.contains("no steps ran"), "{stdout}");
        assert_eq!(step.log.matches("curl ").count(), 1, "{}", step.log);
        assert_eq!(step.log.matches("cargo ").count(), 1, "{}", step.log);
        assert_eq!(step.log.matches("child guard=").count(), 1, "{}", step.log);
        assert_eq!(step.installed, "unchanged");
        assert_eq!(step.backup, "original");
        assert_eq!(step.entries, ["manul", "manul.bak"]);
        assert_marker_cleaned(&step.log);
    }
}

#[cfg(unix)]
#[test]
fn self_update_guard_skips_self_and_marks_successful_startup() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let marker_str = marker.to_str().unwrap();
    let step = run_self_step_env(
        Some(&release_json("v999.10.0")),
        &[],
        &[
            ("MANUL_SELF_UPDATE_GUARD", "1"),
            ("MANUL_SELF_UPDATE_MARKER", marker_str),
        ],
    );
    assert!(step.output.status.success());
    assert!(step.log.is_empty(), "{}", step.log);
    assert_eq!(step.installed, "unchanged");
    assert!(marker.exists());
    // Invalid arguments are a startup failure: no marker is written.
    fs::remove_file(&marker).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("MANUL_SELF_UPDATE_MARKER", &marker)
        .arg("--bogus")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn self_update_rejects_unverified_build_without_touching_install() {
    let step = run_self_step(Some(&release_json("v999.10.0")), &[], true);
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(!step.output.status.success(), "{stdout}");
    assert!(stdout.contains("install failed"), "{stdout}");
    assert_eq!(step.installed, "unchanged");
    assert_eq!(step.backup, "none");
    assert_eq!(step.entries, ["manul"]);
}

#[cfg(unix)]
#[test]
fn self_update_fails_without_touching_install_on_bad_release_metadata() {
    let draft = r#"{"tag_name":"v999.0.0","draft":true,"prerelease":false}"#;
    let prerelease = r#"{"tag_name":"v999.0.0","draft":false,"prerelease":true}"#;
    let malformed = release_json("v999.0.0-rc.1");
    for release in [
        None,
        Some(draft),
        Some(prerelease),
        Some(malformed.as_str()),
        Some("not json"),
    ] {
        let SelfStep {
            output,
            log,
            installed,
            ..
        } = run_self_step(release, &[], false);
        assert!(!output.status.success(), "{release:?}");
        assert!(!log.contains("cargo"), "{log}");
        assert_eq!(installed, "unchanged");
    }
}

#[cfg(unix)]
#[test]
fn self_update_dry_run_does_not_query_releases() {
    let SelfStep {
        output,
        log,
        installed,
        backup,
        entries,
    } = run_self_step(Some(&release_json("v999.0.0")), &["--dry-run"], false);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("--tag <latest-release-tag>"), "{stdout}");
    assert!(log.is_empty(), "{log}");
    assert!(!stdout.contains("restarting"), "{stdout}");
    assert_eq!(installed, "unchanged");
    assert_eq!(backup, "none");
    assert_eq!(entries, ["manul"]);
}

/// Runs the opt-in `cargo-tools` step against a fake `cargo` that logs its
/// argv and reports `cargo-edit` as installed. `with_updater` places a fake
/// `cargo-install-update` (cargo-update) on PATH; `FAKE_CARGO_FAIL` makes
/// `cargo install <that crate>` fail.
#[cfg(unix)]
fn run_cargo_tools_step(
    config_toml: &str,
    extra_args: &[&str],
    with_updater: bool,
    fail_install: Option<&str>,
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("cargo"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         if [ \"$1\" = install ] && [ \"$2\" = --list ]; then\n\
           printf 'cargo-edit v0.13.0:\\n    cargo-add\\n    cargo-rm\\n'\n\
           exit 0\n\
         fi\n\
         if [ \"$1\" = install ] && [ -n \"$FAKE_CARGO_FAIL\" ] && [ \"$2\" = \"$FAKE_CARGO_FAIL\" ]; then exit 1; fi\n",
    );
    if with_updater {
        make_executable(&bin.join("cargo-install-update"), "#!/bin/sh\nexit 0\n");
    }
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let mut cmd = manul();
    cmd.env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "cargo-tools"])
        .args(extra_args);
    if let Some(name) = fail_install {
        cmd.env("FAKE_CARGO_FAIL", name);
    }
    let output = cmd.output().unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

#[test]
fn lists_cargo_tools_as_opt_in_after_rust() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines = stdout.lines().collect::<Vec<_>>();
    let rust = lines.iter().position(|l| l.starts_with("rust ")).unwrap();
    assert!(lines[rust + 1].starts_with("cargo-tools"));
    assert!(lines[rust + 1].contains("(skipped by config)"));
}

#[cfg(unix)]
#[test]
fn cargo_tools_installs_missing_and_updates_installed_tools_separately() {
    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"cargo-edit\", \"ripgrep\"]\n",
        &[],
        true,
        None,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        log,
        "install --list\ninstall-update cargo-edit\ninstall ripgrep\n"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("cargo install-update cargo-edit"));
    assert!(stdout.contains("cargo install ripgrep"));
}

#[cfg(unix)]
#[test]
fn cargo_tools_update_all_is_opt_in() {
    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"cargo-edit\"]\nupdate_all = true\n",
        &[],
        true,
        None,
    );
    assert!(output.status.success());
    assert_eq!(
        log,
        "install --list\ninstall-update cargo-edit\ninstall-update --all\n"
    );
}

#[cfg(unix)]
#[test]
fn cargo_tools_dry_run_only_queries_installed_tools() {
    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"cargo-edit\", \"ripgrep\"]\nupdate_all = true\n",
        &["--dry-run"],
        true,
        None,
    );
    assert!(output.status.success());
    assert_eq!(log, "install --list\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for cmd in [
        "$ cargo install-update cargo-edit",
        "$ cargo install ripgrep",
        "$ cargo install-update --all",
    ] {
        assert!(stdout.contains(cmd), "missing {cmd}:\n{stdout}");
    }
}

#[cfg(unix)]
#[test]
fn cargo_tools_skips_updates_without_cargo_update() {
    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"cargo-edit\", \"ripgrep\"]\n",
        &[],
        false,
        None,
    );
    assert!(output.status.success());
    assert_eq!(log, "install --list\ninstall ripgrep\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("cargo-update not installed"));
}

#[cfg(unix)]
#[test]
fn cargo_tools_failure_does_not_stop_other_tools() {
    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"ripgrep\", \"cargo-edit\"]\n",
        &[],
        true,
        Some("ripgrep"),
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        log,
        "install --list\ninstall ripgrep\ninstall-update cargo-edit\n"
    );
}

#[cfg(unix)]
#[test]
fn cargo_tools_skips_when_cargo_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("config.toml"),
        "[cargo]\ntools = [\"ripgrep\"]\n",
    )
    .unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", dir.path().join("empty-bin"))
        .args(["--only", "cargo-tools"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("cargo not installed"));
}

#[cfg(unix)]
#[test]
fn rejects_option_like_cargo_tool_names() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("config.toml"),
        "[cargo]\ntools = [\"--git\"]\n",
    )
    .unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid Cargo crate name"));
}

/// Runs the `npm-tools` step against a fake `npm` that logs its argv and
/// reports a temporary global root in which `installed` packages exist.
/// `FAKE_NPM_FAIL` makes `npm install --global <that spec>` fail. `setup`
/// may add further files (e.g. foreign executables) to the fake `bin`.
#[cfg(unix)]
fn run_npm_tools_step(
    config_toml: &str,
    extra_args: &[&str],
    installed: &[&str],
    fail_spec: Option<&str>,
    setup: impl FnOnce(&std::path::Path, &std::path::Path),
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let root = dir.path().join("prefix/lib/node_modules");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    for name in installed {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(root.join(name).join("package.json"), "{}").unwrap();
    }
    fs::create_dir_all(&root).unwrap();
    make_executable(
        &bin.join("npm"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         if [ \"$1\" = root ]; then printf '%s\\n' \"$FAKE_NPM_ROOT\"; exit 0; fi\n\
         if [ \"$1\" = install ] && [ -n \"$FAKE_NPM_FAIL\" ] && [ \"$3\" = \"$FAKE_NPM_FAIL\" ]; then exit 1; fi\n",
    );
    setup(dir.path(), &bin);
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let mut cmd = manul();
    cmd.env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("FAKE_NPM_ROOT", &root)
        .env("PATH", &bin)
        .env_remove("HOMEBREW_PREFIX")
        .args(["--only", "npm-tools"])
        .args(extra_args);
    if let Some(spec) = fail_spec {
        cmd.env("FAKE_NPM_FAIL", spec);
    }
    let output = cmd.output().unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

#[test]
fn lists_npm_tools_enabled_after_cargo_tools() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines = stdout.lines().collect::<Vec<_>>();
    let cargo = lines
        .iter()
        .position(|l| l.starts_with("cargo-tools"))
        .unwrap();
    assert!(lines[cargo + 1].starts_with("npm-tools"));
    assert!(!lines[cargo + 1].contains("skipped"));
}

#[cfg(unix)]
#[test]
fn npm_tools_installs_and_updates_only_configured_packages() {
    let (output, log) = run_npm_tools_step(
        "[npm]\ntools = [\"ctx7@latest\", \"@playwright/cli@latest\", \"typescript@^5.4.0\"]\n",
        &[],
        &["ctx7", "unrelated"],
        None,
        |_, _| {},
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(
        log,
        "root --global\n\
         install --global ctx7@latest\n\
         install --global @playwright/cli@latest\n\
         install --global typescript@^5.4.0\n"
    );
    assert!(!log.contains("update"), "{log}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("npm update ctx7 (ctx7@latest)"), "{stdout}");
    assert!(stdout.contains("npm install @playwright/cli (@playwright/cli@latest)"));
    assert!(stdout.contains("npm install typescript (typescript@^5.4.0)"));
}

#[cfg(unix)]
#[test]
fn npm_tools_uses_embedded_defaults() {
    let (output, log) = run_npm_tools_step("", &[], &[], None, |_, _| {});
    assert!(output.status.success());
    assert_eq!(
        log,
        "root --global\ninstall --global ctx7@latest\ninstall --global @playwright/cli@latest\n"
    );
}

#[cfg(unix)]
#[test]
fn npm_tools_dry_run_only_queries_the_global_root() {
    let (output, log) = run_npm_tools_step(
        "[npm]\ntools = [\"ctx7@latest\", \"@playwright/cli@latest\"]\n",
        &["--dry-run"],
        &["ctx7"],
        None,
        |_, _| {},
    );
    assert!(output.status.success());
    assert_eq!(log, "root --global\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for cmd in [
        "$ npm install --global ctx7@latest",
        "$ npm install --global @playwright/cli@latest",
    ] {
        assert!(stdout.contains(cmd), "missing {cmd}:\n{stdout}");
    }
}

#[cfg(unix)]
#[test]
fn npm_tools_does_not_install_over_homebrew_owned_executables() {
    let (output, log) = run_npm_tools_step(
        "[npm]\ntools = [\"@playwright/cli@latest\", \"ctx7@latest\"]\n",
        &[],
        &[],
        None,
        |dir, bin| {
            let cellar = dir.join("Cellar/playwright-cli/1.0/bin");
            fs::create_dir_all(&cellar).unwrap();
            make_executable(&cellar.join("playwright-cli"), "#!/bin/sh\n");
            std::os::unix::fs::symlink(cellar.join("playwright-cli"), bin.join("playwright-cli"))
                .unwrap();
        },
    );
    assert!(output.status.success());
    assert_eq!(log, "root --global\ninstall --global ctx7@latest\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("'playwright-cli' is already provided by Homebrew"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn npm_tools_warns_when_installed_package_is_shadowed() {
    let (output, log) = run_npm_tools_step(
        "[npm]\ntools = [\"ctx7@latest\"]\n",
        &[],
        &["ctx7"],
        None,
        |_, bin| make_executable(&bin.join("ctx7"), "#!/bin/sh\n"),
    );
    assert!(output.status.success());
    assert_eq!(log, "root --global\ninstall --global ctx7@latest\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("warning: 'ctx7' resolves to"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn npm_tools_failure_does_not_stop_other_packages() {
    let (output, log) = run_npm_tools_step(
        "[npm]\ntools = [\"ctx7@latest\", \"typescript\"]\n",
        &[],
        &[],
        Some("ctx7@latest"),
        |_, _| {},
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        log,
        "root --global\ninstall --global ctx7@latest\ninstall --global typescript\n"
    );
}

#[cfg(unix)]
#[test]
fn npm_tools_skip_wins_over_only() {
    let (output, log) = run_npm_tools_step("", &["--skip", "npm-tools"], &[], None, |_, _| {});
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
}

#[cfg(unix)]
#[test]
fn npm_tools_skips_when_npm_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", dir.path().join("empty-bin"))
        .args(["--only", "npm-tools"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("npm not installed"));
}

#[test]
fn rejects_option_like_npm_package_specs() {
    for bad in ["--prefix=/tmp", "-g", "ctx7 --force", "a\\u0000b"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("config.toml"),
            format!("[npm]\ntools = [\"{bad}\"]\n"),
        )
        .unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .arg("--list")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{bad}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("invalid npm package spec"),
            "{bad}"
        );
    }
}

/// Runs the `uv-tools` step against a fake `uv` that logs its argv and lists
/// `installed` as uv tools. `FAKE_UV_FAIL` makes `uv tool install <that
/// spec>` fail. `setup` may add further files (e.g. pipx executables) to the
/// fake `bin`.
#[cfg(unix)]
fn run_uv_tools_step(
    config_toml: &str,
    extra_args: &[&str],
    installed: &[&str],
    fail_spec: Option<&str>,
    setup: impl FnOnce(&std::path::Path, &std::path::Path),
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    let listing: String = installed
        .iter()
        .map(|name| format!("{name} v1.0.0\\n- {name}\\n"))
        .collect();
    make_executable(
        &bin.join("uv"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
             if [ \"$1\" = tool ] && [ \"$2\" = list ]; then printf '{listing}'; exit 0; fi\n\
             if [ \"$2\" = install ] && [ -n \"$FAKE_UV_FAIL\" ] && [ \"$3\" = \"$FAKE_UV_FAIL\" ]; then exit 1; fi\n"
        ),
    );
    setup(dir.path(), &bin);
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let mut cmd = manul();
    cmd.env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .env_remove("PIPX_HOME")
        .args(["--only", "uv-tools"])
        .args(extra_args);
    if let Some(spec) = fail_spec {
        cmd.env("FAKE_UV_FAIL", spec);
    }
    let output = cmd.output().unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

#[test]
fn lists_uv_tools_enabled_after_npm_tools() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines = stdout.lines().collect::<Vec<_>>();
    let npm = lines
        .iter()
        .position(|l| l.starts_with("npm-tools"))
        .unwrap();
    assert!(lines[npm + 1].starts_with("uv-tools"));
    assert!(!lines[npm + 1].contains("skipped"));
    assert!(lines[npm + 2].starts_with("pipx"));
}

#[cfg(unix)]
#[test]
fn uv_tools_installs_missing_and_upgrades_installed_tools_by_name() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"Pre_Commit>=3\", \"ruff\", \"mkdocs[i18n]>=1.6,<2\"]\n",
        &[],
        &["pre-commit", "unrelated"],
        None,
        |_, _| {},
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(
        log,
        "tool list\n\
         tool upgrade Pre_Commit\n\
         tool install ruff\n\
         tool install mkdocs[i18n]>=1.6,<2\n"
    );
    assert!(!log.contains("--all"), "{log}");
    assert!(!log.contains("unrelated"), "{log}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("uv tool upgrade Pre_Commit"), "{stdout}");
    assert!(stdout.contains("uv tool install ruff"));
    assert!(stdout.contains("uv tool install mkdocs (mkdocs[i18n]>=1.6,<2)"));
}

#[cfg(unix)]
#[test]
fn uv_tools_is_skipped_without_configured_tools() {
    let (output, log) = run_uv_tools_step("", &[], &["ruff"], None, |_, _| {});
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("no tools configured in [uv].tools"));
}

#[cfg(unix)]
#[test]
fn uv_tools_dry_run_only_queries_the_tool_list() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"ruff\", \"black==24.8.0\"]\n",
        &["--dry-run"],
        &["ruff"],
        None,
        |_, _| {},
    );
    assert!(output.status.success());
    assert_eq!(log, "tool list\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for cmd in ["$ uv tool upgrade ruff", "$ uv tool install black==24.8.0"] {
        assert!(stdout.contains(cmd), "missing {cmd}:\n{stdout}");
    }
}

#[cfg(unix)]
#[test]
fn uv_tools_does_not_install_over_pipx_managed_tools() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"ruff\", \"black\"]\n",
        &[],
        &[],
        None,
        |dir, bin| {
            let venv = dir.join("pipx/venvs/ruff/bin");
            fs::create_dir_all(&venv).unwrap();
            make_executable(&venv.join("ruff"), "#!/bin/sh\n");
            std::os::unix::fs::symlink(venv.join("ruff"), bin.join("ruff")).unwrap();
        },
    );
    assert!(output.status.success());
    assert_eq!(log, "tool list\ntool install black\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("'ruff' is already provided by pipx"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn uv_tools_failure_does_not_stop_other_tools() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"ruff\", \"black\"]\n",
        &[],
        &[],
        Some("ruff"),
        |_, _| {},
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(log, "tool list\ntool install ruff\ntool install black\n");
}

#[cfg(unix)]
#[test]
fn uv_tools_skip_wins_over_only() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"ruff\"]\n",
        &["--skip", "uv-tools"],
        &[],
        None,
        |_, _| {},
    );
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
}

#[cfg(unix)]
#[test]
fn uv_tools_skips_when_uv_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("config.toml"), "[uv]\ntools = [\"ruff\"]\n").unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", dir.path().join("empty-bin"))
        .args(["--only", "uv-tools"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("uv not installed"));
}

#[test]
fn rejects_option_like_uv_tool_specs() {
    for bad in [
        "--force",
        "-p",
        "ruff --force",
        "https://example.com/x.whl",
        "./tool",
        "a\\u0000b",
    ] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("config.toml"),
            format!("[uv]\ntools = [\"{bad}\"]\n"),
        )
        .unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .arg("--list")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{bad}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("invalid uv tool spec"),
            "{bad}"
        );
    }
}

/// Sets up a config dir, a fake `pre-commit` that logs its argv and working
/// directory, and two registered projects: `with` (has a pre-commit config)
/// and `without` (does not). Returns (tempdir, bin, config, log, with, without).
#[cfg(unix)]
fn hooks_fixture() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    let with = dir.path().join("with");
    let without = dir.path().join("without");
    for d in [&bin, &config, &with, &without] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(
        &bin.join("pre-commit"),
        "#!/bin/sh\nprintf 'pre-commit %s @ %s\\n' \"$*\" \"$(pwd -P)\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(with.join(".pre-commit-config.yaml"), "repos: []\n").unwrap();
    let (with, without) = (
        with.canonicalize().unwrap(),
        without.canonicalize().unwrap(),
    );
    fs::write(
        config.join("projects"),
        format!("{}\n{}\n", with.display(), without.display()),
    )
    .unwrap();
    (dir, bin, config, log, with, without)
}

#[cfg(unix)]
#[test]
fn project_hooks_installs_pre_commit_hooks_in_the_project() {
    let (_dir, bin, config, log, with, _) = hooks_fixture();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["project", "hooks"])
        .arg(&with)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        format!("pre-commit install --install-hooks @ {}\n", with.display())
    );
}

#[cfg(unix)]
#[test]
fn project_hooks_all_skips_projects_without_pre_commit_config() {
    let (_dir, bin, config, log, with, without) = hooks_fixture();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["project", "hooks", "--all"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(&format!(
        "pre-commit hooks {} — no .pre-commit-config.yaml",
        without.display()
    )));
    assert_eq!(
        fs::read_to_string(&log).unwrap(),
        format!("pre-commit install --install-hooks @ {}\n", with.display())
    );
}

#[cfg(unix)]
#[test]
fn project_hooks_dry_run_runs_nothing() {
    let (_dir, bin, config, log, with, _) = hooks_fixture();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .current_dir(&with)
        .args(["project", "hooks", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("[dry-run] $ pre-commit install --install-hooks")
    );
    assert!(!log.exists());
}

#[cfg(unix)]
#[test]
fn project_hooks_requires_a_registered_project() {
    let (dir, bin, config, log, _, _) = hooks_fixture();
    let other = dir.path().join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join(".pre-commit-config.yaml"), "repos: []\n").unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["project", "hooks"])
        .arg(&other)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("is not a registered project"));
    assert!(!log.exists());
}

#[cfg(unix)]
#[test]
fn project_hooks_fails_with_hint_when_pre_commit_is_missing() {
    let (dir, _bin, config, log, with, _) = hooks_fixture();
    let empty = dir.path().join("empty-bin");
    fs::create_dir(&empty).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &empty)
        .args(["project", "hooks"])
        .arg(&with)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("[uv] tools"));
    assert!(!log.exists());
}

#[cfg(unix)]
#[test]
fn project_hooks_reports_pre_commit_failure() {
    let (_dir, bin, config, log, with, _) = hooks_fixture();
    make_executable(&bin.join("pre-commit"), "#!/bin/sh\nexit 1\n");
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["project", "hooks", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains(&format!("✗ pre-commit hooks {}", with.display()))
    );
}

/// Fake `xcodes`: logs its argv, prints `$FAKE_XCODES_INSTALLED` for
/// `installed` and `$FAKE_XCODES_RUNTIMES` for `runtimes`, and exits 7 when
/// its first argument equals `$FAKE_XCODES_FAIL`.
#[cfg(unix)]
const FAKE_XCODES: &str = "#!/bin/sh\nprintf 'xcodes %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
     if [ \"$1\" = installed ]; then printf '%b' \"$FAKE_XCODES_INSTALLED\"; exit 0; fi\n\
     if [ \"$1\" = runtimes ] && [ \"$#\" -eq 1 ]; then printf '%b' \"$FAKE_XCODES_RUNTIMES\"; exit 0; fi\n\
     if [ \"$1\" = \"$FAKE_XCODES_FAIL\" ]; then exit 7; fi\n";

/// Runs manul with `args` inside a temporary registered project (HOME and
/// cwd are the temp dir) against fake `xcodes`/`brew`. `with_xcodes` controls
/// whether `xcodes` exists up front; fake `brew install xcodes` creates it.
#[cfg(unix)]
fn run_xcode(
    config_toml: &str,
    args: &[&str],
    with_xcodes: bool,
    envs: &[(&str, &str)],
    project_xcode_version: Option<&str>,
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    // `init` prepends ~/.local/bin ahead of Homebrew paths, so the fakes win
    // over a real xcodes on CI runners.
    let bin = dir.path().join(".local/bin");
    let config = dir.path().join("config");
    let project = dir.path().join("project");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".manul.conf"), "").unwrap();
    if let Some(version) = project_xcode_version {
        fs::write(project.join(".xcode-version"), version).unwrap();
    }
    let template = dir.path().join("xcodes.template");
    fs::write(&template, FAKE_XCODES).unwrap();
    if with_xcodes {
        make_executable(&bin.join("xcodes"), FAKE_XCODES);
    }
    make_executable(
        &bin.join("brew"),
        &format!(
            "#!/bin/sh\nprintf 'brew %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
             if [ \"$1 $2\" = 'install xcodes' ]; then /bin/cp '{}' '{}'; /bin/chmod 755 '{}'; fi\n",
            template.display(),
            bin.join("xcodes").display(),
            bin.join("xcodes").display(),
        ),
    );
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let mut cmd = manul();
    cmd.env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", dir.path())
        .env("PATH", &bin)
        .env_remove("FAKE_XCODES_INSTALLED")
        .env_remove("FAKE_XCODES_RUNTIMES")
        .env_remove("FAKE_XCODES_FAIL")
        .current_dir(&project)
        .args(args);
    for (key, value) in envs {
        cmd.env(key, value);
    }
    let output = cmd.output().unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

#[cfg(unix)]
const XCODE_FULL: &str =
    "[xcode]\nversion = \"26.0\"\nselect = true\nruntimes = [\"iOS 26.0\", \"watchOS 26.0\"]\n";

#[test]
fn lists_xcode_as_opt_in_step() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().find(|l| l.starts_with("xcode ")).unwrap();
    assert!(line.contains("(skipped by config)"), "{line}");
}

#[cfg(unix)]
#[test]
fn xcode_does_not_run_in_default_update_sequence() {
    let (output, log) = run_xcode(
        XCODE_FULL,
        &["--dry-run", "--skip", "self,projects,skills,android-skills"],
        true,
        &[],
        None,
    );
    assert!(!log.contains("xcodes"), "{log}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("xcodes install"));
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_is_skipped_without_configured_version() {
    let (output, log) = run_xcode("", &["xcode"], true, &[], Some("16.4\n"));
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("no version configured"));
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_installs_xcodes_version_selection_and_runtimes() {
    let (output, log) = run_xcode(
        XCODE_FULL,
        &["xcode"],
        false,
        &[(
            "FAKE_XCODES_RUNTIMES",
            "-- iOS --\\niOS 26.0 (Installed)\\n",
        )],
        None,
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(
        log,
        "brew install xcodes\nxcodes installed\nxcodes install 26.0\nxcodes select 26.0\n\
         xcodes runtimes\nxcodes runtimes install watchOS 26.0\n"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_skips_installed_and_selected_version() {
    let (output, log) = run_xcode(
        "[xcode]\nversion = \"26.0\"\nselect = true\n",
        &["--only", "xcode"],
        true,
        &[(
            "FAKE_XCODES_INSTALLED",
            "26.0 Beta 3 (17A5276g) /Applications/Xcode-beta.app\\n26.0 (17A324) (Selected) /Applications/Xcode-26.0.0.app\\n",
        )],
        None,
    );
    assert!(output.status.success());
    assert_eq!(log, "xcodes installed\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("already selected"), "{stdout}");
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_does_not_treat_installed_beta_as_stable() {
    let (_, log) = run_xcode(
        "[xcode]\nversion = \"26.0\"\n",
        &["xcode"],
        true,
        &[(
            "FAKE_XCODES_INSTALLED",
            "26.0 Beta 3 (17A5276g) /Applications/Xcode-beta.app\\n",
        )],
        None,
    );
    assert_eq!(log, "xcodes installed\nxcodes install 26.0\n");
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_install_failure_reports_exit_status_and_skips_dependents() {
    let (output, log) = run_xcode(
        XCODE_FULL,
        &["xcode"],
        true,
        &[("FAKE_XCODES_FAIL", "install")],
        None,
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(log, "xcodes installed\nxcodes install 26.0\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("xcodes exited with status 7"), "{stdout}");
    assert!(stdout.contains("Xcode installation failed"), "{stdout}");
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_select_failure_is_reported_as_step_failure() {
    let (output, log) = run_xcode(
        XCODE_FULL,
        &["xcode"],
        true,
        &[("FAKE_XCODES_FAIL", "select")],
        None,
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        log,
        "xcodes installed\nxcodes install 26.0\nxcodes select 26.0\n"
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("Xcode selection failed"));
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_dry_run_only_queries_installed_versions() {
    let (output, log) = run_xcode(XCODE_FULL, &["--dry-run", "xcode"], true, &[], None);
    assert!(output.status.success());
    assert_eq!(log, "xcodes installed\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for command in [
        "$ xcodes install 26.0",
        "$ xcodes select 26.0",
        "$ xcodes runtimes install iOS 26.0",
        "$ xcodes runtimes install watchOS 26.0",
    ] {
        assert!(stdout.contains(command), "missing {command}: {stdout}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn xcode_dry_run_without_xcodes_runs_nothing() {
    let (output, log) = run_xcode(XCODE_FULL, &["--dry-run", "xcode"], false, &[], None);
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("$ brew install xcodes"), "{stdout}");
    assert!(stdout.contains("$ xcodes install 26.0"), "{stdout}");
}

#[cfg(target_os = "macos")]
#[test]
fn project_xcode_version_overrides_global_version() {
    let (output, log) = run_xcode(
        "[xcode]\nversion = \"26.0\"\n",
        &["xcode"],
        true,
        &[],
        Some("16.4\n"),
    );
    assert!(output.status.success());
    assert_eq!(log, "xcodes installed\nxcodes install 16.4\n");
}

#[cfg(target_os = "macos")]
#[test]
fn invalid_project_xcode_version_is_never_used() {
    let (output, log) = run_xcode(
        "[xcode]\nversion = \"26.0\"\n",
        &["xcode"],
        true,
        &[],
        Some("$(touch pwned) --latest\n"),
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(log.is_empty(), "{log}");
    assert!(String::from_utf8_lossy(&output.stdout).contains(".xcode-version"));
}

#[cfg(target_os = "macos")]
#[test]
fn init_manages_xcode_once() {
    let (output, log) = run_xcode(
        "[xcode]\nversion = \"26.0\"\n",
        &["--dry-run", "init", "--only", "xcode"],
        true,
        &[],
        None,
    );
    assert!(output.status.success());
    let xcodes_calls: Vec<&str> = log.lines().filter(|l| l.starts_with("xcodes")).collect();
    assert_eq!(xcodes_calls, ["xcodes installed"], "{log}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.matches("$ xcodes install 26.0").count(),
        1,
        "{stdout}"
    );
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn xcode_is_skipped_outside_macos() {
    let (output, log) = run_xcode(XCODE_FULL, &["xcode"], true, &[], None);
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("Xcode requires macOS"));
}

/// Fake `chezmoi`: logs its argv and prints `$HOME/.local/share/chezmoi` for
/// `source-path`.
#[cfg(unix)]
const FAKE_CHEZMOI: &str = "#!/bin/sh\nprintf 'chezmoi %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
     if [ \"$1\" = source-path ]; then printf '%s\\n' \"$HOME/.local/share/chezmoi\"; fi\n";

#[cfg(unix)]
const CHEZMOI_REPO: &str = "git@github.com:user/dotfiles.git";

/// Runs manul with `args` (HOME is a temp dir) against a fake `chezmoi` in
/// `~/.local/bin`, which `init` puts ahead of Homebrew paths so a real
/// chezmoi on CI runners never shadows it. `initialized` creates a non-empty
/// chezmoi source directory. Returns the output and the fake's command log.
#[cfg(unix)]
fn run_chezmoi(
    config_toml: &str,
    args: &[&str],
    with_chezmoi: bool,
    initialized: bool,
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join(".local/bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    if with_chezmoi {
        make_executable(&bin.join("chezmoi"), FAKE_CHEZMOI);
    }
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\nprintf 'brew %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    if initialized {
        let source = dir.path().join(".local/share/chezmoi");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("dot_zshrc"), "").unwrap();
    }
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", dir.path())
        .env("PATH", &bin)
        .env_remove("XDG_DATA_HOME")
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

/// Init dry-runs touch whatever tools the host has on the Homebrew paths
/// `init` prepends, so they only assert that no chezmoi action failed.
#[cfg(unix)]
fn assert_no_chezmoi_failure(stdout: &str) {
    assert!(
        !stdout.contains("✗ chezmoi") && !stdout.contains("✗ install chezmoi"),
        "{stdout}"
    );
}

#[cfg(unix)]
fn chezmoi_calls(log: &str) -> Vec<&str> {
    log.lines().filter(|l| l.starts_with("chezmoi")).collect()
}

#[test]
fn lists_chezmoi_as_opt_in_step() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().find(|l| l.starts_with("chezmoi ")).unwrap();
    assert!(line.contains("Dotfiles"), "{line}");
    assert!(line.contains("(skipped by config)"), "{line}");
}

#[cfg(unix)]
#[test]
fn chezmoi_does_not_run_in_default_update_sequence() {
    let (output, log) = run_chezmoi(
        "[chezmoi]\nrepo = \"user\"\n",
        &["--dry-run", "--skip", "self,projects,skills,android-skills"],
        true,
        true,
    );
    assert!(chezmoi_calls(&log).is_empty(), "{log}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("chezmoi update"));
}

#[cfg(unix)]
#[test]
fn chezmoi_step_updates_excluding_scripts() {
    let (output, log) = run_chezmoi("", &["chezmoi"], true, true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(
        log,
        "chezmoi source-path\nchezmoi update --exclude=scripts\n"
    );
}

#[cfg(unix)]
#[test]
fn chezmoi_step_runs_scripts_only_when_enabled() {
    let (output, log) = run_chezmoi(
        "[chezmoi]\nrun_scripts = true\n",
        &["--only", "chezmoi"],
        true,
        true,
    );
    assert!(output.status.success());
    assert_eq!(log, "chezmoi source-path\nchezmoi update\n");
}

#[cfg(unix)]
#[test]
fn chezmoi_step_respects_skip_over_only() {
    let (output, log) = run_chezmoi("", &["--only", "chezmoi", "--skip", "chezmoi"], true, true);
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
}

#[cfg(unix)]
#[test]
fn chezmoi_step_dry_run_prints_update() {
    let (output, log) = run_chezmoi("", &["--dry-run", "chezmoi"], true, true);
    assert!(output.status.success());
    assert_eq!(log, "chezmoi source-path\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("$ chezmoi update --exclude=scripts"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn chezmoi_step_skips_when_missing_or_uninitialized() {
    let (output, log) = run_chezmoi("", &["chezmoi"], false, false);
    assert!(output.status.success());
    assert!(log.is_empty(), "{log}");
    assert!(String::from_utf8_lossy(&output.stdout).contains("chezmoi not installed"));

    let (output, log) = run_chezmoi("", &["chezmoi"], true, false);
    assert!(output.status.success());
    assert_eq!(log, "chezmoi source-path\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("not initialized"));
}

#[cfg(unix)]
#[test]
fn init_bootstraps_chezmoi_repo_override_once() {
    let (output, log) = run_chezmoi(
        "",
        &[
            "--dry-run",
            "init",
            "--chezmoi-repo",
            CHEZMOI_REPO,
            "--only",
            "chezmoi",
        ],
        true,
        false,
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_no_chezmoi_failure(&stdout);
    assert_eq!(chezmoi_calls(&log), ["chezmoi source-path"], "{log}");
    assert!(
        stdout.contains(&format!(
            "$ chezmoi init --apply --exclude=scripts -- {CHEZMOI_REPO}"
        )),
        "{stdout}"
    );
    assert!(
        stdout.contains("would reload manul configuration"),
        "{stdout}"
    );
    assert!(!stdout.contains("$ chezmoi update"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn init_uses_configured_chezmoi_repo_and_script_setting() {
    let (output, log) = run_chezmoi(
        "[chezmoi]\nrepo = \"user/dotfiles\"\nrun_scripts = true\n",
        &["--dry-run", "init", "--only", "chezmoi"],
        true,
        false,
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_no_chezmoi_failure(&stdout);
    assert_eq!(chezmoi_calls(&log), ["chezmoi source-path"], "{log}");
    assert!(
        stdout.contains("$ chezmoi init --apply -- user/dotfiles"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn init_does_not_reinitialize_existing_chezmoi_source() {
    let (output, log) = run_chezmoi(
        "[chezmoi]\nrepo = \"user\"\n",
        &["--dry-run", "init", "--only", "chezmoi"],
        true,
        true,
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_no_chezmoi_failure(&stdout);
    assert!(stdout.contains("already exists"), "{stdout}");
    assert!(!stdout.contains("$ chezmoi init"), "{stdout}");
    // The explicit step still updates the existing source directory.
    assert_eq!(
        chezmoi_calls(&log),
        ["chezmoi source-path", "chezmoi source-path"],
        "{log}"
    );
    assert!(
        stdout.contains("$ chezmoi update --exclude=scripts"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn init_without_chezmoi_repo_leaves_chezmoi_alone() {
    let (output, log) = run_chezmoi("", &["--dry-run", "init", "--only", "rust"], true, false);
    assert!(chezmoi_calls(&log).is_empty(), "{log}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("chezmoi"));
}

#[cfg(unix)]
#[test]
fn rejects_untrusted_chezmoi_repo_before_running_anything() {
    for args in [
        &["init", "--chezmoi-repo", "--source=/tmp"][..],
        &["init", "--chezmoi-repo=ext::sh -c id"],
        &["init", "--chezmoi-repo", "user name"],
        &["--chezmoi-repo", CHEZMOI_REPO],
    ] {
        let (output, log) = run_chezmoi("", args, true, false);
        assert!(!output.status.success(), "{args:?}");
        assert!(log.is_empty(), "{args:?}: {log}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("--chezmoi-repo"),
            "{args:?}"
        );
    }
    let (output, log) = run_chezmoi("[chezmoi]\nrepo = \"-x\"\n", &["chezmoi"], true, true);
    assert!(!output.status.success());
    assert!(log.is_empty(), "{log}");
}
