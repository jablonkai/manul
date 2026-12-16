use super::*;

/// Runs the `sdk` step with HOME pointing at a temp dir holding a fake SDKMAN
/// whose `sdk` function logs its argv and the first line of stdin (the `yes`
/// answer). `installed` candidates get a `candidates/<name>/current` directory;
/// a name ending in `/` gets only the empty directory `sdk uninstall` leaves.
/// `sdk <action> broken` exits non-zero.
#[cfg(unix)]
fn run_sdk_step(
    config_toml: &str,
    extra_args: &[&str],
    installed: &[&str],
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let sdkman = home.join(".sdkman");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(sdkman.join("bin")).unwrap();
    fs::create_dir_all(&config).unwrap();
    for name in installed {
        let candidate = sdkman.join("candidates").join(name);
        if name.ends_with('/') {
            fs::create_dir_all(candidate).unwrap();
        } else {
            fs::create_dir_all(candidate.join("current")).unwrap();
        }
    }
    fs::write(
        sdkman.join("bin/sdkman-init.sh"),
        "sdk() {\n  read -r answer\n  printf '%s|%s\\n' \"$*\" \"$answer\" >> \"$MANUL_TEST_LOG\"\n  \
         [ \"$2\" != broken ]\n}\n",
    )
    .unwrap();
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let output = manul()
        .env("HOME", &home)
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", "/usr/bin:/bin")
        .args(["--only", "sdk"])
        .args(extra_args)
        .output()
        .unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

#[cfg(unix)]
#[test]
fn sdk_updates_only_configured_candidates_and_continues_after_failure() {
    let (output, log) = run_sdk_step(
        "[sdkman]\ncandidates = [\"broken\", \"java\", \"gradle\"]\n",
        &[],
        &["broken", "java", "unrelated"],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!output.status.success(), "a failed candidate fails the run");
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            "selfupdate|y",
            "update|y",
            "upgrade broken|y",
            "upgrade java|y",
            "install gradle|y",
        ]
    );
    assert!(!stdout.contains("kotlin toolchain warm-up"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn sdk_installs_a_candidate_whose_versions_were_all_uninstalled() {
    let (output, log) = run_sdk_step(
        "[sdkman]\ncandidates = [\"java\", \"gradle\"]\n",
        &[],
        &["java/", "gradle"],
    );
    assert!(output.status.success());
    assert_eq!(
        log.lines().skip(2).collect::<Vec<_>>(),
        ["install java|y", "upgrade gradle|y"]
    );
}

#[cfg(unix)]
#[test]
fn sdk_default_candidate_is_kotlintoolchain_and_dry_run_prints_commands() {
    let (output, log) = run_sdk_step("", &["--dry-run"], &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(log.is_empty(), "dry-run must not execute sdk: {log}");
    for expected in ["selfupdate", "update", "install kotlintoolchain"] {
        assert!(
            stdout.contains(&format!("sdkman-init.sh {expected}")),
            "{expected}: {stdout}"
        );
    }
    assert!(stdout.contains("kotlin toolchain warm-up"), "{stdout}");
}

#[test]
fn sdk_fails_without_a_usable_home() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("HOME", "")
        .env("MANUL_CONFIG_DIR", config.path())
        .args(["--only", "sdk"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("✗ sdk — manul: $HOME is not set"),
        "{stdout}"
    );
}
