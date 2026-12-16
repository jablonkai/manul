//! Steps that only drive one external tool: `pipx`, `gh-ext`, `android` and
//! `claude-md`.
#![cfg(unix)]

use super::*;
use std::path::PathBuf;

/// A sandboxed `HOME` and config dir with fake tools that log `<tool> <argv>`.
struct Fixture {
    _dir: tempfile::TempDir,
    bin: PathBuf,
    config: PathBuf,
    home: PathBuf,
    log: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let (bin, config, home, log) = (path("bin"), path("config"), path("home"), path("log"));
        for d in [&bin, &config, &home] {
            fs::create_dir(d).unwrap();
        }
        Self {
            _dir: dir,
            bin,
            config,
            home,
            log,
        }
    }

    /// Installs a fake `name` that logs its arguments and then runs `body`.
    fn tool(&self, name: &str, body: &str) {
        make_executable(
            &self.bin.join(name),
            &format!("#!/bin/sh\nprintf '{name} %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n{body}\n"),
        );
    }

    /// Runs manul and returns its success, stdout and the tool calls it made.
    fn run(&self, args: &[&str]) -> (bool, String, Vec<String>) {
        let _ = fs::remove_file(&self.log);
        let output = manul()
            .env("HOME", &self.home)
            .env("MANUL_CONFIG_DIR", &self.config)
            .env("MANUL_TEST_LOG", &self.log)
            .env("PATH", &self.bin)
            .args(args)
            .output()
            .unwrap();
        let log = fs::read_to_string(&self.log).unwrap_or_default();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            log.lines().map(str::to_owned).collect(),
        )
    }
}

#[test]
fn missing_tools_are_skipped() {
    let fixture = Fixture::new();
    for (step, skipped) in [
        ("pipx", "pipx upgrade-all (not installed)"),
        ("gh-ext", "gh extension upgrade --all (not installed)"),
        ("android", "android (android not installed)"),
        ("claude-md", "global CLAUDE.md (gh not installed)"),
    ] {
        let (ok, stdout, _) = fixture.run(&["--only", step]);
        assert!(ok, "{step}: {stdout}");
        assert!(stdout.contains(skipped), "{step}: {stdout}");
        assert!(
            stdout.contains("0 ok · 0 failed · 1 skipped"),
            "{step}: {stdout}"
        );
    }
}

#[test]
fn pipx_reinstalls_only_when_an_interpreter_is_missing() {
    let fixture = Fixture::new();
    fixture.tool("pipx", "[ \"$1\" != list ] || echo 'black 24.8.0'");
    let (ok, stdout, calls) = fixture.run(&["--only", "pipx"]);
    assert!(ok, "{stdout}");
    assert_eq!(calls, ["pipx list --short", "pipx upgrade-all"]);

    // pipx reports the broken venv on stderr and exits non-zero.
    let broken = "if [ \"$1\" = list ]; then\n\
                  echo 'package black has invalid interpreter /x/python3' >&2; exit 1\nfi";
    fixture.tool("pipx", broken);
    let (ok, stdout, calls) = fixture.run(&["--only", "pipx"]);
    assert!(ok, "{stdout}");
    assert_eq!(
        calls,
        [
            "pipx list --short",
            "pipx reinstall-all",
            "pipx upgrade-all"
        ]
    );
    let (ok, stdout, calls) = fixture.run(&["--dry-run", "--only", "pipx"]);
    assert!(ok, "{stdout}");
    assert_eq!(calls, ["pipx list --short"], "dry-run only queries");

    // A failed reinstall fails the run but does not prevent the upgrade.
    fixture.tool("pipx", &format!("{broken}\n[ \"$1\" != reinstall-all ]"));
    let (ok, stdout, calls) = fixture.run(&["--only", "pipx"]);
    assert!(!ok, "{stdout}");
    assert_eq!(calls.last().unwrap(), "pipx upgrade-all");
    assert!(stdout.contains("1 ok · 1 failed · 0 skipped"), "{stdout}");
}

#[test]
fn gh_extensions_are_upgraded_only_when_some_are_installed() {
    let fixture = Fixture::new();
    let (list, upgrade) = ("gh extension list", "gh extension upgrade --all");
    fixture.tool(
        "gh",
        "[ \"$2\" != list ] || printf 'gh dash\\tdlvhdr/gh-dash\\tv4.7.1\\n'",
    );
    let (ok, stdout, calls) = fixture.run(&["--only", "gh-ext"]);
    assert!(ok, "{stdout}");
    assert_eq!(calls, [list, upgrade]);
    assert!(
        stdout.contains("gh dash (dlvhdr/gh-dash, v4.7.1)"),
        "{stdout}"
    );
    let (ok, stdout, calls) = fixture.run(&["--dry-run", "--only", "gh-ext"]);
    assert!(ok, "{stdout}");
    assert!(calls.is_empty(), "{calls:?}");
    assert!(stdout.contains(upgrade), "{stdout}");

    fixture.tool("gh", "");
    let (ok, stdout, calls) = fixture.run(&["--only", "gh-ext"]);
    assert!(ok, "{stdout}");
    assert_eq!(calls, [list]);
    assert!(stdout.contains("no gh extensions installed"), "{stdout}");

    fixture.tool("gh", "exit 1");
    let (ok, stdout, calls) = fixture.run(&["--only", "gh-ext"]);
    assert!(!ok, "{stdout}");
    assert_eq!(calls, [list]);
    assert!(
        stdout.contains("gh extension list (exited with exit status: 1)"),
        "{stdout}"
    );
}

#[test]
fn android_updates_the_cli_then_the_sdk_packages() {
    let fixture = Fixture::new();
    let all = ["android update", "android sdk update"];
    fixture.tool("android", "");
    let (ok, stdout, calls) = fixture.run(&["--only", "android"]);
    assert!(ok, "{stdout}");
    assert_eq!(calls, all);
    let (ok, stdout, calls) = fixture.run(&["--dry-run", "--only", "android"]);
    assert!(ok, "{stdout}");
    assert!(calls.is_empty(), "{calls:?}");

    // A failed CLI update does not prevent the SDK update.
    fixture.tool("android", "[ \"$1\" != update ]");
    let (ok, stdout, calls) = fixture.run(&["--only", "android"]);
    assert!(!ok, "{stdout}");
    assert_eq!(calls, all);
    assert!(stdout.contains("1 ok · 1 failed · 0 skipped"), "{stdout}");
}

#[test]
fn claude_md_is_synced_and_local_edits_are_backed_up() {
    let fixture = Fixture::new();
    fs::write(
        fixture.config.join("config.toml"),
        "source_repo = \"o/r\"\nclaude_md_path = \"docs/CLAUDE.md\"\n",
    )
    .unwrap();
    let dest = fixture.home.join(".claude/CLAUDE.md");
    let backup = fixture.home.join(".claude/CLAUDE.md.bak");
    let read = |path: &PathBuf| fs::read_to_string(path).unwrap();

    fixture.tool("gh", "echo one");
    let (ok, stdout, _) = fixture.run(&["--dry-run", "--only", "claude-md"]);
    assert!(ok, "{stdout}");
    assert!(stdout.contains("would create"), "{stdout}");
    assert!(!dest.exists(), "dry-run must not write");

    let (ok, stdout, calls) = fixture.run(&["--only", "claude-md"]);
    assert!(ok, "{stdout}");
    assert_eq!(
        calls,
        ["gh api repos/o/r/contents/docs/CLAUDE.md -H Accept: application/vnd.github.raw+json"]
    );
    assert_eq!(read(&dest), "one\n");

    // Upstream changed, no local edit: nothing to back up.
    fixture.tool("gh", "echo two");
    let (ok, stdout, _) = fixture.run(&["--only", "claude-md"]);
    assert!(ok, "{stdout}");
    assert_eq!(read(&dest), "two\n");
    assert!(!backup.exists());

    fs::write(&dest, "mine\n").unwrap();
    let (ok, stdout, _) = fixture.run(&["--only", "claude-md"]);
    assert!(ok, "{stdout}");
    assert_eq!(read(&dest), "two\n");
    assert_eq!(read(&backup), "mine\n");

    // A failed download, even a partial one, leaves the file alone.
    fixture.tool("gh", "echo partial; echo 'HTTP 502' >&2; exit 1");
    let (ok, stdout, _) = fixture.run(&["--only", "claude-md"]);
    assert!(!ok, "{stdout}");
    assert!(stdout.contains("HTTP 502"), "{stdout}");
    assert_eq!(read(&dest), "two\n");
}
