use super::*;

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
fn cargo_tools_reinstalls_only_when_the_pin_changes() {
    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"cargo-edit@0.13.0\"]\n",
        &[],
        true,
        None,
    );
    assert!(output.status.success());
    assert_eq!(log, "install --list\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("already at pinned version"));

    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"cargo-edit@0.14.0\", \"ripgrep@14.1.0\"]\n",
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
        "install --list\n\
         install --force cargo-edit --version 0.14.0\n\
         install ripgrep --version 14.1.0\n"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("cargo install cargo-edit@0.14.0 (pin changed from 0.13.0)")
    );
}

#[cfg(unix)]
#[test]
fn cargo_tools_match_installed_crates_regardless_of_separator_and_case() {
    let (output, log) =
        run_cargo_tools_step("[cargo]\ntools = [\"cargo_edit\"]\n", &[], true, None);
    assert!(output.status.success());
    assert_eq!(log, "install --list\ninstall-update cargo-edit\n");

    let (output, log) = run_cargo_tools_step(
        "[cargo]\ntools = [\"Cargo_Edit@0.13.0\"]\n",
        &[],
        true,
        None,
    );
    assert!(output.status.success());
    assert_eq!(log, "install --list\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("already at pinned version"));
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
