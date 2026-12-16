use super::*;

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
    run_xcode_in_project(
        config_toml,
        args,
        with_xcodes,
        envs,
        project_xcode_version,
        true,
    )
}

/// Like [`run_xcode`], but `registered` controls whether the project is in
/// the registry.
#[cfg(unix)]
fn run_xcode_in_project(
    config_toml: &str,
    args: &[&str],
    with_xcodes: bool,
    envs: &[(&str, &str)],
    project_xcode_version: Option<&str>,
    registered: bool,
) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    // The fakes in ~/.local/bin are all `init` sees: `MANUL_INIT_SYSTEM_PATH`
    // drops the Homebrew paths it would add, so a host xcodes never runs.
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
    if registered {
        fs::write(
            config.join("projects"),
            format!("{}\n", project.canonicalize().unwrap().display()),
        )
        .unwrap();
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
        .env("MANUL_INIT_SYSTEM_PATH", "")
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
fn xcode_matches_installed_runtimes_by_normalized_version() {
    let (output, log) = run_xcode(
        "[xcode]\nversion = \"26.0\"\nruntimes = [\"iOS 18.0.0\", \"watchOS 11.0\"]\n",
        &["xcode"],
        true,
        &[
            (
                "FAKE_XCODES_INSTALLED",
                "26.0 (17A324) /Applications/Xcode-26.0.0.app\\n",
            ),
            (
                "FAKE_XCODES_RUNTIMES",
                "-- iOS --\\niOS 18.0 (Installed)\\n-- watchOS --\\nwatchOS 11.0.0 (Bundled with selected Xcode)\\n",
            ),
        ],
        None,
    );
    assert!(output.status.success());
    assert_eq!(log, "xcodes installed\nxcodes runtimes\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("already installed"), "{stdout}");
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
fn xcode_without_homebrew_previews_in_dry_run_and_fails_otherwise() {
    let config = tempfile::tempdir().unwrap();
    fs::write(config.path().join("config.toml"), XCODE_FULL).unwrap();
    let run = |args: &[&str]| {
        manul()
            .env("MANUL_CONFIG_DIR", config.path())
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&["--dry-run", "xcode"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("$ brew install xcodes"), "{stdout}");
    assert!(stdout.contains("$ xcodes install 26.0"), "{stdout}");

    let output = run(&["xcode"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("Homebrew unavailable"), "{stdout}");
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
fn unregistered_project_xcode_version_is_ignored() {
    // GitHub issue #201: only a registered project may choose the Xcode
    // version. `--dry-run` keeps the run from registering the project.
    let (output, log) = run_xcode_in_project(
        "[xcode]\nversion = \"26.0\"\n",
        &["--dry-run", "xcode"],
        true,
        &[],
        Some("16.4\n"),
        false,
    );
    assert!(output.status.success());
    assert_eq!(log, "xcodes installed\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("$ xcodes install 26.0"), "{stdout}");
    assert!(!stdout.contains("16.4"), "{stdout}");
    assert!(!stdout.contains(".xcode-version"), "{stdout}");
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
