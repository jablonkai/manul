use super::*;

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
fn init_honours_skip_for_its_sub_actions() {
    let (output, log) = run_chezmoi(
        "[chezmoi]\nrepo = \"user/dotfiles\"\n[xcode]\nversion = \"26.0\"\n",
        &[
            "--dry-run",
            "init",
            "--chezmoi-repo",
            CHEZMOI_REPO,
            "--skip",
            "xcode,chezmoi,sdk",
            "--only",
            "rust",
        ],
        true,
        false,
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(chezmoi_calls(&log).is_empty(), "{log}");
    assert!(!stdout.contains("$ chezmoi"), "{stdout}");
    assert!(!stdout.contains("xcodes"), "{stdout}");
    assert!(!stdout.contains("get.sdkman.io"), "{stdout}");
    for (label, id) in [
        ("chezmoi init", "chezmoi"),
        ("install/select Xcode", "xcode"),
        ("install SDKMAN", "sdk"),
    ] {
        assert!(
            stdout.contains(&format!("{label} — skipped (--skip {id})")),
            "{stdout}"
        );
    }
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
