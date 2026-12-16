use super::*;

#[cfg(unix)]
#[test]
fn claude_md_sync_reports_the_exit_status_of_a_silent_gh_failure() {
    // GitHub issue #414: the failure had an empty detail.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("gh"), "#!/bin/sh\nexit 4\n");
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "claude-md"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("gh api exited with exit status: 4"),
        "{stdout}"
    );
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
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
        .arg("--list")
        .output()
        .unwrap();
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
        "brew-autoremove",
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
#[test]
fn rejects_a_config_toml_that_is_not_a_regular_file() {
    let dangling = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(
        dangling.path().join("missing.toml"),
        dangling.path().join("config.toml"),
    )
    .unwrap();
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir(directory.path().join("config.toml")).unwrap();

    for config_dir in [dangling.path(), directory.path()] {
        let output = manul()
            .env("MANUL_CONFIG_DIR", config_dir)
            .arg("--list")
            .output()
            .unwrap();
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&config_dir.join("config.toml").display().to_string()),
            "{stderr}"
        );
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn rejects_unknown_steps() {
    let config = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", config.path())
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
        include_str!("../../config.example.toml"),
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

/// Ways a user config can be broken: unparsable TOML, valid TOML with a key
/// manul doesn't recognize, and unknown or duplicate step ids (issue #427).
/// Regression coverage for issue #118: recovery commands must keep working
/// against any of them.
const INVALID_CONFIGS: [&str; 4] = [
    "this is not valid toml [[[",
    "wat = [1, 2, 3]\n",
    "steps = [{ id = \"does-not-exist\", enabled = true }]\n",
    "steps = [{ id = \"rust\", enabled = true }, { id = \"rust\", enabled = false }]\n",
];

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
            "#!/bin/sh\n: > \"$MANUL_TEST_MARKER\"\n",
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
fn empty_manul_config_dir_is_treated_as_unset() {
    // A set-but-empty MANUL_CONFIG_DIR must not resolve config.toml against
    // the current directory; it falls back to $HOME/.config/manul instead.
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    fs::write(cwd.path().join("config.toml"), "not = [valid toml").unwrap();

    let output = manul()
        .current_dir(cwd.path())
        .env("HOME", home.path())
        .env("MANUL_CONFIG_DIR", "")
        .args(["config", "--path"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        home.path()
            .join(".config/manul/config.toml")
            .to_string_lossy()
    );

    let output = manul()
        .current_dir(cwd.path())
        .env("HOME", home.path())
        .env("MANUL_CONFIG_DIR", "")
        .arg("--list")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn relative_manul_config_dir_is_rejected() {
    let home = tempfile::tempdir().unwrap();
    let cwd = tempfile::tempdir().unwrap();
    fs::create_dir_all(cwd.path().join("cfg")).unwrap();
    for args in [&["config", "--path"][..], &["--dry-run"]] {
        let output = manul()
            .current_dir(cwd.path())
            .env("HOME", home.path())
            .env("MANUL_CONFIG_DIR", "cfg")
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?} should fail");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("MANUL_CONFIG_DIR") && stderr.contains("absolute"),
            "{args:?}: {stderr}"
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

#[cfg(unix)]
#[test]
fn config_rejects_unknown_arguments_without_opening_the_editor() {
    for args in [
        &["--pth"][..],
        &["--path", "extra"],
        &["--check", "extra"],
        &["edit"],
    ] {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        let config = dir.path().join("config");
        let marker = dir.path().join("editor-ran");
        fs::create_dir_all(&bin).unwrap();
        make_executable(
            &bin.join("fake-editor"),
            "#!/bin/sh\n: > \"$MANUL_TEST_MARKER\"\n",
        );

        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("EDITOR", bin.join("fake-editor"))
            .env("MANUL_TEST_MARKER", &marker)
            .arg("config")
            .args(args)
            .output()
            .unwrap();

        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("usage: manul config [--path | --check]")
        );
        assert!(!marker.exists(), "{args:?} opened the editor");
        assert!(!config.join("config.toml").exists());
    }
}

#[test]
fn brew_alias_selects_enabled_brew_steps_without_warning() {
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
        "Packages: install all configured Homebrew",
        "Homebrew: refresh metadata",
        "Homebrew: upgrade formulae",
        "Mac App Store: update configured apps",
        "Visual Studio Code: update configured extensions",
        "Whalebrew: update configured images",
    ] {
        assert!(stdout.contains(title), "missing {title}");
    }
    // Default-disabled steps stay off when selected only through the alias.
    for title in [
        "Homebrew: upgrade casks",
        "Homebrew: remove all cached downloads",
        "diagnostic checks",
    ] {
        assert!(!stdout.contains(title), "unexpected {title}");
    }
    assert!(!String::from_utf8_lossy(&output.stderr).contains("deprecated"));

    // Naming a disabled step individually still runs it.
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", "")
        .args(["--dry-run", "--only", "brew,brew-cleanup"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Homebrew: remove all cached downloads"));
    assert!(!stdout.contains("diagnostic checks"));
}

#[test]
fn brew_alias_skip_skips_every_brew_step() {
    let dir = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", "")
        .args([
            "--dry-run",
            "--only",
            "brew-install,brew-mas,rust",
            "--skip",
            "brew",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("Packages: install all configured Homebrew"));
    assert!(!stdout.contains("Mac App Store"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("deprecated"));
}

#[test]
fn dry_run_does_not_auto_register_project() {
    for (setting, expected) in [
        (
            "",
            Some("[dry-run] would ask whether to register project: "),
        ),
        (
            "auto_register = \"always\"\n",
            Some("[dry-run] would register project: "),
        ),
        ("auto_register = \"never\"\n", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join(".manul.conf"), "SKILL_GROUPS=()\n").unwrap();
        let config = dir.path().join("config");
        std::fs::create_dir(&config).unwrap();
        std::fs::write(config.join("config.toml"), setting).unwrap();
        let output = manul()
            .current_dir(&project)
            .env("MANUL_CONFIG_DIR", &config)
            .env("HOME", dir.path())
            .env("PATH", "")
            .args(["--dry-run", "--only", "rust"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{setting}: {stdout}");
        assert!(!config.join("projects").exists(), "{setting}");
        match expected {
            Some(message) => assert!(stdout.contains(message), "{setting}: {stdout}"),
            None => assert!(!stdout.contains("register"), "{setting}: {stdout}"),
        }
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
fn cleanup_step_fails_and_never_invokes_rm_when_home_is_unresolvable() {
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

    // GitHub issue #284: a missing HOME is a failure, not a skip.
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("rm -rf"),
        "no destructive command should ever be printed: {stdout}"
    );
    assert!(
        stdout.contains("✗ developer cache cleanup"),
        "expected the home-scoped cleanup to be recorded as failed: {stdout}"
    );
    assert!(!log.exists(), "rm must never be invoked: {stdout}");
}

#[test]
fn init_fails_when_home_is_unresolvable() {
    // GitHub issue #284: an explicitly requested `manul init` must not exit 0
    // having done nothing because HOME could not be resolved.
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    fs::create_dir_all(&config).unwrap();

    let output = manul()
        .current_dir(dir.path())
        .env_remove("HOME")
        .env("MANUL_CONFIG_DIR", &config)
        .args(["--dry-run", "init"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(stdout.contains("✗ init"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn config_refuses_a_dangling_config_toml_symlink() {
    // GitHub issue #355: the template must never be written through a
    // dangling `config.toml` symlink.
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let target = dir.path().join("some-new-file");
    fs::create_dir_all(&config).unwrap();
    std::os::unix::fs::symlink(&target, config.join("config.toml")).unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("EDITOR", "true")
        .env_remove("VISUAL")
        .arg("config")
        .output()
        .unwrap();

    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("is not a regular file"),
        "{output:?}"
    );
    assert!(fs::symlink_metadata(&target).is_err(), "target was created");
}

/// Runs `manul config --check` with an editor that must never start, and
/// asserts that neither the config directory nor the editor marker appeared
/// or changed. Returns the exit code, stdout and stderr.
#[cfg(unix)]
fn check_config(root: &std::path::Path) -> (Option<i32>, String, String) {
    let list = |dir: &std::path::Path| -> Vec<_> {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().path())
            .map(|p| (fs::read(&p).ok(), p))
            .collect();
        entries.sort();
        entries
    };
    let editor = root.join("fake-editor");
    let marker = root.join("editor-ran");
    make_executable(&editor, "#!/bin/sh\n: > \"$MANUL_TEST_MARKER\"\n");
    let config = root.join("config");
    let before = (config.exists(), list(&config));
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("VISUAL", &editor)
        .env("MANUL_TEST_MARKER", &marker)
        .args(["config", "--check"])
        .output()
        .unwrap();
    assert_eq!((config.exists(), list(&config)), before);
    assert!(!marker.exists(), "editor was opened");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[cfg(unix)]
#[test]
fn config_check_accepts_defaults_and_valid_projects_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let (code, stdout, stderr) = check_config(dir.path());
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.contains("config ok (0 registered"), "{stdout}");

    let config = dir.path().join("config");
    let project = dir.path().join("project");
    let gone = dir.path().join("gone");
    fs::create_dir(&config).unwrap();
    fs::create_dir(&project).unwrap();
    fs::write(project.join(".manul.conf"), "SKILL_GROUPS=(web)\n").unwrap();
    fs::write(
        config.join("config.toml"),
        "enabled_groups = [\"web\"]\n[skill_groups]\nweb = [\"o/r|skills/a\"]\n",
    )
    .unwrap();
    fs::write(
        config.join("projects"),
        format!("{}\n{}\n", project.display(), gone.display()),
    )
    .unwrap();
    let (code, stdout, stderr) = check_config(dir.path());
    assert_eq!(code, Some(0), "{stderr}");
    assert!(stdout.contains("config ok (1 registered"), "{stdout}");
    assert!(
        stderr.contains(&format!("warning: {}: missing directory", gone.display())),
        "{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn config_check_fails_on_an_invalid_user_config() {
    for invalid in INVALID_CONFIGS {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("config")).unwrap();
        fs::write(dir.path().join("config/config.toml"), invalid).unwrap();
        let (code, stdout, stderr) = check_config(dir.path());
        assert_eq!(code, Some(1), "{invalid}: {stderr}");
        assert!(stderr.starts_with("error: "), "{invalid}: {stderr}");
        assert!(stdout.is_empty(), "{invalid}: {stdout}");
    }
}

#[cfg(unix)]
#[test]
fn config_check_reports_every_skill_and_project_problem() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let pwned = dir.path().join("pwned");
    fs::create_dir(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "enabled_groups = [\"typo\"]\nextra_skills = [\"o/r|skills/a\", \"x/y|tools/a\"]\n",
    )
    .unwrap();
    let mut registry = String::new();
    for (name, conf) in [
        ("exec", Some(format!("$(: > {})\n", pwned.display()))),
        (
            "refs",
            Some("SKILL_GROUPS=(bogus)\nEXTRA_SKILLS=(nope)\nTARGETS=(amp)\n".into()),
        ),
        ("escape", Some("TARGETS=(\u{1b})\n".into())),
        ("without", None),
    ] {
        let project = dir.path().join(name);
        fs::create_dir(&project).unwrap();
        if let Some(conf) = conf {
            fs::write(project.join(".manul.conf"), conf).unwrap();
        }
        registry += &format!("{}\n", project.display());
    }
    fs::write(config.join("projects"), registry).unwrap();

    let (code, stdout, stderr) = check_config(dir.path());
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    for expected in [
        "error: unknown skill group: typo",
        "error: conflicting skill entries for 'a'",
        "exec/.manul.conf: line 1 is not a literal",
        "refs/.manul.conf: unknown skill group: bogus",
        "refs/.manul.conf: skipping malformed skill entry: nope",
        "refs/.manul.conf: unsupported project skill target: amp",
        "escape/.manul.conf: line 1: unsafe character",
        "without/.manul.conf: ",
    ] {
        assert!(stderr.contains(expected), "missing {expected}: {stderr}");
    }
    assert!(!stderr.contains('\u{1b}'), "{stderr:?}");
    assert!(!pwned.exists(), ".manul.conf was executed");
}
