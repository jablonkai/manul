//! Checks for the shared `manul()` sandbox and for argument-validation
//! failure branches that must never reach an external tool.

use super::*;
use std::path::Path;

#[test]
fn default_command_uses_a_sandboxed_home_and_config_dir() {
    let output = manul().args(["config", "--path"]).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    assert!(
        Path::new(&path).starts_with(env!("CARGO_TARGET_TMPDIR")),
        "config path escaped the sandbox: {path}"
    );
    if let Some(real_home) = std::env::var_os("HOME") {
        assert!(!Path::new(&path).starts_with(Path::new(&real_home).join(".config")));
    }
}

#[test]
fn each_command_gets_a_fresh_home() {
    let home = |command: &Command| {
        command
            .get_envs()
            .find(|(key, _)| *key == "HOME")
            .and_then(|(_, value)| value.map(ToOwned::to_owned))
            .unwrap()
    };
    assert_ne!(home(&manul()), home(&manul()));
}

#[test]
fn sandbox_is_removed_when_the_command_is_dropped() {
    let command = manul();
    let home = command.home();
    let tools = command.tools();
    assert!(home.is_dir() && tools.is_dir());
    drop(command);
    assert!(!home.exists(), "sandbox HOME leaked: {}", home.display());
    assert!(
        !tools.exists(),
        "sandbox tools dir leaked: {}",
        tools.display()
    );
}

#[test]
fn default_path_is_an_empty_tools_dir() {
    let command = manul();
    let path = command
        .get_envs()
        .find(|(key, _)| *key == "PATH")
        .and_then(|(_, value)| value.map(ToOwned::to_owned))
        .unwrap();
    assert_eq!(Path::new(&path), command.tools());
    assert_eq!(std::fs::read_dir(command.tools()).unwrap().count(), 0);
}

#[test]
fn host_variables_are_removed_from_the_sandbox() {
    let command = manul();
    for var in [
        "VISUAL",
        "EDITOR",
        "MANUL_INIT_SYSTEM_PATH",
        "PIPX_HOME",
        "NO_COLOR",
        "COLORTERM",
    ] {
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == var && value.is_none()),
            "{var} leaks into the sandbox"
        );
    }
}

#[cfg(unix)]
#[test]
fn brew_install_rejects_option_shaped_packages_without_running_brew() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let log = dir.path().join("brew.log");
    make_executable(
        &bin.join("brew"),
        &format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display()),
    );

    for args in [
        &["brew", "install", "--force"][..],
        &["brew", "install", "cask", "--appdir=/tmp"],
        &["brew", "install", "--brew", "-v"],
    ] {
        let output = manul().env("PATH", &bin).args(args).output().unwrap();
        assert!(!output.status.success(), "{args:?} succeeded");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("invalid package name") || stderr.contains("usage:"),
            "{args:?}: {stderr}"
        );
    }
    assert!(!log.exists(), "brew was invoked");
}

#[test]
fn agents_prune_rejects_unknown_arguments() {
    let output = manul()
        .args(["agents", "prune", "--bogus"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown argument --bogus"), "{stderr}");
    assert!(stderr.contains("usage: manul agents prune"), "{stderr}");
}

#[test]
fn agents_prune_refuses_to_run_without_home() {
    let config = tempfile::tempdir().unwrap();
    for home in ["", "relative", "/"] {
        let output = manul()
            .env("HOME", home)
            .env("MANUL_CONFIG_DIR", config.path())
            .args(["agents", "prune"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "HOME={home:?} succeeded");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("$HOME"), "HOME={home:?}: {stderr}");
    }
}

#[cfg(unix)]
#[test]
fn fake_tools_can_run_at_once_while_other_tests_start_processes() {
    // On Linux a tool cannot be executed while any process holds it open for
    // writing, and a concurrently forked child briefly holds every descriptor
    // of this process.
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        for thread in 0..8 {
            let dir = dir.path();
            scope.spawn(move || {
                for i in 0..25 {
                    let tool = dir.join(format!("tool-{thread}-{i}"));
                    make_executable(&tool, "#!/bin/sh\nexit 0\n");
                    let status = Command::new(&tool).status();
                    assert!(
                        status.as_ref().is_ok_and(|s| s.success()),
                        "{}: {status:?}",
                        tool.display()
                    );
                }
            });
        }
    });
}
