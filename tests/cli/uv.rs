use super::*;

/// Runs the `uv-tools` step against a fake `uv` that logs its argv and lists
/// `installed` as uv tools (`name` or `name [required: <specifiers>]`). `FAKE_UV_FAIL` makes `uv tool install <that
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
        .map(|entry| {
            let (name, note) = entry.split_once(' ').unwrap_or((entry, ""));
            format!("{name} v1.0.0 {note}\\n- {name}\\n")
        })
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
        &["pre-commit [required: >=3]", "unrelated"],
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
        "tool list --show-version-specifiers --show-extras\n\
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
fn uv_tools_reinstalls_tools_whose_configured_pin_changed() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"ruff==0.6.0\", \"black==24.8.0\", \"mkdocs[i18n]>=1.6,<2\", \"httpie\", \"pre-commit>=3\"]\n",
        &[],
        &[
            "ruff [required: ==0.5.0]",
            "black [required: ==24.8.0]",
            "mkdocs [required: <2, >=1.6] [extras: i18n]",
            "httpie [required: <4]",
            "pre-commit",
        ],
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
        "tool list --show-version-specifiers --show-extras\n\
         tool install --force ruff==0.6.0\n\
         tool upgrade black\n\
         tool upgrade mkdocs\n\
         tool install --force httpie\n\
         tool install --force pre-commit>=3\n"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("uv tool install --force ruff (ruff==0.6.0)"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn uv_tools_reinstalls_tools_whose_pin_was_removed_or_extras_changed() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"ruff\", \"mkdocs[i18n]\", \"httpx\", \"black[d]\"]\n",
        &[],
        &[
            "ruff [required: ==0.6.0]",
            "mkdocs",
            "httpx [extras: cli]",
            "black [extras: d]",
        ],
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
        "tool list --show-version-specifiers --show-extras\n\
         tool install --force ruff\n\
         tool install --force mkdocs[i18n]\n\
         tool install --force httpx\n\
         tool upgrade black\n"
    );
}

#[cfg(unix)]
#[test]
fn uv_tools_compares_only_specifiers_when_uv_cannot_report_extras() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"mkdocs[i18n]\", \"ruff\"]\n",
        &[],
        &[],
        None,
        |_, bin| {
            make_executable(
                &bin.join("uv"),
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
                 if [ \"$4\" = --show-extras ]; then exit 2; fi\n\
                 if [ \"$2\" = list ]; then printf 'mkdocs v1.6.1\\n- mkdocs\\nruff v0.6.0 [required: ==0.6.0]\\n- ruff\\n'; fi\n",
            );
        },
    );
    assert!(output.status.success());
    assert_eq!(
        log,
        "tool list --show-version-specifiers --show-extras\n\
         tool list --show-version-specifiers\n\
         tool upgrade mkdocs\n\
         tool install --force ruff\n"
    );
}

#[cfg(unix)]
#[test]
fn uv_tools_keeps_upgrading_when_uv_cannot_report_specifiers() {
    let (output, log) = run_uv_tools_step(
        "[uv]\ntools = [\"ruff==0.6.0\"]\n",
        &[],
        &[],
        None,
        |_, bin| {
            make_executable(
                &bin.join("uv"),
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
                 if [ \"$3\" = --show-version-specifiers ]; then exit 2; fi\n\
                 if [ \"$2\" = list ]; then printf 'ruff v0.5.0\\n- ruff\\n'; fi\n",
            );
        },
    );
    assert!(output.status.success());
    assert_eq!(
        log,
        "tool list --show-version-specifiers --show-extras\n\
         tool list --show-version-specifiers\n\
         tool list\n\
         tool upgrade ruff\n"
    );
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
    assert_eq!(log, "tool list --show-version-specifiers --show-extras\n");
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
    assert_eq!(
        log,
        "tool list --show-version-specifiers --show-extras\ntool install black\n"
    );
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
    assert_eq!(
        log,
        "tool list --show-version-specifiers --show-extras\ntool install ruff\ntool install black\n"
    );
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
