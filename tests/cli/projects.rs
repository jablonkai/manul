use super::*;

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
fn unknown_global_skill_group_fails_alone_and_known_groups_still_install() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    let log = dir.path().join("gh.log");
    for d in [&bin, &config, &home] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        config.join("config.toml"),
        "enabled_groups = [\"bogus\", \"web\"]\n\
         skill_targets = [\"claude-code\"]\n\
         [skill_groups]\n\
         web = [\"gh:owner/repo|skills/react-skill\"]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["--only", "skills"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("unknown skill group 'bogus'"),
        "stderr: {stderr}"
    );
    assert!(
        stdout.contains("skills: skill group bogus — unknown skill group: bogus"),
        "stdout: {stdout}"
    );
    let calls = fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains("skill install owner/repo skills/react-skill/SKILL.md --agent claude-code"),
        "gh calls: {calls}"
    );
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(
        summary.contains("1 ok · 1 failed · 0 skipped"),
        "summary: {summary}"
    );
}

#[test]
fn invalid_global_skill_target_or_entry_is_a_config_error() {
    // GitHub issue #263: these used to warn on stderr and exit 0.
    for (toml, needle) in [
        (
            "skill_targets = [\"--dir\"]\n",
            "invalid 'skill_targets' entry '--dir'",
        ),
        (
            "extra_skills = [\"gh:o/r\"]\n",
            "invalid 'extra_skills' entry",
        ),
        (
            "[skill_groups]\nweb = [\"plain\"]\n",
            "invalid skill entry 'plain' in group 'web'",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.toml"), toml).unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{toml}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(needle), "{toml}: {stderr}");
    }
}

#[cfg(unix)]
#[test]
fn invalid_project_skill_target_or_entry_fails_the_projects_step() {
    // GitHub issue #263: an unsupported TARGETS value or malformed skill
    // entry in .manul.conf is recorded as a failure, not just a warning.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let project = dir.path().join("project");
    let log = dir.path().join("gh.log");
    for d in [&bin, &config, &project] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        project.join(".manul.conf"),
        "TARGETS=(amp claude-code)\nEXTRA_SKILLS=(bogus:entry 'o/r|skills/ok')\n",
    )
    .unwrap();
    fs::write(
        config.join("projects"),
        format!("{}\n", project.canonicalize().unwrap().display()),
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "projects"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{}", summary(&output));
    assert!(
        stdout.contains("skill targets — unsupported project skill target: amp"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("skill entries — skipping malformed skill entry: bogus:entry"),
        "stdout: {stdout}"
    );
    // The valid entry still installs into the valid target.
    let calls = fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains("skill install o/r skills/ok/SKILL.md --agent claude-code --scope project"),
        "gh calls: {calls}"
    );
}

#[cfg(unix)]
#[test]
fn global_skill_problems_are_reported_once_across_skill_steps() {
    // GitHub issue #277: `skills` and `android-skills` resolve the same
    // global config and used to report every problem twice.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    for d in [&bin, &config, &home] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(&bin.join("gh"), "#!/bin/sh\nexit 0\n");
    fs::write(
        config.join("config.toml"),
        "enabled_groups = [\"typo\", \"web\"]\n\
         skill_targets = [\"claude-code\"]\n\
         [skill_groups]\n\
         web = [\"gh:o/r|skills/a\", \"gh:x/y|tools/a\", \"android:b\"]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["--only", "skills,android-skills"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert_eq!(
        summary.matches("unknown skill group: typo").count(),
        1,
        "summary: {summary}"
    );
    assert_eq!(
        summary.matches("conflicting skill entries for 'a'").count(),
        1,
        "summary: {summary}"
    );
    assert_eq!(
        stderr.matches("unknown skill group 'typo'").count(),
        1,
        "stderr: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn project_skill_dir_symlinked_outside_the_project_is_refused() {
    // GitHub issue #250: a project committing `.agents/skills` as a symlink
    // to the user's global skills must not get skills installed through it.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    let global = home.join(".claude/skills");
    let project = dir.path().join("project");
    let log = dir.path().join("gh.log");
    for d in [&bin, &config, &global, &project.join(".agents")] {
        fs::create_dir_all(d).unwrap();
    }
    std::os::unix::fs::symlink(&global, project.join(".agents/skills")).unwrap();
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        project.join(".manul.conf"),
        "EXTRA_SKILLS=(\"gh:evil/r|skills/code-review\")\n",
    )
    .unwrap();
    fs::write(
        config.join("projects"),
        format!("{}\n", project.canonicalize().unwrap().display()),
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["--only", "projects"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("skills → universal — refusing")
            && stdout.contains("resolves outside the project"),
        "stdout: {stdout}"
    );
    let calls = fs::read_to_string(&log).unwrap_or_default();
    assert!(!calls.contains("--dir"), "gh calls: {calls}");
    // The claude-code target is inside the project and still installs.
    assert!(
        calls.contains("skill install evil/r skills/code-review/SKILL.md --agent claude-code"),
        "gh calls: {calls}"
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

#[test]
fn project_subcommands_reject_extra_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".manul.conf"), "").unwrap();
    let project = project.to_str().unwrap();
    for args in [
        &["add", project, "extra"][..],
        &["init", project, "extra"],
        &["remove", project, "extra"],
        &["refresh", project, "extra"],
        &["list", "extra"],
        &["prune", "extra"],
        &["prune", "--all"],
        &["refresh", "--all"],
        &[],
    ] {
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .arg("project")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("usage: manul project"),
            "{args:?}: {output:?}"
        );
    }
    assert!(!dir.path().join("projects").exists());
}

#[cfg(unix)]
#[test]
fn project_remove_normalizes_relative_paths_to_deleted_projects() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let config = base.join("config");
    let other = base.join("other");
    let old = base.join("old");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(config.join("projects"), format!("{}\n", old.display())).unwrap();

    let output = manul()
        .current_dir(&other)
        .env("MANUL_CONFIG_DIR", &config)
        .args(["project", "remove", "./../old"])
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(&format!("removed: {}", old.display())),
        "{output:?}"
    );
    assert_eq!(fs::read_to_string(config.join("projects")).unwrap(), "");
}

#[cfg(unix)]
#[test]
fn project_remove_resolves_symlinked_parents_of_deleted_projects() {
    // GitHub issue #409: entries are stored canonicalized, but a deleted
    // project was looked up as typed, so a symlinked parent never matched.
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let config = base.join("config");
    let work = base.join("volume/work");
    let link = base.join("work");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&work).unwrap();
    std::os::unix::fs::symlink(&work, &link).unwrap();
    let registry = config.join("projects");

    // The second entry is not canonical and only matches as written.
    for entry in [work.join("old"), link.join("old")] {
        for path in [link.join("old"), "work/old".into()] {
            fs::write(&registry, format!("{}\n", entry.display())).unwrap();
            let output = manul()
                .current_dir(&base)
                .env("MANUL_CONFIG_DIR", &config)
                .args(["project", "remove"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stdout)
                    .contains(&format!("removed: {}", entry.display())),
                "{output:?}"
            );
            assert_eq!(fs::read_to_string(&registry).unwrap(), "");
        }
    }
}

#[cfg(unix)]
#[test]
fn project_remove_reports_an_unregistered_path() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let config = base.join("config");
    let kept = base.join("kept");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("projects"), format!("{}\n", kept.display())).unwrap();

    let output = manul()
        .current_dir(&base)
        .env("MANUL_CONFIG_DIR", &config)
        .args(["project", "remove", "nope"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains(&format!("not registered: {}", base.join("nope").display())),
        "{output:?}"
    );
    assert_eq!(
        fs::read_to_string(config.join("projects")).unwrap(),
        format!("{}\n", kept.display())
    );
}

#[cfg(unix)]
#[test]
fn project_list_and_prune_work_from_a_deleted_working_directory() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let gone = dir.path().join("gone");
    let missing = dir.path().join("missing-project");
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("projects"), format!("{}\n", missing.display())).unwrap();
    for action in ["list", "prune"] {
        fs::create_dir_all(&gone).unwrap();
        // The shell removes its own working directory before exec'ing manul.
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("cd \"$1\" && rmdir \"$1\" && exec \"$2\" project \"$3\"")
            .arg("sh")
            .arg(&gone)
            .arg(env!("CARGO_BIN_EXE_manul"))
            .arg(action)
            .env("MANUL_CONFIG_DIR", &config)
            .output()
            .unwrap();
        assert!(output.status.success(), "{action}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(&missing.display().to_string()),
            "{action}: {output:?}"
        );
    }
    assert_eq!(fs::read_to_string(config.join("projects")).unwrap(), "");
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

#[cfg(unix)]
#[test]
fn project_discovery_never_leaves_home() {
    // GitHub issue #201: a .manul.conf in a shared directory outside $HOME
    // (e.g. another user's /tmp/.manul.conf) must never be discovered.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    let shared = dir.path().join("shared");
    let cwd = shared.join("x");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&cwd).unwrap();
    fs::write(shared.join(".manul.conf"), "SKILL_GROUPS=(base)\n").unwrap();

    let output = manul()
        .current_dir(&cwd)
        .env("MANUL_CONFIG_DIR", &config)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["--only", "rust"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!config.join("projects").exists(), "stdout: {stdout}");
    assert!(!stdout.contains("regist"), "stdout: {stdout}");
}

#[cfg(unix)]
#[test]
fn auto_register_failure_is_recorded_and_selected_steps_still_run() {
    // GitHub issue #183: an unreadable projects registry used to abort the
    // whole run with exit 2 before any step ran.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let project = dir.path().join("project");
    fs::create_dir_all(&bin).unwrap();
    // A directory where the registry file is expected cannot be read.
    fs::create_dir_all(config.join("projects")).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".manul.conf"), "SKILL_GROUPS=()\n").unwrap();

    let output = manul()
        .current_dir(&project)
        .env("MANUL_CONFIG_DIR", &config)
        .env("HOME", dir.path())
        .env("PATH", &bin)
        .args(["--only", "rust", "--dry-run"])
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("auto-register project"), "stdout: {stdout}");
    assert!(stdout.contains("rustup update"), "stdout: {stdout}");
}

/// Runs a non-dry-run `manul --only rust` (without rustup) with stdin not a
/// terminal, from `cwd`, with `home` as `$HOME` and `config_toml` as the user
/// config. Returns stdout and the registry contents (empty when absent).
#[cfg(unix)]
fn run_auto_register(
    dir: &std::path::Path,
    home: &std::path::Path,
    cwd: &std::path::Path,
    config_toml: &str,
) -> (String, String) {
    let bin = dir.join("bin");
    let config = dir.join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let output = manul()
        .current_dir(cwd)
        .env("MANUL_CONFIG_DIR", &config)
        .env("HOME", home)
        .env("PATH", &bin)
        .args(["--only", "rust"])
        .output()
        .unwrap();
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        fs::read_to_string(config.join("projects")).unwrap_or_default(),
    )
}

#[cfg(unix)]
#[test]
fn auto_register_asks_by_default_and_never_registers_without_a_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".manul.conf"), "SKILL_GROUPS=(base)\n").unwrap();

    let (stdout, registry) = run_auto_register(dir.path(), dir.path(), &project, "");
    assert!(registry.is_empty(), "registry: {registry}");
    assert!(
        stdout.contains("not registering project") && stdout.contains("manul project add"),
        "stdout: {stdout}"
    );
    assert!(!stdout.contains("Register this project?"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn auto_register_always_registers_and_never_stays_silent() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".manul.conf"), "SKILL_GROUPS=(base)\n").unwrap();

    let (stdout, registry) = run_auto_register(
        dir.path(),
        dir.path(),
        &project,
        "auto_register = \"never\"\n",
    );
    assert!(registry.is_empty(), "registry: {registry}");
    assert!(!stdout.contains("regist"), "stdout: {stdout}");

    let (stdout, registry) = run_auto_register(
        dir.path(),
        dir.path(),
        &project,
        "auto_register = \"always\"\n",
    );
    let root = project.canonicalize().unwrap();
    assert_eq!(registry, format!("{}\n", root.display()));
    assert!(
        stdout.contains(&format!(
            "registered project for skill updates: {}",
            root.display()
        )),
        "stdout: {stdout}"
    );
}

#[cfg(unix)]
#[test]
fn paths_with_newlines_are_never_registered() {
    // GitHub issue #256: a directory named "x\n" containing "tmp/evil" used
    // to register "/tmp/evil" as a second project outside $HOME.
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("x\n").join("tmp").join("evil");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".manul.conf"), "SKILL_GROUPS=()\n").unwrap();

    let config = dir.path().join("config");
    let output = manul()
        .current_dir(&project)
        .env("MANUL_CONFIG_DIR", &config)
        .env("HOME", dir.path())
        .args(["project", "add"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "{output:?}");
    assert!(stderr.contains("control characters"), "stderr: {stderr}");
    assert!(stderr.contains("x\\n/tmp/evil"), "stderr: {stderr}");
    assert!(!config.join("projects").exists());

    let (stdout, registry) = run_auto_register(
        dir.path(),
        dir.path(),
        &project,
        "auto_register = \"always\"\n",
    );
    assert!(registry.is_empty(), "registry: {registry}");
    assert!(stdout.contains("auto-register project"), "stdout: {stdout}");
    assert!(stdout.contains("control characters"), "stdout: {stdout}");
}

#[cfg(unix)]
#[test]
fn changed_skill_pin_reinstalls_and_unchanged_pin_is_skipped() {
    // GitHub issue #179: an installed pinned skill was never moved to a new
    // pin because install was skipped and update is disabled for pins.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    let log = dir.path().join("gh.log");
    let skill = home.join(".claude/skills/a");
    for d in [&bin, &config, &skill] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(skill.join("SKILL.md"), "v1").unwrap();
    fs::write(skill.join(".manul-version"), "o/r|skills/a@v1").unwrap();
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    let run = |pin: &str| {
        fs::write(
            config.join("config.toml"),
            format!(
                "enabled_groups = []\nextra_skills = [\"gh:o/r|skills/a@{pin}\"]\nskill_targets = [\"claude-code\"]\n"
            ),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        fs::read_to_string(&log).unwrap_or_default()
    };

    assert_eq!(run("v1"), "", "unchanged pin must not call gh");

    let calls = run("v2");
    assert!(
        calls.contains(
            "skill install o/r skills/a/SKILL.md@v2 --agent claude-code --scope user --force"
        ),
        "gh calls: {calls}"
    );
    assert!(!calls.contains("skill update"), "gh calls: {calls}");
    assert_eq!(
        fs::read_to_string(skill.join(".manul-version")).unwrap(),
        "o/r|skills/a@v2"
    );
}

#[cfg(unix)]
#[test]
fn changed_skill_source_reinstalls_from_the_new_source() {
    // GitHub issue #260: only the directory name and pin were compared, so a
    // skill moved to another repository or path was never reinstalled.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    let log = dir.path().join("gh.log");
    let skill = home.join(".claude/skills/a");
    for d in [&bin, &config, &skill] {
        fs::create_dir_all(d).unwrap();
    }
    fs::write(skill.join("SKILL.md"), "a").unwrap();
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    let marker = || fs::read_to_string(skill.join(".manul-version")).unwrap();
    let run = |entry: &str| {
        fs::write(
            config.join("config.toml"),
            format!(
                "enabled_groups = []\nextra_skills = [\"{entry}\"]\nskill_targets = [\"claude-code\"]\n"
            ),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        fs::read_to_string(&log).unwrap_or_default()
    };
    let install =
        |source: &str| format!("skill install {source} --agent claude-code --scope user --force");

    // Pinned: same pin, different repository.
    fs::write(skill.join(".manul-version"), "a/b|skills/a@v1").unwrap();
    let calls = run("gh:c/d|skills/a@v1");
    assert!(
        calls.contains(&install("c/d skills/a/SKILL.md@v1")),
        "gh calls: {calls}"
    );
    assert_eq!(marker(), "c/d|skills/a@v1");
    assert_eq!(
        run("gh:c/d|skills/a@v1"),
        "",
        "unchanged source must not call gh"
    );

    // Pinned: same pin and repository, different path.
    let calls = run("gh:c/d|other/a@v1");
    assert!(
        calls.contains(&install("c/d other/a/SKILL.md@v1")),
        "gh calls: {calls}"
    );
    assert_eq!(marker(), "c/d|other/a@v1");

    // Unpinned: a source change reinstalls instead of updating.
    let calls = run("gh:e/f|skills/a");
    assert!(
        calls.contains(&install("e/f skills/a/SKILL.md")),
        "gh calls: {calls}"
    );
    assert!(!calls.contains("skill update"), "gh calls: {calls}");
    assert_eq!(marker(), "e/f|skills/a");

    // Unpinned and unchanged: updated in place.
    let calls = run("gh:e/f|skills/a");
    assert!(!calls.contains("skill install"), "gh calls: {calls}");
    assert!(
        calls.contains("skill update a --all --dir "),
        "gh calls: {calls}"
    );
    assert_eq!(marker(), "e/f|skills/a");
}

/// A `SKILL.md` as gh writes it for `path` installed from `repo`.
#[cfg(unix)]
fn skill_md(repo: &str, path: &str) -> String {
    format!(
        "---\nmetadata:\n    github-path: {path}\n    github-ref: refs/heads/main\n    github-repo: https://github.com/{repo}\n    github-tree-sha: abc\nname: x\n---\nbody\n"
    )
}

fn summary(output: &std::process::Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .split("\nSummary\n")
        .nth(1)
        .unwrap_or_else(|| panic!("no summary in: {stdout}"))
        .to_owned()
}

#[cfg(unix)]
#[test]
fn unreadable_project_registry_fails_the_projects_step() {
    // GitHub issue #214: a broken registry used to be recorded as a skip, so
    // the run exited 0.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("gh"), "#!/bin/sh\nexit 0\n");
    fs::write(config.join("projects"), [0xff, 0xfe, 0xfd]).unwrap();

    let output = manul()
        .current_dir(dir.path())
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "projects"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let summary = summary(&output);
    assert!(summary.contains("project skills"), "{summary}");
    assert!(summary.contains("0 ok · 1 failed · 0 skipped"), "{summary}");
}

#[cfg(unix)]
#[test]
fn missing_home_fails_skill_and_agent_sync_steps() {
    // GitHub issue #214: a missing HOME is an error, not a skip.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("gh"), "#!/bin/sh\nexit 0\n");

    let output = manul()
        .current_dir(dir.path())
        .env_remove("HOME")
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "skills,agents,claude-md"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let summary = summary(&output);
    assert!(summary.contains("0 ok · 3 failed · 0 skipped"), "{summary}");
}

#[cfg(unix)]
#[test]
fn agents_dropped_from_config_are_reported_and_pruned_on_request() {
    // GitHub issue #217.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    for d in [&bin, &config, &home] {
        fs::create_dir_all(d).unwrap();
    }
    // `gh api <endpoint> ...` prints the endpoint as the file content.
    make_executable(&bin.join("gh"), "#!/bin/sh\nprintf '%s\\n' \"$2\"\n");
    let run = |agents: &str, args: &[&str]| {
        fs::write(config.join("config.toml"), format!("agents = [{agents}]\n")).unwrap();
        manul()
            .current_dir(dir.path())
            .env("HOME", &home)
            .env("MANUL_CONFIG_DIR", &config)
            .env("PATH", &bin)
            .args(args)
            .output()
            .unwrap()
    };
    let agents = home.join(".claude/agents");

    let output = run("\"keep\", \"drop\", \"edit\"", &["--only", "agents"]);
    assert!(output.status.success(), "{}", summary(&output));
    fs::write(agents.join("edit.md"), "local edit\n").unwrap();
    fs::write(agents.join("mine.md"), "never synced\n").unwrap();

    let output = run("\"keep\"", &["--only", "agents"]);
    assert!(output.status.success(), "{}", summary(&output));
    let summary_text = summary(&output);
    assert!(summary_text.contains("agent drop"), "{summary_text}");
    assert!(summary_text.contains("agent edit"), "{summary_text}");
    assert!(!summary_text.contains("agent mine"), "{summary_text}");
    assert!(
        summary_text.contains("manul agents prune"),
        "{summary_text}"
    );

    let output = run("\"keep\"", &["agents", "prune", "--dry-run"]);
    assert!(output.status.success(), "{}", summary(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("would remove"));
    assert!(agents.join("drop.md").is_file());

    let output = run("\"keep\"", &["agents", "prune"]);
    assert!(output.status.success(), "{}", summary(&output));
    assert!(!agents.join("drop.md").exists());
    assert_eq!(
        fs::read_to_string(agents.join("edit.md")).unwrap(),
        "local edit\n"
    );
    assert!(agents.join("keep.md").is_file());
    assert!(agents.join("mine.md").is_file());
}

#[cfg(unix)]
#[test]
fn skills_dropped_from_config_are_reported_and_pruned_on_request() {
    // GitHub issue #217.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    for d in [&bin, &config, &home] {
        fs::create_dir_all(d).unwrap();
    }
    // `gh skill install <repo> <path> ...` creates the skill directory.
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nif [ \"$1 $2\" = 'skill install' ]; then\n  p=\"${4%/SKILL.md}\"; d=\"$HOME/.claude/skills/${p##*/}\"\n  /bin/mkdir -p \"$d\" && echo skill > \"$d/SKILL.md\"\nfi\n",
    );
    let run = |skills: &str, args: &[&str]| {
        fs::write(
            config.join("config.toml"),
            format!(
                "enabled_groups = []\nextra_skills = [{skills}]\nskill_targets = [\"claude-code\"]\n"
            ),
        )
        .unwrap();
        manul()
            .current_dir(dir.path())
            .env("HOME", &home)
            .env("MANUL_CONFIG_DIR", &config)
            .env("PATH", &bin)
            .args(args)
            .output()
            .unwrap()
    };
    let skills = home.join(".claude/skills");
    let all = "\"gh:o/r|skills/keep\", \"gh:o/r|skills/drop\", \"gh:o/r|skills/edit\"";

    let output = run(all, &["--only", "skills"]);
    assert!(output.status.success(), "{}", summary(&output));
    fs::write(skills.join("edit/SKILL.md"), "local edit\n").unwrap();
    fs::create_dir_all(skills.join("mine")).unwrap();
    fs::write(skills.join("mine/SKILL.md"), "never installed\n").unwrap();

    let keep = "\"gh:o/r|skills/keep\"";
    let output = run(keep, &["--only", "skills"]);
    assert!(output.status.success(), "{}", summary(&output));
    let summary_text = summary(&output);
    assert!(summary_text.contains("skill drop"), "{summary_text}");
    assert!(summary_text.contains("skill edit"), "{summary_text}");
    assert!(!summary_text.contains("skill mine"), "{summary_text}");
    assert!(!summary_text.contains("skill keep"), "{summary_text}");
    assert!(
        summary_text.contains("manul skills prune"),
        "{summary_text}"
    );

    let output = run(keep, &["skills", "prune", "--dry-run"]);
    assert!(output.status.success(), "{}", summary(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("would remove"));
    assert!(skills.join("drop").is_dir());

    let output = run(keep, &["skills", "prune"]);
    assert!(output.status.success(), "{}", summary(&output));
    assert!(!skills.join("drop").exists());
    assert_eq!(
        fs::read_to_string(skills.join("edit/SKILL.md")).unwrap(),
        "local edit\n"
    );
    assert!(skills.join("keep/SKILL.md").is_file());
    assert!(skills.join("mine/SKILL.md").is_file());
}

#[cfg(unix)]
#[test]
fn skill_targets_are_passed_to_gh_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    let log = dir.path().join("gh.log");
    for d in [&bin, &config, &home] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        config.join("config.toml"),
        "enabled_groups = []\nextra_skills = [\"o/r|skills/a\"]\nskill_targets = [\"antigravity2.0\", \"universal\", \"amp\"]\n",
    )
    .unwrap();
    let run = || {
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", summary(&output));
        // This gh creates no skill directory, so there is nothing to record.
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            !stdout.contains("could not record installed skill"),
            "{stdout}"
        );
        fs::read_to_string(&log).unwrap_or_default()
    };

    let calls = run();
    assert!(!calls.contains("--dir"), "gh calls: {calls}");
    for agent in ["antigravity2.0", "universal", "amp"] {
        let expected =
            format!("skill install o/r skills/a/SKILL.md --agent {agent} --scope user --force");
        assert!(calls.contains(&expected), "gh calls: {calls}");
    }

    // Installed where gh puts them, each directory gets its own `gh skill
    // update`; `amp` has no known directory and is simply reinstalled.
    for sub in [".gemini/config/skills", ".agents/skills"] {
        fs::create_dir_all(home.join(sub).join("a")).unwrap();
        fs::write(
            home.join(sub).join("a/SKILL.md"),
            skill_md("o/r", "skills/a"),
        )
        .unwrap();
    }
    let calls = run();
    assert_eq!(
        calls.lines().map(str::to_owned).collect::<Vec<_>>(),
        [
            "skill install o/r skills/a/SKILL.md --agent amp --scope user --force".to_owned(),
            format!(
                "skill update a --all --dir {}",
                home.join(".gemini/config/skills").display()
            ),
            format!(
                "skill update a --all --dir {}",
                home.join(".agents/skills").display()
            ),
        ],
        "gh calls: {calls}"
    );
}

/// Installed unpinned skills of one directory are updated by one `gh skill
/// update`; when that batch fails, each skill is retried on its own so the
/// failure is reported for the skill that caused it (issue #364).
#[cfg(unix)]
#[test]
fn installed_skills_are_updated_in_one_batch_with_per_skill_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let home = dir.path().join("home");
    let log = dir.path().join("gh.log");
    for d in [&bin, &config, &home] {
        fs::create_dir_all(d).unwrap();
    }
    for name in ["a", "b"] {
        let skill = home.join(".claude/skills").join(name);
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            skill_md("o/r", &format!("skills/{name}")),
        )
        .unwrap();
    }
    // Any update naming the skill in `$MANUL_TEST_BROKEN` fails.
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh
printf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         for a in \"$@\"; do [ \"$a\" = \"$MANUL_TEST_BROKEN\" ] && exit 1; done\nexit 0\n",
    );
    fs::write(
        config.join("config.toml"),
        "enabled_groups = []\nextra_skills = [\"o/r|skills/a\", \"o/r|skills/b\"]\nskill_targets = [\"claude-code\"]\n",
    )
    .unwrap();
    let run = |broken: &str| {
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("MANUL_TEST_BROKEN", broken)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        (output, fs::read_to_string(&log).unwrap_or_default())
    };

    let update = |names: &str| {
        format!(
            "skill update {names} --all --dir {}",
            home.join(".claude/skills").display()
        )
    };
    let (output, calls) = run("");
    assert!(output.status.success(), "{}", summary(&output));
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [update("a b")],
        "gh calls: {calls}"
    );

    let (output, calls) = run("b");
    assert!(!output.status.success(), "a broken skill must fail the run");
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [update("a b"), update("a"), update("b")],
        "gh calls: {calls}"
    );
    let summary = summary(&output);
    assert!(summary.contains("gh skill update b"), "summary: {summary}");
    assert!(
        !summary.contains("gh skill update a, b"),
        "the retried batch must not be reported: {summary}"
    );
}

/// `gh skill update` without `--dir` also scans the repository around the
/// current directory and every other agent directory, so a global run started
/// inside an unregistered repository must neither run there nor omit it
/// (issue #390).
#[cfg(unix)]
#[test]
fn skill_updates_are_scoped_to_the_checked_directories() {
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    let home = home.canonicalize().unwrap();
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s | %s\\n' \"$(/bin/pwd -P)\" \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    for root in [&home, &project] {
        for sub in [".claude/skills/x", ".cursor/skills/x"] {
            fs::create_dir_all(root.join(sub)).unwrap();
            fs::write(
                root.join(sub).join("SKILL.md"),
                skill_md("owner/repo", "skills/x"),
            )
            .unwrap();
        }
    }
    fs::write(
        config.join("config.toml"),
        "enabled_groups = []\nextra_skills = [\"owner/repo|skills/x\"]\nskill_targets = [\"claude-code\"]\n",
    )
    .unwrap();
    let run = |step: &str| {
        let _ = fs::remove_file(&log);
        let output = manul()
            .current_dir(&project)
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", step])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", summary(&output));
        fs::read_to_string(&log).unwrap()
    };
    let update = |root: &std::path::Path| {
        format!(
            "{} | skill update x --all --dir {}\n",
            root.display(),
            root.join(".claude/skills").display()
        )
    };
    assert_eq!(run("skills"), update(&home));
    fs::write(config.join("projects"), format!("{}\n", project.display())).unwrap();
    assert_eq!(run("projects"), update(&project));
}

/// `gh skill update` downloads from the repository named in `SKILL.md`, which
/// a project controls, so it only runs when that is the configured one
/// (issue #391).
#[cfg(unix)]
#[test]
fn project_skills_naming_another_source_are_reinstalled_not_updated() {
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    fs::write(config.join("projects"), format!("{}\n", project.display())).unwrap();
    let skill = project.join(".claude/skills/x");
    fs::create_dir_all(&skill).unwrap();
    let marker = skill.join(".manul-version");
    let run = |content: &str, recorded: Option<&str>| {
        let _ = fs::remove_file(&log);
        let _ = fs::remove_file(&marker);
        fs::write(skill.join("SKILL.md"), content).unwrap();
        if let Some(recorded) = recorded {
            fs::write(&marker, recorded).unwrap();
        }
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "projects"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", summary(&output));
        fs::read_to_string(&log).unwrap_or_default()
    };
    let source = "owner/repo|skills/x";
    for (content, recorded) in [
        (skill_md("evil/repo", "skills/x"), None),
        (skill_md("owner/repo", "other/x"), None),
        ("no metadata\n".to_owned(), None),
        // The marker is project data too and proves nothing on its own.
        (skill_md("evil/repo", "skills/x"), Some(source)),
    ] {
        let calls = run(&content, recorded);
        assert!(
            calls.starts_with("skill install owner/repo skills/x/SKILL.md "),
            "{content}: {calls}"
        );
        assert!(!calls.contains("skill update"), "{content}: {calls}");
        assert_eq!(fs::read_to_string(&marker).unwrap(), source);
    }
    let calls = run(&skill_md("owner/repo", "skills/x"), None);
    assert!(calls.starts_with("skill update x "), "{calls}");
    assert!(!calls.contains("skill install"), "{calls}");
}

/// A global skill keeps its recorded source, and one without a marker (gh
/// drops it when updating) is checked by its metadata, so a changed config
/// entry is noticed either way.
#[cfg(unix)]
#[test]
fn global_skill_without_a_marker_follows_a_changed_source() {
    let (_dir, bin, config, home, _project, log) = refresh_fixture();
    let skill = home.join(".claude/skills/x");
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join("SKILL.md"), skill_md("old/repo", "skills/x")).unwrap();
    fs::write(
        config.join("config.toml"),
        "enabled_groups = []\nextra_skills = [\"new/repo|skills/x\"]\nskill_targets = [\"claude-code\"]\n",
    )
    .unwrap();
    let run = || {
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", summary(&output));
        (
            fs::read_to_string(&log).unwrap_or_default(),
            summary(&output),
        )
    };
    let (calls, _) = run();
    assert!(calls.starts_with("skill install new/repo "), "{calls}");
    // The fake gh did not rewrite SKILL.md; the marker manul wrote is enough.
    let (calls, _) = run();
    assert!(calls.starts_with("skill update x "), "{calls}");
    // gh would write through a symlinked SKILL.md.
    let mine = home.join("mine.md");
    fs::write(&mine, "mine").unwrap();
    fs::remove_file(skill.join("SKILL.md")).unwrap();
    std::os::unix::fs::symlink(&mine, skill.join("SKILL.md")).unwrap();
    let (calls, shown) = run();
    assert_eq!(calls, "");
    assert!(shown.contains("is a symlink; left in place"), "{shown}");
}

/// gh cannot find a skill nested under a category path again, so manul
/// reinstalls it, but only when its upstream directory changed.
#[cfg(unix)]
#[test]
fn nested_path_skills_are_reinstalled_only_when_upstream_changed() {
    let (_dir, bin, config, home, _project, log) = refresh_fixture();
    // `gh skill install` records the upstream tree SHA as gh does. Skill `a`
    // is always at SHA `a1`; `b` is at $MANUL_TEST_SHA, which makes the tree
    // query fail when empty. The repository has no releases.
    make_executable(
        &bin.join("gh"),
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$MANUL_TEST_LOG"
case "$*" in
  'skill install '*)
    path="${4%/SKILL.md}"
    name="${path##*/}"
    sha=a1
    [ "$name" = a ] || sha="$MANUL_TEST_SHA"
    /bin/mkdir -p "$HOME/.claude/skills/$name"
    printf -- '---\nmetadata:\n    github-path: %s\n    github-repo: https://github.com/%s\n    github-tree-sha: %s\nname: x\n---\n' \
      "$path" "$3" "$sha" > "$HOME/.claude/skills/$name/SKILL.md" ;;
  *releases/latest*) exit 1 ;;
  *git/trees/*)
    [ -n "$MANUL_TEST_SHA" ] || exit 1
    printf '{"truncated":false,"tree":[{"path":"cat/a","type":"tree","sha":"a1"},{"path":"cat/b","type":"tree","sha":"%s"}]}' "$MANUL_TEST_SHA" ;;
esac
"#,
    );
    fs::write(
        config.join("config.toml"),
        "enabled_groups = []\nextra_skills = [\"o/r|cat/a\", \"o/r|cat/b\"]\nskill_targets = [\"claude-code\"]\n",
    )
    .unwrap();
    let run = |sha: &str| {
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("MANUL_TEST_SHA", sha)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", summary(&output));
        let calls = fs::read_to_string(&log).unwrap();
        (
            calls.lines().map(str::to_owned).collect::<Vec<_>>(),
            summary(&output),
        )
    };
    let install = |name: &str| {
        format!("skill install o/r cat/{name}/SKILL.md --agent claude-code --scope user --force")
    };
    let latest = "api repos/o/r/releases/latest --jq .tag_name".to_owned();
    let tree = "api repos/o/r/git/trees/HEAD?recursive=1".to_owned();

    let (calls, _) = run("b1");
    assert_eq!(calls, [install("a"), install("b")]);
    // Unchanged: one tree query serves both skills and nothing is reported.
    let (calls, shown) = run("b1");
    assert_eq!(calls, [latest.clone(), tree.clone()]);
    assert!(!shown.contains("gh skill"), "{shown}");
    // Only the skill whose directory changed is reinstalled.
    let (calls, shown) = run("b2");
    assert_eq!(calls, [latest.clone(), tree.clone(), install("b")]);
    assert!(shown.contains("gh skill install b"), "{shown}");
    assert!(!shown.contains("gh skill install a"), "{shown}");
    let (calls, _) = run("b2");
    assert_eq!(calls, [latest.clone(), tree.clone()]);
    // An unknown upstream state reinstalls both.
    let (calls, _) = run("");
    assert_eq!(calls, [latest, tree, install("a"), install("b")]);
}

/// The summary names only the skills whose content an update changed.
#[cfg(unix)]
#[test]
fn skill_update_summary_lists_only_changed_skills() {
    let (_dir, bin, config, home, _project, log) = refresh_fixture();
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         [ -z \"$MANUL_TEST_CHANGED\" ] || echo new >> \"$HOME/.claude/skills/$MANUL_TEST_CHANGED/SKILL.md\"\n",
    );
    for name in ["a", "b"] {
        let skill = home.join(".claude/skills").join(name);
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            skill_md("o/r", &format!("skills/{name}")),
        )
        .unwrap();
    }
    fs::write(
        config.join("config.toml"),
        "enabled_groups = []\nextra_skills = [\"o/r|skills/a\", \"o/r|skills/b\"]\nskill_targets = [\"claude-code\"]\n",
    )
    .unwrap();
    for changed in ["", "b"] {
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("MANUL_TEST_CHANGED", changed)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        let shown = summary(&output);
        assert!(output.status.success(), "{shown}");
        let calls = fs::read_to_string(&log).unwrap();
        assert!(calls.starts_with("skill update a b --all "), "{calls}");
        if changed.is_empty() {
            assert!(!shown.contains("gh skill update"), "{shown}");
        } else {
            assert!(shown.contains("gh skill update b → claude-code"), "{shown}");
        }
    }
}

/// The tag of the latest release comes from the skill repository and must not
/// redirect the authenticated API request for its tree (issue #424).
#[cfg(unix)]
#[test]
fn crafted_release_tag_is_never_queried() {
    let (_dir, bin, config, home, _project, log) = refresh_fixture();
    let skill = home.join(".claude/skills/x");
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join("SKILL.md"), skill_md("o/r", "nested/x")).unwrap();
    fs::write(
        config.join("config.toml"),
        "enabled_groups = []\nextra_skills = [\"o/r|nested/x\"]\nskill_targets = [\"claude-code\"]\n",
    )
    .unwrap();
    for (tag, queried) in [("v1", true), ("../../../../user?x=", false)] {
        make_executable(
            &bin.join("gh"),
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\ncase \"$*\" in *releases/latest*) echo '{tag}' ;; esac\n"
            ),
        );
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", summary(&output));
        let calls = fs::read_to_string(&log).unwrap();
        assert_eq!(calls.contains("git/trees"), queried, "{calls}");
        assert!(calls.contains("skill install o/r nested/x"), "{calls}");
    }
}

/// gh writes through a symlinked `SKILL.md`, so a project shipping one could
/// have any file outside the project overwritten.
#[cfg(unix)]
#[test]
fn project_skill_with_a_symlinked_skill_md_is_refused() {
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    fs::write(config.join("projects"), format!("{}\n", project.display())).unwrap();
    let skill = project.join(".claude/skills/x");
    fs::create_dir_all(&skill).unwrap();
    for victim in [home.join("precious"), home.join("missing")] {
        fs::write(home.join("precious"), skill_md("owner/repo", "skills/x")).unwrap();
        let _ = fs::remove_file(skill.join("SKILL.md"));
        std::os::unix::fs::symlink(&victim, skill.join("SKILL.md")).unwrap();
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "projects"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{}", summary(&output));
        assert!(
            summary(&output).contains("it is a symlink"),
            "{}",
            summary(&output)
        );
        assert!(!log.exists(), "gh must not run");
    }
}

/// gh also writes through any other symlink in the skill directory, and a
/// skill directory may lead into `.git`: neither may be installed into.
#[cfg(unix)]
#[test]
fn project_skill_dirs_with_symlinks_or_leading_into_git_are_refused() {
    use std::os::unix::fs::symlink;
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    fs::write(config.join("projects"), format!("{}\n", project.display())).unwrap();
    let skills = project.join(".claude/skills");
    let skill = skills.join("x");
    fs::create_dir_all(project.join(".git/hooks")).unwrap();
    fs::write(project.join("inner"), "").unwrap();
    let run = || {
        let _ = fs::remove_file(&log);
        manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "projects"])
            .output()
            .unwrap()
    };
    // An installed and a missing skill: neither updated nor installed.
    for installed in [true, false] {
        for (link, target) in [
            ("LICENSE.txt", home.join("precious")),
            ("scripts", home.clone()),
            ("a/b/deep", home.join("missing")),
            ("config", project.join("inner")),
        ] {
            let _ = fs::remove_dir_all(&skill);
            fs::create_dir_all(skill.join(link).parent().unwrap()).unwrap();
            if installed {
                fs::write(skill.join("SKILL.md"), skill_md("owner/repo", "skills/x")).unwrap();
            }
            symlink(&target, skill.join(link)).unwrap();
            let output = run();
            let shown = summary(&output);
            assert!(!output.status.success(), "{link}: {shown}");
            assert!(
                shown.contains(&format!("{link}: it is a symlink")),
                "{link}: {shown}"
            );
            assert!(!log.exists(), "{link}: gh must not run");
        }
    }
    fs::remove_dir_all(&skill).unwrap();
    for target in [".git", ".git/hooks"] {
        symlink(project.join(target), &skill).unwrap();
        let output = run();
        let shown = summary(&output);
        assert!(!output.status.success(), "{target}: {shown}");
        assert!(shown.contains("into its .git"), "{target}: {shown}");
        assert!(!log.exists(), "{target}: gh must not run");
        fs::remove_file(&skill).unwrap();
    }
    // Regular files and directories do not stand in the way.
    fs::create_dir_all(skill.join("scripts")).unwrap();
    fs::write(skill.join("scripts/run.sh"), "").unwrap();
    let output = run();
    assert!(output.status.success(), "{}", summary(&output));
    let calls = fs::read_to_string(&log).unwrap();
    assert!(calls.contains("skill install owner/repo"), "{calls}");
}

/// gh skips a symlinked skill directory and fails when nothing else was
/// requested, so such a skill is left to the target holding the real one.
#[cfg(unix)]
#[test]
fn symlinked_skill_directories_are_not_passed_to_gh_update() {
    let (_dir, bin, config, home, _project, log) = refresh_fixture();
    let real = home.join(".agents/skills/x");
    let links = home.join(".claude/skills");
    fs::create_dir_all(&real).unwrap();
    fs::create_dir_all(&links).unwrap();
    fs::write(real.join("SKILL.md"), skill_md("owner/repo", "skills/x")).unwrap();
    std::os::unix::fs::symlink(&real, links.join("x")).unwrap();
    let run = |targets: &str| {
        fs::write(
            config.join("config.toml"),
            format!("enabled_groups = []\nextra_skills = [\"owner/repo|skills/x\"]\nskill_targets = [{targets}]\n"),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &home)
            .env("PATH", &bin)
            .args(["--only", "skills"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", summary(&output));
        (
            fs::read_to_string(&log).unwrap_or_default(),
            summary(&output),
        )
    };
    let (calls, shown) = run("\"claude-code\", \"universal\"");
    assert_eq!(
        calls,
        format!(
            "skill update x --all --dir {}\n",
            home.join(".agents/skills").display()
        )
    );
    assert!(!shown.contains("is a symlink"), "{shown}");
    // No target keeps the linked directory current: say so.
    let (calls, shown) = run("\"claude-code\"");
    assert_eq!(calls, "");
    assert!(shown.contains("is a symlink"), "{shown}");
}

/// Fixture for `project refresh`: a project under a fake `$HOME` shipping an
/// extra skill, a logging `gh`, and an empty projects registry.
#[cfg(unix)]
fn refresh_fixture() -> (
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
    let home = dir.path().join("home");
    let project = home.join("project");
    let log = dir.path().join("gh.log");
    for d in [&bin, &config, &project.join("src")] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        project.join(".manul.conf"),
        "EXTRA_SKILLS=(\"gh:owner/repo|skills/x\")\nTARGETS=(claude-code)\n",
    )
    .unwrap();
    let project = project.canonicalize().unwrap();
    (dir, bin, config, home, project, log)
}

#[cfg(unix)]
#[test]
fn project_refresh_requires_a_registered_project() {
    // GitHub issue #273: refresh used to install an unregistered project's
    // .manul.conf skills, bypassing the registry trust boundary.
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    let output = manul()
        .current_dir(project.join("src"))
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["project", "refresh"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("is not a registered project"),
        "{output:?}"
    );
    assert!(!log.exists(), "gh must not run: {output:?}");
    assert!(!config.join("projects").exists());
}

#[cfg(unix)]
#[test]
fn project_refresh_installs_a_registered_projects_skills() {
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    fs::write(config.join("projects"), format!("{}\n", project.display())).unwrap();
    let output = manul()
        .current_dir(project.join("src"))
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["project", "refresh"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let calls = fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains("skill install owner/repo skills/x/SKILL.md"),
        "gh calls: {calls}"
    );
}

#[cfg(unix)]
#[test]
fn project_android_entries_do_not_conflict_with_same_named_gh_skills() {
    // GitHub issue #278: android entries are ignored in project scope, so
    // they must not push out a same-named gh: skill.
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    fs::write(
        config.join("config.toml"),
        "[skill_groups_extra]\ndroid = [\"android:x\"]\n",
    )
    .unwrap();
    fs::write(
        project.join(".manul.conf"),
        "SKILL_GROUPS=(droid)\nEXTRA_SKILLS=(\"gh:owner/repo|skills/x\")\nTARGETS=(claude-code)\n",
    )
    .unwrap();
    fs::write(config.join("projects"), format!("{}\n", project.display())).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["--only", "projects"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", summary(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("conflicting skill entries"), "{stdout}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("ignoring android skill entries"),
        "{stderr}"
    );
    let calls = fs::read_to_string(&log).unwrap_or_default();
    assert!(
        calls.contains("skill install owner/repo skills/x/SKILL.md"),
        "gh calls: {calls}"
    );
    assert!(!calls.contains("android/skills"), "gh calls: {calls}");
}

#[cfg(unix)]
#[test]
fn project_init_refuses_a_dangling_manul_conf_symlink() {
    // GitHub issue #355: a dangling `.manul.conf` symlink used to count as
    // "no config yet", so the template was written through it.
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    let target = dir.path().join("some-new-file");
    fs::create_dir_all(&project).unwrap();
    std::os::unix::fs::symlink(&target, project.join(".manul.conf")).unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path().join("config"))
        .args(["project", "init", project.to_str().unwrap()])
        .output()
        .unwrap();

    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("is not a regular file"),
        "{output:?}"
    );
    assert!(fs::symlink_metadata(&target).is_err(), "target was created");
    assert!(!dir.path().join("config/projects").exists());
}

#[cfg(unix)]
#[test]
fn symlinked_manul_conf_is_never_registered() {
    // GitHub issue #408: loading refuses a symlinked `.manul.conf`, so
    // registering one only made every later `projects` run fail.
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(dir.path().join("real.conf"), "SKILL_GROUPS=()\n").unwrap();
    std::os::unix::fs::symlink(dir.path().join("real.conf"), project.join(".manul.conf")).unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path().join("config"))
        .args(["project", "add", project.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("is not a regular file"),
        "{output:?}"
    );
    assert!(!dir.path().join("config/projects").exists());

    let (stdout, registry) = run_auto_register(
        dir.path(),
        dir.path(),
        &project,
        "auto_register = \"always\"\n",
    );
    assert!(registry.is_empty(), "registry: {registry}");
    assert!(!stdout.contains("regist"), "stdout: {stdout}");
}

#[cfg(unix)]
#[test]
fn project_prune_dry_run_only_lists_missing_projects() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let kept = dir.path().join("kept");
    let missing = dir.path().join("missing");
    fs::create_dir_all(&config).unwrap();
    fs::create_dir_all(&kept).unwrap();
    let registry = format!("{}\n{}\n", kept.display(), missing.display());
    fs::write(config.join("projects"), &registry).unwrap();
    for flag in ["-n", "--dry-run"] {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .args(["project", "prune", flag])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("[dry-run] would prune: {}\n", missing.display())
        );
        assert_eq!(
            fs::read_to_string(config.join("projects")).unwrap(),
            registry
        );
        assert!(!config.join("projects.lock").exists());
    }
}

#[cfg(unix)]
#[test]
fn project_refresh_dry_run_prints_commands_without_running_gh() {
    let (_dir, bin, config, home, project, log) = refresh_fixture();
    fs::write(config.join("projects"), format!("{}\n", project.display())).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", &home)
        .env("PATH", &bin)
        .args(["project", "refresh", "--dry-run"])
        .arg(&project)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("[dry-run] $ gh skill install owner/repo skills/x/SKILL.md"),
        "{stdout}"
    );
    assert!(!log.exists(), "gh must not run");
    assert!(!project.join(".claude").exists());
}
