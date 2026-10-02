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
  "outdated --formula --quiet")
    printf 'old\n'
    exit 0
    ;;
  "outdated --cask --quiet")
    printf 'old-app\n'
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
    let summary = stdout.split("\nSummary\n").nth(1).unwrap();
    assert!(summary.contains("Brew installed: fresh (formula)"));
    assert!(summary.contains("Brew upgraded: old, old-app"));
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
        "#!/bin/sh\nif [ \"$1\" = --list-extensions ]; then printf 'editorconfig.editorconfig\\n'; exit 0; fi\nprintf 'code %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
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
        "[brew]\ntaps=[]\nbrews=[]\ncasks=[]\nmas=[\"497799835\"]\nvscode=[\"editorconfig.editorconfig\"]\nwhalebrew=[\"whalebrew/wget\"]\n",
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
    assert!(commands.contains("code --install-extension editorconfig.editorconfig --force"));
    assert!(commands.contains("docker pull whalebrew/wget"));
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
