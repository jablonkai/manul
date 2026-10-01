use super::*;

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

#[cfg(unix)]
#[test]
fn init_reinstalls_npm_packages_whose_exact_pin_changed() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join(".local/bin");
    let config = dir.path().join("config");
    let root = dir.path().join("prefix/lib/node_modules");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    for (name, version) in [
        ("ctx7", "1.0.0"),
        ("typescript", "5.4.0"),
        ("left-pad", "1.0.0"),
    ] {
        fs::create_dir_all(root.join(name)).unwrap();
        fs::write(
            root.join(name).join("package.json"),
            format!(r#"{{"version":"{version}"}}"#),
        )
        .unwrap();
    }
    make_executable(
        &bin.join("npm"),
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         if [ \"$1\" = root ]; then printf '%s\\n' \"$FAKE_NPM_ROOT\"; exit 0; fi\n",
    );
    fs::write(
        config.join("config.toml"),
        "[npm]\ntools = [\"ctx7@1.2.0\", \"typescript@5.4.0\", \"left-pad@^1.3.0\"]\n",
    )
    .unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("FAKE_NPM_ROOT", &root)
        .env("HOME", dir.path())
        .env("PATH", &bin)
        .env("MANUL_INIT_SYSTEM_PATH", "")
        .env_remove("HOMEBREW_PREFIX")
        .args(["--dry-run", "init", "--only", "npm-tools"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = |label: &str| {
        stdout
            .lines()
            .find(|l| l.contains(label))
            .unwrap_or_else(|| panic!("missing {label}:\n{stdout}"))
            .to_owned()
    };
    assert!(!line("npm install ctx7 (ctx7@1.2.0)").contains("already installed"));
    assert!(
        stdout.contains("$ npm install --global ctx7@1.2.0"),
        "{stdout}"
    );
    assert!(line("npm install typescript (typescript@5.4.0)").contains("already installed"));
    assert!(line("npm install left-pad (left-pad@^1.3.0)").contains("already installed"));
}
