use super::*;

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
    let log = dir.path().join("outdated.log");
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
  "outdated --json=v2")
    echo outdated >> "$MANUL_TEST_LOG"
    printf '%s' '{"formulae":[{"name":"old","installed_versions":["1.0"],"current_version":"1.1","pinned":false},{"name":"held","installed_versions":["2.0"],"current_version":"2.1","pinned":true}],"casks":[{"name":"old-app","installed_versions":"3.0","current_version":"3.1"}]}'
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
        .env("MANUL_TEST_LOG", &log)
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
    // brew-update lists the snapshot; one query serves all three steps.
    assert!(stdout.contains("old 1.0 -> 1.1\n"), "{stdout}");
    assert!(stdout.contains("held 2.0 -> 2.1 [pinned]"), "{stdout}");
    assert!(stdout.contains("old-app 3.0 -> 3.1"), "{stdout}");
    assert_eq!(fs::read_to_string(&log).unwrap(), "outdated\n");
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(summary.contains("Brew installed: fresh (formula)"));
    assert!(summary.contains("Brew upgraded: old, old-app"), "{summary}");
    assert!(
        summary.contains("Brew pinned (not upgraded): held"),
        "{summary}"
    );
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
fn brew_uninstall_short_name_removes_tap_qualified_config_entry() {
    // GitHub issue #245: the `tw93/tap/mole` entry survived
    // `manul brew uninstall mole`, so the next run reinstalled it.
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
  "list --formula mole"|"uninstall mole") exit 0 ;;
esac
exit 1
"#,
    )
    .unwrap();
    fs::set_permissions(&brew, fs::Permissions::from_mode(0o755)).unwrap();
    let path = config.join("config.toml");
    fs::write(
        &path,
        "[brew]\ntaps=[]\nbrews=[\"tw93/tap/mole\", \"jq\"]\ncasks=[]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["brew", "uninstall", "mole"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains(&format!("removed from {}: mole", path.display()))
    );
    let saved = fs::read_to_string(&path).unwrap();
    assert!(!saved.contains("mole"), "{saved}");
    assert!(saved.contains("\"jq\""), "{saved}");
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
        "#!/bin/sh\nif [ \"$1\" = --list-extensions ]; then printf 'editorconfig.editorconfig\\nms-python.python\\n'; exit 0; fi\nprintf 'code %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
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
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[\"497799835\"]\nvscode=[\"editorconfig.editorconfig\", \"ms-python.python\"]\nwhalebrew=[\"whalebrew/wget\"]\n",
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
    let code_calls: Vec<&str> = commands
        .lines()
        .filter(|l| l.starts_with("code "))
        .collect();
    assert_eq!(
        code_calls,
        [
            "code --install-extension editorconfig.editorconfig --install-extension ms-python.python --force"
        ]
    );
    assert!(commands.contains("docker info"));
    assert!(commands.contains("docker pull whalebrew/wget"));
}

#[cfg(unix)]
#[test]
fn whalebrew_update_skips_when_docker_daemon_is_down() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("whalebrew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf 'COMMAND IMAGE\\nwget whalebrew/wget\\n'; exit 0; fi\n",
    );
    make_executable(
        &bin.join("docker"),
        "#!/bin/sh\nprintf 'docker %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n[ \"$1\" = info ] && exit 1\nexit 0\n",
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\nwhalebrew=[\"whalebrew/wget\", \"whalebrew/curl\"]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "brew-whalebrew"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout.matches("Docker daemon not running").count(),
        2,
        "{stdout}"
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), "docker info\n");
}

#[cfg(unix)]
#[test]
fn brew_update_subcommand_uses_the_step_upgrade_flags() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then exit 0; fi\nprintf 'brew %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[]\nvscode=[]\nwhalebrew=[]\n",
    )
    .unwrap();

    for args in [
        ["brew", "update", "formula", "wget"],
        ["brew", "update", "cask", "app"],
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
            "{}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let commands = fs::read_to_string(log).unwrap();
    assert!(
        commands.contains("brew upgrade --formula --yes wget"),
        "{commands}"
    );
    assert!(
        commands.contains("brew upgrade --cask --yes --no-quit app"),
        "{commands}"
    );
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
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf '497799835  App One  (1.0)\\n497799836  App Two  (2.0)\\n'; exit 0; fi\nprintf 'mas %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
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

#[cfg(unix)]
#[test]
fn typed_uninstall_keeps_config_entry_when_installed_probe_fails() {
    // GitHub issue #348: a failing `mas list` / `code --list-extensions` was
    // treated as "not installed", so the entry was removed while the app or
    // extension stayed installed.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    for tool in ["brew", "mas", "code", "whalebrew"] {
        make_executable(
            &bin.join(tool),
            &format!("#!/bin/sh\nprintf '{tool} %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\nexit 1\n"),
        );
    }
    let path = config.join("config.toml");
    let original = "[brew]\ntaps=[\"user/tap\"]\nbrews=[]\ncasks=[]\nmas=[\"497799835\"]\nvscode=[\"publisher.one\"]\nwhalebrew=[\"whalebrew/one\"]\n";
    fs::write(&path, original).unwrap();

    for (args, probe) in [
        (["brew", "uninstall", "mas", "497799835"], "mas list"),
        (
            ["brew", "uninstall", "vscode", "publisher.one"],
            "code --list-extensions",
        ),
        // GitHub issue #395: the same for `brew tap` and `whalebrew list`.
        (["brew", "uninstall", "tap", "user/tap"], "brew tap"),
        (
            ["brew", "uninstall", "whalebrew", "whalebrew/one"],
            "whalebrew list",
        ),
    ] {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("PATH", &bin)
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?} succeeded");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!(
                "could not determine whether {} is installed",
                args[3]
            )) && stderr.contains(probe),
            "{stderr}"
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains("removed from"));
    }

    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let commands = fs::read_to_string(log).unwrap();
    assert!(!commands.contains("uninstall"), "{commands}");
    assert!(!commands.contains("untap"), "{commands}");
}

#[cfg(unix)]
#[test]
fn updates_report_a_failing_installed_listing() {
    // GitHub issue #403: a broken tool was reported as "not installed".
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    for tool in ["mas", "code", "whalebrew"] {
        make_executable(&bin.join(tool), "#!/bin/sh\nexit 1\n");
    }
    make_executable(&bin.join("docker"), "#!/bin/sh\nexit 0\n");
    fs::write(
        config.join("config.toml"),
        "[brew]\nmas=[\"497799835\"]\nvscode=[\"publisher.one\"]\nwhalebrew=[\"whalebrew/one\"]\n",
    )
    .unwrap();
    let run = |args: &[&str]| {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("PATH", &bin)
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?} succeeded");
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };

    let text = run(&["--only", "brew-mas,brew-vscode,brew-whalebrew"]);
    assert!(!text.contains("not installed"), "{text}");
    assert!(text.contains("3 failed"), "{text}");
    for (kind, package, listing) in [
        ("mas", "497799835", "mas list"),
        ("vscode", "publisher.one", "code --list-extensions"),
        ("whalebrew", "whalebrew/one", "whalebrew list"),
    ] {
        assert!(
            text.contains(&format!(
                "{kind} update — could not list installed packages (`{listing}"
            )),
            "{text}"
        );
        let text = run(&["brew", "update", kind, package]);
        assert!(
            text.contains(&format!("could not determine whether {package}")),
            "{text}"
        );
    }
}

#[cfg(unix)]
#[test]
fn pinned_vscode_extension_is_installed_when_another_version_is_present() {
    // GitHub issue #405.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("code"),
        r#"#!/bin/sh
case "$*" in
  "--list-extensions --show-versions") printf 'pub.ext@2.0.0\npub.same@1.0.0\npub.any@3.0.0\n'; exit 0 ;;
  --list-extensions) printf 'pub.ext\npub.same\npub.any\n'; exit 0 ;;
esac
echo "$*" >> "$MANUL_TEST_LOG"
"#,
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nvscode=[\"pub.ext@1.2.3\", \"pub.same@1.0.0\", \"pub.any\"]\n",
    )
    .unwrap();
    for args in [
        &["--only", "brew-install"][..],
        &["brew", "install", "vscode", "pub.ext@1.2.3"],
    ] {
        let _ = fs::remove_file(&log);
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
        assert_eq!(
            fs::read_to_string(&log).unwrap(),
            "--install-extension pub.ext@1.2.3\n",
            "{args:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn whalebrew_uninstall_rejects_an_option_like_command_name() {
    // GitHub issue #423: the name comes from `whalebrew list` output.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("whalebrew"),
        "#!/bin/sh\nif [ \"$1\" = list ]; then printf 'COMMAND IMAGE\\n--all whalebrew/one\\n'; exit 0; fi\necho \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    let path = config.join("config.toml");
    let original = "[brew]\nwhalebrew=[\"whalebrew/one\"]\n";
    fs::write(&path, original).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["brew", "uninstall", "whalebrew", "whalebrew/one"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("unexpected command name"));
    assert!(!log.exists(), "whalebrew uninstall ran");
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn malformed_brew_entries_are_rejected_before_running_any_tool() {
    // GitHub issue #425.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    for tool in ["brew", "code", "whalebrew"] {
        make_executable(
            &bin.join(tool),
            "#!/bin/sh\necho \"$0 $*\" >> \"$MANUL_TEST_LOG\"\n",
        );
    }
    let path = config.join("config.toml");
    let run = |args: &[&str]| {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("PATH", &bin)
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{args:?} succeeded");
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    for (kind, key, bad) in [
        ("formula", "brews", "https://example.com/x.rb"),
        ("cask", "casks", "../evil"),
        ("tap", "taps", "/repo"),
        ("tap", "taps", "user/"),
        ("vscode", "vscode", "../../evil.vsix"),
        ("whalebrew", "whalebrew", "https://example.com/x"),
    ] {
        let _ = fs::remove_file(&path);
        let stderr = run(&["brew", "install", kind, bad]);
        assert!(
            stderr.contains("invalid") && stderr.contains(bad),
            "{stderr}"
        );
        fs::write(&path, format!("[brew]\n{key} = [\"{bad}\"]\n")).unwrap();
        let stderr = run(&["--only", "brew-install"]);
        assert!(
            stderr.contains("invalid") && stderr.contains(bad),
            "{stderr}"
        );
    }
    assert!(!log.exists(), "a tool ran for an invalid entry");
}

#[cfg(unix)]
#[test]
fn brew_install_saves_only_user_entries_and_keeps_comments() {
    // GitHub issue #247: saving copied every embedded default into the user
    // file, dropped comments under [brew], and failed on a dotted brew key.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\n[ \"$1 $2 $3\" = \"list --cask docker\" ] && exit 0\nexit 1\n",
    );
    let path = config.join("config.toml");
    fs::write(&path, "# my settings\nbrew.mas = []\n# keep me\n").unwrap();

    for _ in 0..2 {
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("PATH", &bin)
            .args(["brew", "install", "--cask", "docker"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(
        saved,
        "# my settings\nbrew.mas = []\nbrew.casks = [\n  \"docker\",\n]\n# keep me\n"
    );
}

#[cfg(unix)]
#[test]
fn brew_install_rejects_non_numeric_mas_ids_without_running_mas() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("mas"),
        "#!/bin/sh\nprintf 'mas %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["brew", "install", "mas", "Xcode"])
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("invalid Mac App Store id: Xcode"),
        "{stderr}"
    );
    assert!(!log.exists(), "mas was invoked");
    assert!(!config.join("config.toml").exists());
}

#[cfg(unix)]
#[test]
fn brew_tap_type_adds_and_removes_config_taps() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    // `brew tap` lists `user/tap` once tapped (state kept with shell
    // builtins, as PATH holds only the fakes); `untap` fails when
    // FAKE_UNTAP_FAIL is set.
    make_executable(
        &bin.join("brew"),
        r#"#!/bin/sh
printf 'brew %s\n' "$*" >> "$MANUL_TEST_LOG"
case "$1" in
  tap) [ -z "$2" ] && [ -s "$MANUL_TEST_LOG.tapped" ] && echo user/tap; [ -n "$2" ] && echo 1 > "$MANUL_TEST_LOG.tapped"; exit 0 ;;
  untap) [ -n "$FAKE_UNTAP_FAIL" ] && exit 1; : > "$MANUL_TEST_LOG.tapped"; exit 0 ;;
esac
exit 1
"#,
    );
    let path = config.join("config.toml");
    fs::write(&path, "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\n").unwrap();
    let run = |args: &[&str], untap_fail: bool| {
        let mut command = manul();
        command
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("PATH", &bin)
            .args(args);
        if untap_fail {
            command.env("FAKE_UNTAP_FAIL", "1");
        }
        command.output().unwrap()
    };

    let output = run(&["brew", "install", "--tap", "User/Tap"], false);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(&log)
            .unwrap()
            .contains("brew tap User/Tap")
    );
    assert!(fs::read_to_string(&path).unwrap().contains("\"User/Tap\""));

    // Case-insensitive match: already tapped and already in the config.
    let output = run(&["brew", "install", "tap", "user/tap"], false);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("already in"));

    // A failed untap leaves the config unchanged.
    let output = run(&["brew", "uninstall", "tap", "user/tap"], true);
    assert!(!output.status.success());
    assert!(fs::read_to_string(&path).unwrap().contains("\"User/Tap\""));

    let output = run(&["brew", "uninstall", "tap", "user/tap"], false);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!fs::read_to_string(&path).unwrap().contains("Tap"));

    fs::remove_file(&log).unwrap();
    for args in [
        &["brew", "install", "tap", "tw93/tap/mole"][..],
        &["brew", "install", "tap", "tw93"],
        &["brew", "update", "tap", "tw93/tap"],
    ] {
        let output = run(args, false);
        assert!(!output.status.success(), "{args:?} succeeded");
    }
    assert!(!log.exists(), "brew was invoked for an invalid tap command");
}

#[cfg(unix)]
#[test]
fn brew_install_matches_configured_taps_case_insensitively() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\nprintf 'brew %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\nif [ \"$*\" = tap ]; then echo user/tap; fi\nexit 0\n",
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[\"User/Tap\"]\nbrews=[]\ncasks=[]\n",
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
    assert!(!commands.contains("brew tap User/Tap"), "{commands}");
}

#[cfg(unix)]
#[test]
fn upgrade_steps_without_brew_update_query_outdated_once() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("outdated.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\nif [ \"$1\" = outdated ]; then echo \"$*\" >> \"$MANUL_TEST_LOG\"; printf '%s' '{\"formulae\":[],\"casks\":[]}'; fi\nexit 0\n",
    );

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "brew-upgrade,brew-casks"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&log).unwrap(), "outdated --json=v2\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(
        summary.contains("Brew upgraded: no outdated formulae, no outdated casks"),
        "{summary}"
    );
}

#[cfg(unix)]
#[test]
fn up_to_date_run_skips_brew_upgrade_and_keeps_reporting_pinned() {
    // GitHub issue #415.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("brew.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        r#"#!/bin/sh
echo "$*" >> "$MANUL_TEST_LOG"
if [ "$1" = outdated ]; then printf '%s' '{"formulae":[{"name":"held","installed_versions":["1"],"current_version":"2","pinned":true}],"casks":[]}'; fi
exit 0
"#,
    );
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "brew-upgrade,brew-casks"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(fs::read_to_string(&log).unwrap(), "outdated --json=v2\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Brew upgraded: no outdated formulae, no outdated casks"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Brew pinned (not upgraded): held"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn companion_listing_is_refreshed_only_after_an_install() {
    // GitHub issue #415.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("mas"),
        r#"#!/bin/sh
echo "$*" >> "$MANUL_TEST_LOG"
case "$1" in
  list) echo '111  One  (1.0)'; [ -e "$MANUL_TEST_LOG.222" ] && echo '222  Two  (1.0)' ;;
  install) : > "$MANUL_TEST_LOG.$2" ;;
esac
exit 0
"#,
    );
    fs::write(
        config.join("config.toml"),
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[\"111\", \"222\"]\n",
    )
    .unwrap();
    for expected in [
        "list\ninstall 222\nlist\nupdate 111\nupdate 222\n",
        "list\nupdate 111\nupdate 222\n",
    ] {
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("PATH", &bin)
            .args(["--only", "brew-install,brew-mas"])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(fs::read_to_string(&log).unwrap(), expected);
    }
}

#[cfg(unix)]
#[test]
fn dry_run_does_not_query_outdated_and_labels_all_installed_casks() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("brew.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\necho \"$*\" >> \"$MANUL_TEST_LOG\"\nexit 0\n",
    );

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--dry-run", "--only", "brew-update,brew-upgrade,brew-casks"])
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!log.exists(), "brew ran during dry-run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(
        summary.contains("Brew would upgrade: installed formulae, installed casks"),
        "{summary}"
    );
    assert!(!summary.contains("configured casks"));
    assert!(
        summary.contains("0 ok · 0 failed · 0 skipped · 4 dry-run\n"),
        "{summary}"
    );
}

#[cfg(unix)]
#[test]
fn pinned_formulae_are_not_marked_failed_when_the_upgrade_fails() {
    // GitHub issue #430.
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        r#"#!/bin/sh
if [ "$1" = outdated ]; then
  printf '%s' '{"formulae":[{"name":"old","installed_versions":["1"],"current_version":"2","pinned":false},{"name":"held","installed_versions":["1"],"current_version":"2","pinned":true}],"casks":[]}'
  exit 0
fi
exit 1
"#,
    );
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--only", "brew-upgrade"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("✗ Brew upgrade failed: old"), "{stdout}");
    assert!(
        stdout.contains("⊘ Brew pinned (not upgraded): held"),
        "{stdout}"
    );
    assert!(stdout.contains("0 ok · 1 failed · 0 skipped\n"), "{stdout}");
}

#[cfg(unix)]
fn run_brew_casks(config_toml: &str, outdated_json: &str, extra: &[&str]) -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("brew.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> \"$MANUL_TEST_LOG\"\nif [ \"$1\" = outdated ]; then printf '%s' '{outdated_json}'; fi\nexit 0\n"
        ),
    );
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(extra)
        .args(["--only", "brew-casks"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let summary = stdout.split("\nSummary\n").nth(1).unwrap().to_owned();
    (fs::read_to_string(&log).unwrap_or_default(), summary)
}

#[cfg(unix)]
#[test]
fn configured_cask_scope_upgrades_only_configured_outdated_casks() {
    let (log, summary) = run_brew_casks(
        "[brew]\ncasks = [\"docker\"]\ncask_upgrade = \"configured\"\n",
        r#"{"formulae":[],"casks":[{"name":"docker","installed_versions":"4.0","current_version":"4.1"},{"name":"iterm2","installed_versions":"3.4","current_version":"3.5"}]}"#,
        &[],
    );
    let upgrades: Vec<&str> = log.lines().filter(|l| l.starts_with("upgrade")).collect();
    assert_eq!(
        upgrades,
        ["upgrade --cask --yes --no-quit --verbose docker"],
        "{log}"
    );
    assert!(summary.contains("Brew upgraded: docker"), "{summary}");
    assert!(!summary.contains("iterm2"), "{summary}");
}

#[cfg(unix)]
#[test]
fn configured_cask_scope_runs_nothing_when_no_configured_cask_is_outdated() {
    let (log, summary) = run_brew_casks(
        "[brew]\ncasks = [\"docker\"]\ncask_upgrade = \"configured\"\n",
        r#"{"formulae":[],"casks":[{"name":"iterm2","installed_versions":"3.4","current_version":"3.5"}]}"#,
        &[],
    );
    assert!(!log.lines().any(|l| l.starts_with("upgrade")), "{log}");
    assert!(
        summary.contains("Brew upgraded: no outdated casks"),
        "{summary}"
    );
}

#[cfg(unix)]
#[test]
fn greedy_cask_upgrades_pass_greedy() {
    let (log, _) = run_brew_casks(
        "[brew]\ncask_greedy = true\n",
        r#"{"formulae":[],"casks":[{"name":"iterm2","installed_versions":"3.4","current_version":"3.5"}]}"#,
        &[],
    );
    assert!(
        log.lines()
            .any(|l| l == "upgrade --cask --yes --no-quit --greedy --verbose"),
        "{log}"
    );
}

#[cfg(unix)]
#[test]
fn greedy_outdated_query_finds_self_updating_configured_casks() {
    // Homebrew lists `auto_updates` casks only with `--greedy` (issue #393).
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("brew.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        r#"#!/bin/sh
echo "$*" >> "$MANUL_TEST_LOG"
case "$*" in
  "outdated --json=v2 --greedy") printf '%s' '{"formulae":[],"casks":[{"name":"chrome","installed_versions":"1","current_version":"2"}]}' ;;
  outdated*) printf '%s' '{"formulae":[],"casks":[]}' ;;
esac
exit 0
"#,
    );
    let run = |greedy: bool, extra: &[&str]| {
        fs::write(
            config.join("config.toml"),
            format!(
                "[brew]\ncasks = [\"chrome\"]\ncask_upgrade = \"configured\"\ncask_greedy = {greedy}\n"
            ),
        )
        .unwrap();
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("PATH", &bin)
            .args(extra)
            .args(["--only", "brew-update,brew-casks"])
            .output()
            .unwrap();
        assert!(output.status.success());
        (
            fs::read_to_string(&log).unwrap_or_default(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    };

    let (log, stdout) = run(true, &[]);
    assert!(
        log.lines()
            .any(|l| l == "upgrade --cask --yes --no-quit --greedy --verbose chrome"),
        "{log}"
    );
    assert!(stdout.contains("chrome 1 -> 2"), "{stdout}");
    let (_, stdout) = run(true, &["--dry-run"]);
    assert!(
        stdout.contains("brew outdated --json=v2 --greedy"),
        "{stdout}"
    );
    let (log, _) = run(false, &[]);
    assert!(!log.contains("--greedy"), "{log}");
}

#[cfg(unix)]
#[test]
fn cask_dry_run_labels_follow_scope_and_greedy() {
    let (_, summary) = run_brew_casks(
        "[brew]\ncask_upgrade = \"configured\"\n",
        "{}",
        &["--dry-run"],
    );
    assert!(
        summary.contains("Brew would upgrade: configured casks"),
        "{summary}"
    );
    let (_, summary) = run_brew_casks("[brew]\ncask_greedy = true\n", "{}", &["--dry-run"]);
    assert!(
        summary.contains("Brew would upgrade: installed casks (greedy)"),
        "{summary}"
    );
}

#[cfg(unix)]
fn brew_casks_dry_run_stdout(config_toml: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("brew"), "#!/bin/sh\nexit 0\n");
    fs::write(config.join("config.toml"), config_toml).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["--dry-run", "--only", "brew-casks"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[cfg(unix)]
#[test]
fn configured_cask_dry_run_prints_scoped_command() {
    let stdout = brew_casks_dry_run_stdout(
        "[brew]\ncasks = [\"docker\", \"iterm2\"]\ncask_upgrade = \"configured\"\n",
    );
    assert!(
        stdout.contains("brew upgrade --cask --yes --no-quit --verbose docker iterm2"),
        "{stdout}"
    );
    let stdout = brew_casks_dry_run_stdout("[brew]\ncask_upgrade = \"configured\"\n");
    assert!(
        stdout.contains("brew upgrade --cask --yes --no-quit --verbose <configured casks>"),
        "{stdout}"
    );
    let stdout = brew_casks_dry_run_stdout("[brew]\ncasks = [\"docker\"]\n");
    assert!(
        stdout.contains("brew upgrade --cask --yes --no-quit --verbose\n"),
        "{stdout}"
    );
    assert!(!stdout.contains("--verbose docker"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn brew_autoremove_is_opt_in_and_runs_when_named() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("brew.log");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(
        &bin.join("brew"),
        "#!/bin/sh\necho \"$*\" >> \"$MANUL_TEST_LOG\"\nif [ \"$1\" = outdated ]; then printf '%s' '{\"formulae\":[],\"casks\":[]}'; fi\nexit 0\n",
    );
    let run = |only: &str| {
        let _ = fs::remove_file(&log);
        let output = manul()
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("PATH", &bin)
            .args(["--only", only])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        fs::read_to_string(&log).unwrap_or_default()
    };
    assert!(!run("brew").lines().any(|l| l == "autoremove"));
    assert!(run("brew-autoremove").lines().any(|l| l == "autoremove"));
}

#[cfg(unix)]
fn run_drift(
    brew_script: &str,
    config_toml: &str,
    extra_bins: &[(&str, &str)],
) -> (i32, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("brew"), brew_script);
    for (name, script) in extra_bins {
        make_executable(&bin.join(name), script);
    }
    let path = config.join("config.toml");
    fs::write(&path, config_toml).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("PATH", &bin)
        .args(["brew", "drift"])
        .output()
        .unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        config_toml,
        "config changed"
    );
    (
        output.status.code().unwrap(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[cfg(unix)]
#[test]
fn brew_drift_reports_unconfigured_packages_without_changing_config() {
    let brew = r#"#!/bin/sh
case "$*" in
  "leaves --installed-on-request") printf 'htop\nmole\npython@3.13\n' ;;
  "list --cask") printf 'iterm2\nvisual-studio-code\n' ;;
  "info --json=v2 --formula htop python@3.13") printf '%s' '{"formulae":[{"name":"htop","aliases":[]},{"name":"python@3.13","aliases":["python3"]}],"casks":[]}' ;;
  "info --json=v2 --cask iterm2") printf '%s' '{"formulae":[],"casks":[{"token":"iterm2","old_tokens":[]}]}' ;;
  *) exit 1 ;;
esac
"#;
    let (code, stdout, stderr) = run_drift(
        brew,
        "[brew]\nbrews = [\"tw93/tap/mole\", \"python3\"]\ncasks = [\"visual-studio-code\"]\nmas = [\"497799835\"]\n",
        &[(
            "mas",
            "#!/bin/sh\nprintf '497799835  Xcode  (15.0)\\n409183694  Keynote  (14.0)\\n'\n",
        )],
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("manul brew install brew htop"), "{stdout}");
    assert!(
        stdout.contains("manul brew install cask iterm2"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Keynote  manul brew install mas 409183694"),
        "{stdout}"
    );
    for configured in ["mole", "python@3.13", "visual-studio-code", "Xcode"] {
        assert!(!stdout.contains(configured), "{configured}: {stdout}");
    }
    assert!(
        stdout.contains("VS Code extensions: skipped — code not installed"),
        "{stdout}"
    );
    assert!(
        stdout.contains("3 installed packages are not in the [brew] config."),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn brew_drift_reports_no_drift() {
    let brew = "#!/bin/sh\ncase \"$*\" in\n  \"leaves --installed-on-request\") echo jq ;;\n  \"list --cask\"|tap) ;;\n  *) exit 1 ;;\nesac\n";
    let (code, stdout, _) = run_drift(
        brew,
        "[brew]\nbrews = [\"jq\"]\n",
        &[
            ("mas", "#!/bin/sh\n"),
            ("code", "#!/bin/sh\n"),
            ("whalebrew", "#!/bin/sh\necho 'COMMAND IMAGE'\n"),
        ],
    );
    assert_eq!(code, 0);
    assert!(
        stdout.contains("No drift found: every installed package"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn brew_drift_reports_taps_and_whalebrew_images() {
    // GitHub issue #436.
    let brew = r#"#!/bin/sh
case "$*" in
  "leaves --installed-on-request"|"list --cask") ;;
  tap) printf 'homebrew/cask\nhomebrew/core\nme/tools\ntw93/tap\nuser/known\n' ;;
  *) exit 1 ;;
esac
"#;
    let (code, stdout, stderr) = run_drift(
        brew,
        "[brew]\ntaps = [\"User/Known\"]\nbrews = [\"tw93/tap/mole\"]\nwhalebrew = [\"whalebrew/wget\"]\n",
        &[(
            "whalebrew",
            "#!/bin/sh\nprintf 'COMMAND  IMAGE\\nwget  whalebrew/wget\\njq  ghcr.io/me/jq:1.7\\n'\n",
        )],
    );
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.contains("Taps (1):\n  me/tools  manul brew install tap me/tools\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "Whalebrew images (1):\n  ghcr.io/me/jq:1.7  manul brew install whalebrew ghcr.io/me/jq:1.7\n"
        ),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn brew_drift_rejects_extra_arguments_and_requires_brew() {
    let dir = tempfile::tempdir().unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", dir.path())
        .args(["brew", "drift", "cask"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage: manul brew"));
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", dir.path())
        .args(["brew", "drift"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("brew is not installed"));
}
