use super::*;

/// Runs the `self` step from a copy of the binary configured as the installed
/// `manul_install_path`, with fake `curl` (answering GitHub's latest-release
/// API with `release_json`, or failing when it is `None`) and fake `cargo`
/// (logging its argv and "building" a replacement binary).
#[cfg(unix)]
fn run_self_step(release_json: Option<&str>, extra_args: &[&str], bad_build: bool) -> SelfStep {
    let envs: &[(&str, &str)] = if bad_build {
        &[("FAKE_BAD_BUILD", "1")]
    } else {
        &[]
    };
    run_self_step_env(release_json, extra_args, envs)
}

/// The body of the fake manul that the fake `cargo` builds (after a
/// `VERSION=` line). It logs its private handoff environment and argv, creates
/// the startup marker unless FAKE_CHILD_IGNORES_MARKER is set, and exits with
/// FAKE_CHILD_EXIT.
#[cfg(unix)]
const FAKE_CHILD: &str = "if [ \"$1\" = --version ]; then echo \"manul $VERSION\"; exit 0; fi\n\
printf 'child guard=%s\\n' \"$MANUL_SELF_UPDATE_GUARD\" >> \"$MANUL_TEST_LOG\"\n\
printf 'child marker=%s\\n' \"$MANUL_SELF_UPDATE_MARKER\" >> \"$MANUL_TEST_LOG\"\n\
for arg in \"$@\"; do printf 'child arg <%s>\\n' \"$arg\" >> \"$MANUL_TEST_LOG\"; done\n\
[ -n \"$FAKE_CHILD_IGNORES_MARKER\" ] || : > \"$MANUL_SELF_UPDATE_MARKER\"\n\
exit \"${FAKE_CHILD_EXIT:-0}\"\n";

#[cfg(unix)]
fn run_self_step_env(
    release_json: Option<&str>,
    extra_args: &[&str],
    envs: &[(&str, &str)],
) -> SelfStep {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let bin = root.join("bin");
    let config = root.join("config");
    let install = root.join("install");
    let log = root.join("commands.log");
    for d in [&bin, &config, &install] {
        fs::create_dir_all(d).unwrap();
    }
    let installed = install.join("manul");
    fs::copy(env!("CARGO_BIN_EXE_manul"), &installed).unwrap();
    let original = fs::read(&installed).unwrap();
    fs::write(
        config.join("config.toml"),
        format!(
            "manul_repo = \"example/manul\"\nmanul_install_path = \"{}\"\n",
            installed.display()
        ),
    )
    .unwrap();
    // The fake curl logs its argv and any config read from stdin (`-K -`),
    // and answers like `-w "\n%{http_code}"`: FAKE_HTTP_STATUS (default 200)
    // after the body, or a failure without a body when FAKE_RELEASE is unset.
    make_executable(
        &bin.join("curl"),
        "#!/bin/sh\nprintf 'curl %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         case \" $* \" in *' -K - '*) printf 'curl stdin %s\\n' \"$(/bin/cat)\" >> \"$MANUL_TEST_LOG\" ;; esac\n\
         for arg; do url=$arg; done\n\
         case \"$url\" in */releases/assets/*)\n\
           f=\"$FAKE_ASSET_DIR/${url##*/}\"\n\
           if [ -n \"$FAKE_ASSET_DIR\" ] && [ -f \"$f\" ]; then /bin/cat \"$f\"; printf '\\n200'; exit 0; fi\n\
           echo 'curl: (22) asset 404' >&2; printf '\\n404'; exit 22 ;;\n\
         esac\n\
         if [ -z \"$FAKE_RELEASE\" ]; then echo 'curl: (6) no such host' >&2; printf '\\n%s' \"${FAKE_HTTP_STATUS:-000}\"; exit 22; fi\n\
         printf '%s\\n%s' \"$FAKE_RELEASE\" \"${FAKE_HTTP_STATUS:-200}\"\n",
    );
    // The fake gh answers `gh api` per FAKE_GH: `ok` prints FAKE_RELEASE,
    // `404` fails like a missing/inaccessible release, `401` like an expired
    // login, `502` like a GitHub outage, anything else like an
    // unauthenticated gh (manul then falls back to curl).
    // `gh release download` copies FAKE_ASSET_DIR/1 (the binary) or /2 (a
    // `.sha256` pattern) into `--dir` under the pattern's name.
    // `gh attestation verify` fails with FAKE_ATTESTATION_ERROR when that is
    // set; the repository's visibility is FAKE_PRIVATE, unreadable when unset.
    make_executable(
        &bin.join("gh"),
        "#!/bin/sh\nprintf 'gh %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         if [ \"$1\" = release ]; then\n\
           while [ \"$#\" -gt 0 ]; do\n\
             case \"$1\" in\n\
               --dir) dir=\"$2\" ;;\n\
               --pattern) case \"$2\" in *.sha256) id=2 ;; *) id=1 ;; esac\n\
                 /bin/cp \"$FAKE_ASSET_DIR/$id\" \"$dir/$2\" || exit 1 ;;\n\
             esac\n\
             shift\n\
           done\n\
           exit 0\n\
         fi\n\
         if [ \"$1\" = attestation ]; then\n\
           [ -z \"$FAKE_ATTESTATION_ERROR\" ] || { echo \"$FAKE_ATTESTATION_ERROR\" >&2; exit 1; }\n\
           exit 0\n\
         fi\n\
         case \"$*\" in *' --jq .private')\n\
           [ -n \"$FAKE_PRIVATE\" ] || exit 1\n\
           echo \"$FAKE_PRIVATE\"; exit 0 ;;\n\
         esac\n\
         case \"$FAKE_GH\" in\n\
           ok) printf '%s' \"$FAKE_RELEASE\" ;;\n\
           404) echo 'gh: Not Found (HTTP 404)' >&2; exit 1 ;;\n\
           401) echo 'gh: Bad credentials (HTTP 401)' >&2; exit 1 ;;\n\
           502) echo 'gh: Server Error (HTTP 502)' >&2; exit 1 ;;\n\
           *) echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4 ;;\n\
         esac\n",
    );
    // The fake build reports the requested tag's version unless
    // FAKE_BAD_BUILD asks for a binary that fails verification.
    make_executable(
        &bin.join("cargo"),
        "#!/bin/sh\nprintf 'cargo %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
         while [ \"$#\" -gt 0 ]; do\n\
           case \"$1\" in --tag) tag=\"$2\" ;; --root) root=\"$2\" ;; esac\n\
           shift\n\
         done\n\
         /bin/mkdir -p \"$root/bin\"\n\
         version=\"${tag#v}\"\n\
         [ -z \"$FAKE_BAD_BUILD\" ] || version=0.0.0\n\
         printf '#!/bin/sh\\nVERSION=%s\\n' \"$version\" > \"$root/bin/manul\"\n\
         /bin/cat \"$FAKE_CHILD_SCRIPT\" >> \"$root/bin/manul\"\n\
         /bin/chmod 755 \"$root/bin/manul\"\n",
    );
    // The fake rustc reports FAKE_RUSTC, or is unavailable when it is unset.
    make_executable(
        &bin.join("rustc"),
        "#!/bin/sh\n[ -n \"$FAKE_RUSTC\" ] || exit 1\nprintf 'rustc %s\\n' \"$FAKE_RUSTC\"\n",
    );
    let child = root.join("fake-child.sh");
    fs::write(&child, FAKE_CHILD).unwrap();
    let mut cmd = sandboxed(&installed);
    cmd.env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("FAKE_CHILD_SCRIPT", &child)
        .env("PATH", &bin)
        .args(["--only", "self"])
        .args(extra_args)
        .envs(envs.iter().copied());
    if let Some(json) = release_json {
        cmd.env("FAKE_RELEASE", json);
    }
    let output = output_when_free(&mut cmd);
    let log = fs::read_to_string(log).unwrap_or_default();
    let after = fs::read(&installed).unwrap();
    let changed = if after == original {
        "unchanged".to_owned()
    } else {
        String::from_utf8_lossy(&after).into_owned()
    };
    let mut entries: Vec<String> = fs::read_dir(&install)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    let backup = match fs::read(install.join("manul.bak")) {
        Ok(bytes) if bytes == original => "original".to_owned(),
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => "none".to_owned(),
    };
    SelfStep {
        output,
        log,
        installed: changed,
        backup,
        entries,
    }
}

#[cfg(unix)]
struct SelfStep {
    output: std::process::Output,
    log: String,
    installed: String,
    backup: String,
    entries: Vec<String>,
}

#[cfg(unix)]
fn release_json(tag: &str) -> String {
    format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[]}}"#)
}

#[cfg(unix)]
#[test]
fn self_update_skips_build_when_latest_release_is_not_newer() {
    for tag in [format!("v{}", env!("CARGO_PKG_VERSION")), "v0.0.1".into()] {
        let SelfStep {
            output,
            log,
            installed,
            ..
        } = run_self_step(Some(&release_json(&tag)), &[], false);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}");
        assert!(stdout.contains("up to date"), "{stdout}");
        assert!(
            log.contains("https://api.github.com/repos/example/manul/releases/latest"),
            "{log}"
        );
        assert!(!log.contains("cargo"), "{log}");
        assert_eq!(installed, "unchanged");
    }
}

#[cfg(unix)]
#[test]
fn self_update_builds_newer_stable_release_tag() {
    let step = run_self_step(Some(&release_json("v999.10.0")), &[], false);
    assert!(
        step.output.status.success(),
        "{}",
        String::from_utf8_lossy(&step.output.stdout)
    );
    assert!(
        step.log
            .contains("cargo install --git https://github.com/example/manul.git --tag v999.10.0"),
        "{}",
        step.log
    );
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
    assert_eq!(step.backup, "original");
    assert_eq!(step.entries, ["manul", "manul.bak"]);
    // The run continues under the new binary with the private guard.
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(stdout.contains("restarting the updated binary"), "{stdout}");
    // The parent's own work is summarized before the restart (#262).
    let summary = stdout.find("Summary").unwrap_or_else(|| panic!("{stdout}"));
    assert!(summary < stdout.find("restarting").unwrap(), "{stdout}");
    assert!(step.log.contains("child guard=1\n"), "{}", step.log);
    assert_eq!(child_args(&step.log), ["--only", "self"]);
    assert_marker_cleaned(&step.log);
}

/// The argv the handed-off fake manul logged, in order.
#[cfg(unix)]
fn child_args(log: &str) -> Vec<&str> {
    log.lines()
        .filter_map(|line| line.strip_prefix("child arg <")?.strip_suffix('>'))
        .collect()
}

/// Asserts the child received a private marker path and that it is gone.
#[cfg(unix)]
fn assert_marker_cleaned(log: &str) {
    let marker = log
        .lines()
        .find_map(|line| line.strip_prefix("child marker="))
        .unwrap_or_else(|| panic!("no marker in {log}"));
    assert!(!marker.is_empty(), "{log}");
    assert!(!std::path::Path::new(marker).exists(), "{marker}");
    assert!(
        !std::path::Path::new(marker).parent().unwrap().exists(),
        "{marker}"
    );
}

#[cfg(unix)]
#[test]
fn self_update_handoff_preserves_arguments_exactly() {
    let step = run_self_step(
        Some(&release_json("v999.10.0")),
        &["--skip=brew-doctor", "-s", "macos,rust", "--", "self"],
        false,
    );
    assert!(step.output.status.success());
    assert_eq!(
        child_args(&step.log),
        [
            "--only",
            "self",
            "--skip=brew-doctor",
            "-s",
            "macos,rust",
            "--",
            "self"
        ]
    );
}

#[cfg(unix)]
#[test]
fn self_update_propagates_child_failures_after_startup_without_rollback() {
    let step = run_self_step_env(
        Some(&release_json("v999.10.0")),
        &[],
        &[("FAKE_CHILD_EXIT", "7")],
    );
    let stderr = String::from_utf8_lossy(&step.output.stderr);
    assert_eq!(step.output.status.code(), Some(7), "{stderr}");
    assert!(!stderr.contains("restoring"), "{stderr}");
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
    assert_eq!(step.backup, "original");
    assert_marker_cleaned(&step.log);
}

#[cfg(unix)]
#[test]
fn self_update_rolls_back_and_runs_previous_version_once_on_startup_failure() {
    for code in ["3", "0"] {
        let step = run_self_step_env(
            Some(&release_json("v999.10.0")),
            &[],
            &[
                ("FAKE_CHILD_EXIT", code),
                ("FAKE_CHILD_IGNORES_MARKER", "1"),
            ],
        );
        let stdout = String::from_utf8_lossy(&step.output.stdout);
        let stderr = String::from_utf8_lossy(&step.output.stderr);
        assert!(!step.output.status.success(), "{stdout}\n{stderr}");
        assert!(stderr.contains("updated manul failed to start"), "{stderr}");
        assert!(
            stderr.contains("restoring the previous version"),
            "{stderr}"
        );
        assert!(stdout.contains("restored previous version"), "{stdout}");
        // The restored binary ran once, under the guard: it resumed after
        // `self` (no second release query or build) and printed its summary.
        assert!(stdout.contains("no steps ran"), "{stdout}");
        assert_eq!(step.log.matches("curl ").count(), 1, "{}", step.log);
        assert_eq!(step.log.matches("cargo ").count(), 1, "{}", step.log);
        assert_eq!(step.log.matches("child guard=").count(), 1, "{}", step.log);
        assert_eq!(step.installed, "unchanged");
        assert_eq!(step.backup, "original");
        assert_eq!(step.entries, ["manul", "manul.bak"]);
        assert_marker_cleaned(&step.log);
    }
}

#[cfg(unix)]
#[test]
fn self_update_guard_skips_self_and_marks_successful_startup() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("started");
    let marker_str = marker.to_str().unwrap();
    let step = run_self_step_env(
        Some(&release_json("v999.10.0")),
        &[],
        &[
            ("MANUL_SELF_UPDATE_GUARD", "1"),
            ("MANUL_SELF_UPDATE_MARKER", marker_str),
        ],
    );
    assert!(step.output.status.success());
    assert!(step.log.is_empty(), "{}", step.log);
    assert_eq!(step.installed, "unchanged");
    assert!(marker.exists());
    // Invalid arguments are a startup failure: no marker is written.
    fs::remove_file(&marker).unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("MANUL_SELF_UPDATE_MARKER", &marker)
        .arg("--bogus")
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn self_update_handoff_env_is_not_inherited_by_spawned_commands() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let log = dir.path().join("commands.log");
    let marker = dir.path().join("started");
    fs::create_dir_all(&bin).unwrap();
    make_executable(
        &bin.join("cargo"),
        "#!/bin/sh\nprintf 'cargo guard=<%s> marker=<%s>\\n' \
         \"$MANUL_SELF_UPDATE_GUARD\" \"$MANUL_SELF_UPDATE_MARKER\" >> \"$MANUL_TEST_LOG\"\n",
    );
    make_executable(&bin.join("cargo-install-update"), "#!/bin/sh\nexit 0\n");
    fs::write(
        dir.path().join("config.toml"),
        "[cargo]\ntools = [\"cargo-edit\"]\n",
    )
    .unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .env("MANUL_SELF_UPDATE_GUARD", "1")
        .env("MANUL_SELF_UPDATE_MARKER", &marker)
        .args(["--only", "cargo-tools"])
        .output()
        .unwrap();
    let log = fs::read_to_string(log).unwrap_or_default();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(marker.exists());
    assert!(log.contains("cargo guard=<> marker=<>"), "{log}");
    assert!(!log.contains("guard=<1>"), "{log}");
}

/// GitHub issue #262: a resumed process neither repeats the parent's
/// registration prompt nor the work the guard reports as done.
#[cfg(unix)]
#[test]
fn self_update_resume_carries_run_state_and_skips_auto_register() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap();
    let bin = root.join("bin");
    let config = root.join("config");
    let project = root.join("project");
    let log = root.join("commands.log");
    for d in [&bin, &config, &project] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(
        &bin.join("chezmoi"),
        "#!/bin/sh\nprintf 'chezmoi %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n",
    );
    fs::write(config.join("config.toml"), "auto_register = \"always\"\n").unwrap();
    fs::write(project.join(".manul.conf"), "SKILL_GROUPS=(base)\n").unwrap();
    for guard in ["1,chezmoi", "1,brew,xcode,chezmoi"] {
        let output = manul()
            .current_dir(&project)
            .env("MANUL_CONFIG_DIR", &config)
            .env("MANUL_TEST_LOG", &log)
            .env("HOME", &root)
            .env("PATH", &bin)
            .env("MANUL_SELF_UPDATE_GUARD", guard)
            .env_remove("MANUL_SELF_UPDATE_MARKER")
            .args(["--only", "chezmoi"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{stdout}");
        assert!(
            stdout.contains("initialized and applied by init"),
            "{stdout}"
        );
        assert!(!stdout.contains("regist"), "{stdout}");
        assert!(!config.join("projects").exists());
        assert!(fs::read_to_string(&log).unwrap_or_default().is_empty());
    }
    // Without the guard the same invocation registers the project.
    let output = manul()
        .current_dir(&project)
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("HOME", &root)
        .env("PATH", &bin)
        .env_remove("MANUL_SELF_UPDATE_GUARD")
        .env_remove("MANUL_SELF_UPDATE_MARKER")
        .args(["--only", "chezmoi"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("registered project"), "{stdout}");
    assert!(
        !stdout.contains("initialized and applied by init"),
        "{stdout}"
    );
}

#[cfg(unix)]
#[test]
fn self_update_marker_never_truncates_an_existing_path() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("precious");
    let link = dir.path().join("link");
    fs::write(&target, "keep").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    for marker in [&target, &link] {
        let output = manul()
            .env("MANUL_CONFIG_DIR", dir.path())
            .env("MANUL_SELF_UPDATE_MARKER", marker)
            .args(["--dry-run", "--only", "cleanup"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{stderr}");
        assert!(stderr.contains("startup marker"), "{stderr}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
    }
}

#[cfg(unix)]
#[test]
fn self_update_rejects_unverified_build_without_touching_install() {
    let step = run_self_step(Some(&release_json("v999.10.0")), &[], true);
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(!step.output.status.success(), "{stdout}");
    assert!(stdout.contains("install failed"), "{stdout}");
    assert_eq!(step.installed, "unchanged");
    assert_eq!(step.backup, "none");
    assert_eq!(step.entries, ["manul"]);
}

#[cfg(unix)]
#[test]
fn self_update_fails_without_touching_install_on_bad_release_metadata() {
    let draft = r#"{"tag_name":"v999.0.0","draft":true,"prerelease":false}"#;
    let prerelease = r#"{"tag_name":"v999.0.0","draft":false,"prerelease":true}"#;
    let malformed = release_json("v999.0.0-rc.1");
    for release in [
        None,
        Some(draft),
        Some(prerelease),
        Some(malformed.as_str()),
        Some("not json"),
    ] {
        let SelfStep {
            output,
            log,
            installed,
            ..
        } = run_self_step(release, &[], false);
        assert!(!output.status.success(), "{release:?}");
        assert!(!log.contains("cargo"), "{log}");
        assert_eq!(installed, "unchanged");
    }
}

#[cfg(unix)]
#[test]
fn self_update_dry_run_does_not_query_releases() {
    let SelfStep {
        output,
        log,
        installed,
        backup,
        entries,
    } = run_self_step(Some(&release_json("v999.0.0")), &["--dry-run"], false);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    match platform_asset_name() {
        Some(name) => {
            assert!(
                stdout.contains(&format!("would download {name}")),
                "{stdout}"
            );
            assert!(stdout.contains("verify its SHA-256"), "{stdout}");
        }
        None => assert!(stdout.contains("--tag <latest-release-tag>"), "{stdout}"),
    }
    assert!(log.is_empty(), "{log}");
    assert!(!stdout.contains("restarting"), "{stdout}");
    assert_eq!(installed, "unchanged");
    assert_eq!(backup, "none");
    assert_eq!(entries, ["manul"]);
}

#[cfg(unix)]
#[test]
fn self_update_skips_with_a_hint_when_release_metadata_is_not_accessible() {
    for (envs, hint) in [
        (vec![("FAKE_HTTP_STATUS", "404")], "gh auth login"),
        (
            vec![
                ("FAKE_HTTP_STATUS", "404"),
                ("GITHUB_TOKEN", "secret-token"),
            ],
            "GH_TOKEN/GITHUB_TOKEN can read",
        ),
        (vec![("FAKE_GH", "404")], "gh auth status"),
    ] {
        let SelfStep {
            output,
            log,
            installed,
            ..
        } = run_self_step_env(None, &[], &envs);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{envs:?}: {stdout}");
        assert!(stdout.contains("HTTP 404"), "{stdout}");
        assert!(stdout.contains(hint), "{stdout}");
        assert!(!stdout.contains("secret-token"), "{stdout}");
        assert!(!log.contains("cargo"), "{log}");
        assert_eq!(installed, "unchanged");
    }
}

#[cfg(unix)]
#[test]
fn self_update_does_not_leak_raw_curl_errors() {
    // An expected 404 is a clean skip without curl's own error line.
    let step = run_self_step_env(None, &[], &[("FAKE_HTTP_STATUS", "404")]);
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    let stderr = String::from_utf8_lossy(&step.output.stderr);
    assert!(step.output.status.success(), "{stdout}");
    assert!(stdout.contains("HTTP 404"), "{stdout}");
    assert!(!format!("{stdout}{stderr}").contains("curl: ("), "{stderr}");

    // Without an HTTP response curl's reason is part of the failure.
    let step = run_self_step_env(None, &[], &[]);
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    let stderr = String::from_utf8_lossy(&step.output.stderr);
    assert!(!step.output.status.success(), "{stdout}");
    assert!(stdout.contains("(curl: (6) no such host)"), "{stdout}");
    assert!(!stderr.contains("curl: ("), "{stderr}");
}

#[cfg(unix)]
#[test]
fn self_update_sends_token_only_through_curl_stdin_config() {
    for key in ["GH_TOKEN", "GITHUB_TOKEN"] {
        let release = release_json("v0.0.1");
        let step = run_self_step_env(Some(&release), &[], &[(key, "secret-token")]);
        let stdout = String::from_utf8_lossy(&step.output.stdout);
        assert!(step.output.status.success(), "{stdout}");
        assert!(stdout.contains("up to date"), "{stdout}");
        assert!(
            step.log
                .contains("curl stdin header = \"Authorization: Bearer secret-token\""),
            "{}",
            step.log
        );
        for line in step.log.lines().filter(|l| !l.starts_with("curl stdin ")) {
            assert!(!line.contains("secret-token"), "{line}");
        }
        // GitHub issue #258: `.curlrc` is ignored (`-q` first) while the
        // explicit `-K -` still delivers the header.
        for line in step.log.lines().filter(|l| l.starts_with("curl -")) {
            assert!(line.starts_with("curl -q "), "{line}");
        }
        assert!(step.log.contains(" -K - "), "{}", step.log);
        assert!(!stdout.contains("secret-token"), "{stdout}");
    }
    // Without a token nothing is read from stdin.
    let step = run_self_step(Some(&release_json("v0.0.1")), &[], false);
    assert!(!step.log.contains("-K"), "{}", step.log);
    assert!(!step.log.contains("curl stdin"), "{}", step.log);
}

#[cfg(unix)]
#[test]
fn self_update_prefers_an_authenticated_gh_for_release_lookup() {
    let release = release_json("v0.0.1");
    let step = run_self_step_env(Some(&release), &[], &[("FAKE_GH", "ok")]);
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(step.output.status.success(), "{stdout}");
    assert!(stdout.contains("up to date"), "{stdout}");
    assert!(
        step.log.contains(
            "gh api -H Accept: application/vnd.github+json repos/example/manul/releases/latest"
        ),
        "{}",
        step.log
    );
    assert!(!step.log.contains("curl"), "{}", step.log);
}

#[cfg(unix)]
#[test]
fn self_update_still_fails_on_other_release_lookup_errors() {
    let step = run_self_step_env(None, &[], &[("FAKE_HTTP_STATUS", "500")]);
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(!step.output.status.success(), "{stdout}");
    assert!(stdout.contains("HTTP 500"), "{stdout}");
    assert!(!step.log.contains("cargo"), "{}", step.log);
}

#[cfg(unix)]
#[test]
fn self_update_fails_clearly_when_rustc_is_older_than_msrv() {
    let step = run_self_step_env(
        Some(&release_json("v999.10.0")),
        &[],
        &[("FAKE_RUSTC", "1.0.0 (a59264b01 2015-05-13)")],
    );
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(!step.output.status.success(), "{stdout}");
    let msrv = env!("CARGO_PKG_RUST_VERSION");
    assert!(
        stdout.contains(&format!(
            "rustc 1.0.0 is older than manul's minimum supported Rust {msrv}"
        )),
        "{stdout}"
    );
    assert!(!step.log.contains("cargo"), "{}", step.log);
    assert_eq!(step.installed, "unchanged");
}

#[cfg(unix)]
#[test]
fn self_update_builds_when_rustc_meets_msrv() {
    let step = run_self_step_env(
        Some(&release_json("v999.10.0")),
        &[],
        &[("FAKE_RUSTC", "999.0.0 (abc 2099-01-01)")],
    );
    assert!(step.log.contains("cargo install"), "{}", step.log);
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
}

/// The release asset manul downloads on this platform (mirrors
/// `platform_asset_name` and the `release.yml` build matrix).
#[cfg(unix)]
fn platform_asset_name() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("manul-aarch64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("manul-x86_64-apple-darwin")
    } else if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        Some("manul-x86_64-unknown-linux-gnu")
    } else {
        None
    }
}

/// Release metadata for `tag` publishing `name` (asset id 1) and
/// `name.sha256` (asset id 2), plus a prebuilt fake manul for `tag` in a
/// fresh FAKE_ASSET_DIR whose checksum file hashes `checksum_of` (the binary
/// itself when `None`).
#[cfg(unix)]
fn asset_release(tag: &str, name: &str, checksum_of: Option<&[u8]>) -> (String, tempfile::TempDir) {
    use sha2::{Digest, Sha256};
    let api = "https://api.github.com/repos/example/manul/releases/assets";
    let json = format!(
        r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[
            {{"name":"{name}","url":"{api}/1"}},
            {{"name":"{name}.sha256","url":"{api}/2"}}]}}"#
    );
    let dir = tempfile::tempdir().unwrap();
    let binary = format!(
        "#!/bin/sh\nVERSION={}\n{FAKE_CHILD}",
        tag.trim_start_matches('v')
    );
    fs::write(dir.path().join("1"), &binary).unwrap();
    let hash = Sha256::digest(checksum_of.unwrap_or(binary.as_bytes()));
    fs::write(dir.path().join("2"), format!("{hash:x}  {name}\n")).unwrap();
    (json, dir)
}

#[cfg(unix)]
#[test]
fn self_update_installs_the_verified_release_asset_without_cargo() {
    let Some(name) = platform_asset_name() else {
        return;
    };
    let (release, assets) = asset_release("v999.10.0", name, None);
    let step = run_self_step_env(
        Some(&release),
        &[],
        &[
            ("FAKE_ASSET_DIR", assets.path().to_str().unwrap()),
            ("GH_TOKEN", "secret-token"),
        ],
    );
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(step.output.status.success(), "{stdout}");
    assert!(stdout.contains("SHA-256 verified"), "{stdout}");
    for id in [1, 2] {
        assert!(
            step.log.contains(&format!(
                "-H Accept: application/octet-stream -w \\n%{{http_code}} -K - \
                 https://api.github.com/repos/example/manul/releases/assets/{id}"
            )),
            "{}",
            step.log
        );
    }
    // The token reaches every download only through curl's stdin config.
    assert_eq!(
        step.log
            .matches("curl stdin header = \"Authorization: Bearer secret-token\"")
            .count(),
        3,
        "{}",
        step.log
    );
    for line in step.log.lines().filter(|l| !l.starts_with("curl stdin ")) {
        assert!(!line.contains("secret-token"), "{line}");
    }
    assert!(!step.log.contains("cargo "), "{}", step.log);
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
    assert_eq!(step.backup, "original");
    assert_eq!(step.entries, ["manul", "manul.bak"]);
    assert!(stdout.contains("restarting the updated binary"), "{stdout}");
    assert_marker_cleaned(&step.log);
}

#[cfg(unix)]
#[test]
fn self_update_downloads_the_release_asset_with_an_authenticated_gh() {
    let Some(name) = platform_asset_name() else {
        return;
    };
    let (release, assets) = asset_release("v999.10.0", name, None);
    let step = run_self_step_env(
        Some(&release),
        &[],
        &[
            ("FAKE_ASSET_DIR", assets.path().to_str().unwrap()),
            ("FAKE_GH", "ok"),
        ],
    );
    let stdout = String::from_utf8_lossy(&step.output.stdout);
    assert!(step.output.status.success(), "{stdout}");
    assert!(
        step.log
            .contains("gh release download v999.10.0 --repo example/manul --dir "),
        "{}",
        step.log
    );
    assert!(
        step.log
            .contains(&format!("--pattern {name} --pattern {name}.sha256")),
        "{}",
        step.log
    );
    // Only the release workflow is accepted as the attestation's signer,
    // spelled as in the release metadata: gh matches it case-sensitively.
    let verify = step
        .log
        .lines()
        .find(|line| line.starts_with("gh attestation verify "))
        .unwrap_or_else(|| panic!("{}", step.log));
    assert!(
        verify.ends_with(
            " --repo example/manul --signer-workflow example/manul/.github/workflows/release.yml"
        ),
        "{verify}"
    );
    assert!(!step.log.contains("curl"), "{}", step.log);
    assert!(!step.log.contains("cargo "), "{}", step.log);
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
}

/// A failed attestation check blocks the update unless the repository is known
/// to be private, where no attestation can be published.
#[cfg(unix)]
#[test]
fn self_update_fails_closed_when_the_attestation_is_not_verified() {
    let Some(name) = platform_asset_name() else {
        return;
    };
    let (release, assets) = asset_release("v999.10.0", name, None);
    for private in ["false", "", "true"] {
        let step = run_self_step_env(
            Some(&release),
            &[],
            &[
                ("FAKE_ASSET_DIR", assets.path().to_str().unwrap()),
                ("FAKE_GH", "ok"),
                ("FAKE_ATTESTATION_ERROR", "no attestations found"),
                ("FAKE_PRIVATE", private),
            ],
        );
        let stdout = String::from_utf8_lossy(&step.output.stdout);
        assert!(step.log.contains("gh attestation verify "), "{}", step.log);
        assert!(
            step.log.contains("repos/example/manul --jq .private"),
            "{}",
            step.log
        );
        assert!(!step.log.contains("curl"), "{}", step.log);
        assert!(!step.log.contains("cargo "), "{}", step.log);
        if private == "true" {
            assert!(step.output.status.success(), "{stdout}");
            assert!(
                stdout.contains(
                    "build provenance not verified: no verified attestation on a private \
                     repository (no attestations found)"
                ),
                "{stdout}"
            );
            assert!(
                step.installed.contains("VERSION=999.10.0"),
                "{}",
                step.installed
            );
        } else {
            assert!(!step.output.status.success(), "{private:?}: {stdout}");
            assert!(
                stdout.contains("build provenance verification failed: no attestations found"),
                "{private:?}: {stdout}"
            );
            assert!(!stdout.contains("restarting"), "{private:?}: {stdout}");
            assert_eq!(step.installed, "unchanged");
            assert_eq!(step.backup, "none");
            assert_eq!(step.entries, ["manul"]);
        }
    }
}

/// GitHub issue #398: only a missing gh login may downgrade to the curl
/// download without build provenance, and that is reported.
#[cfg(unix)]
#[test]
fn self_update_falls_back_to_curl_only_without_a_usable_gh_login() {
    let name = platform_asset_name().unwrap_or("manul-other");
    let (release, assets) = asset_release("v999.10.0", name, None);
    let run = |gh| {
        let dir = assets.path().to_str().unwrap();
        let envs = [("FAKE_ASSET_DIR", dir), ("FAKE_GH", gh)];
        let step = run_self_step_env(Some(&release), &[], &envs);
        let stdout = String::from_utf8_lossy(&step.output.stdout).into_owned();
        (step, stdout)
    };

    let (step, stdout) = run("502");
    assert!(!step.output.status.success(), "{stdout}");
    assert!(stdout.contains("HTTP 502"), "{stdout}");
    assert!(!step.log.contains("curl"), "{}", step.log);
    assert!(!step.log.contains("cargo "), "{}", step.log);
    assert_eq!(step.installed, "unchanged");

    if platform_asset_name().is_none() {
        return;
    }
    for (gh, reason) in [
        ("logged-out", "gh is not logged in"),
        ("401", "GitHub rejected the gh login (HTTP 401)"),
    ] {
        let (step, stdout) = run(gh);
        assert!(step.output.status.success(), "{stdout}");
        assert!(stdout.contains(&format!("warning: {reason}")), "{stdout}");
        assert!(
            stdout.contains(&format!("build provenance not verified: {reason}")),
            "{stdout}"
        );
        assert!(
            step.installed.contains("VERSION=999.10.0"),
            "{}",
            step.installed
        );
    }
}

#[cfg(unix)]
#[test]
fn self_update_rejects_a_release_asset_with_a_wrong_checksum() {
    let Some(name) = platform_asset_name() else {
        return;
    };
    let (release, assets) = asset_release("v999.10.0", name, Some(b"something else"));
    for gh in ["ok", "missing"] {
        let step = run_self_step_env(
            Some(&release),
            &[],
            &[
                ("FAKE_ASSET_DIR", assets.path().to_str().unwrap()),
                ("FAKE_GH", gh),
            ],
        );
        let stdout = String::from_utf8_lossy(&step.output.stdout);
        assert!(!step.output.status.success(), "{stdout}");
        assert!(stdout.contains("checksum mismatch"), "{stdout}");
        assert!(!stdout.contains("restarting"), "{stdout}");
        assert!(!step.log.contains("cargo "), "{}", step.log);
        assert_eq!(step.installed, "unchanged");
        assert_eq!(step.backup, "none");
        assert_eq!(step.entries, ["manul"]);
    }
}

#[cfg(unix)]
#[test]
fn self_update_builds_with_cargo_when_the_release_lacks_the_checksum() {
    let Some(name) = platform_asset_name() else {
        return;
    };
    let release = format!(
        r#"{{"tag_name":"v999.10.0","draft":false,"prerelease":false,"assets":[
            {{"name":"{name}","url":"https://api.github.com/repos/example/manul/releases/assets/1"}}]}}"#
    );
    let step = run_self_step(Some(&release), &[], false);
    assert!(step.output.status.success());
    assert!(!step.log.contains("releases/assets"), "{}", step.log);
    assert!(step.log.contains("cargo install --git"), "{}", step.log);
    assert!(
        step.installed.contains("VERSION=999.10.0"),
        "{}",
        step.installed
    );
}
