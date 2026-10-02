use super::*;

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
fn flutter_upgrade_is_forced_by_default() {
    let (output, log) = run_flutter_step(None);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(log, "flutter upgrade --force\n");
}

#[cfg(unix)]
#[test]
fn flutter_upgrade_safe_is_opt_in() {
    let (output, log) = run_flutter_step(Some("flutter_upgrade_mode = \"safe\"\n"));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(log, "flutter upgrade\n");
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
    assert_eq!(log, "flutter upgrade --force\n");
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

#[cfg(unix)]
#[test]
fn init_dry_run_leaves_zprofile_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let config = dir.path().join("config");
    let bin = dir.path().join("bin");
    let flutter_dir = dir.path().join("flutter");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(flutter_dir.join("bin")).unwrap();
    make_executable(&flutter_dir.join("bin/flutter"), "#!/bin/sh\nexit 0\n");
    fs::write(
        config.join("config.toml"),
        format!("flutter_dir = \"{}\"\n", flutter_dir.display()),
    )
    .unwrap();
    let zprofile = home.join(".zprofile");
    let run = || {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("HOME", &home)
            .env("PATH", &bin)
            .env("MANUL_INIT_SYSTEM_PATH", "")
            .env_remove("HOMEBREW_PREFIX")
            .args(["--dry-run", "init", "--only", "flutter"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    let stdout = run();
    assert!(!zprofile.exists(), "{stdout}");
    assert!(
        stdout.contains("[dry-run] update ~/.zprofile — would append"),
        "{stdout}"
    );

    let original = "alias ll=ls\n";
    fs::write(&zprofile, original).unwrap();
    let stdout = run();
    assert_eq!(fs::read_to_string(&zprofile).unwrap(), original);
    assert!(stdout.contains("would append"), "{stdout}");
}
