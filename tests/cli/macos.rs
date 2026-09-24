use super::*;

/// Runs the `macos` step against a fake `softwareupdate` that logs its argv,
/// prints `listing` (to stderr, as the real tool partly does) and exits with
/// `code`.
#[cfg(unix)]
fn run_macos_step(listing: &str, code: i32, extra_args: &[&str]) -> (std::process::Output, String) {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    let listing_path = dir.path().join("listing");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::write(&listing_path, listing).unwrap();
    make_executable(
        &bin.join("softwareupdate"),
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n\
             while IFS= read -r line; do printf '%s\\n' \"$line\" >&2; done < \"{}\"\n\
             exit {code}\n",
            listing_path.display()
        ),
    );
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("PATH", &bin)
        .args(["--only", "macos"])
        .args(extra_args)
        .output()
        .unwrap();
    (output, fs::read_to_string(log).unwrap_or_default())
}

#[cfg(unix)]
#[test]
fn macos_summarizes_pending_updates_without_installing() {
    let (output, log) = run_macos_step(
        "Software Update found the following new or updated software:\n\
         * Label: macOS Sonoma 14.5-23F79\n\
         \tTitle: macOS Sonoma 14.5, Version: 14.5, Recommended: YES, Action: restart,\n\
         * Label: Safari17.5VenturaAuto-17.5\n\
         \tTitle: Safari, Version: 17.5, Recommended: YES,\n",
        0,
        &[],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert_eq!(log, "-l\n");
    assert!(
        stdout.contains("macOS: 2 update(s) pending (1 require restart)"),
        "{stdout}"
    );
    assert!(stdout.contains("  - macOS Sonoma 14.5-23F79 — macOS Sonoma 14.5 [restart]"));
    assert!(stdout.contains("  - Safari17.5VenturaAuto-17.5 — Safari"));
    assert!(stdout.contains("softwareupdate -i -a"));
    assert!(!stdout.contains("Recommended: YES"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn macos_reports_no_pending_updates() {
    let (output, _) = run_macos_step("No new software available.\n", 0, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("macOS: no updates pending"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn macos_dry_run_prints_the_command_without_running_it() {
    let (output, log) = run_macos_step("", 0, &["--dry-run"]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(log.is_empty(), "{log}");
    assert!(stdout.contains("[dry-run] $ softwareupdate -l"), "{stdout}");
    assert!(!stdout.contains("macOS:"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn macos_records_a_failing_softwareupdate() {
    let (output, _) = run_macos_step("Cannot reach the update server\n", 1, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!output.status.success(), "{stdout}");
    assert!(
        stdout.contains("Cannot reach the update server"),
        "{stdout}"
    );
    assert!(stdout.contains("1 failed"), "{stdout}");
    assert!(!stdout.contains("macOS:"), "{stdout}");
}
