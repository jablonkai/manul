use super::*;
#[cfg(unix)]
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::fs;

/// Fake `curl`: logs the downloaded URL and writes an installer script that
/// records its own URL, arguments and `NONINTERACTIVE` when run.
#[cfg(unix)]
const FAKE_CURL: &str = r#"#!/bin/sh
out=""; prev=""; url=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  case "$a" in https://*) url="$a" ;; esac
  prev="$a"
done
printf 'curl %s\n' "$url" >> "$MANUL_TEST_LOG"
printf 'echo "ran %s args=$* NONINTERACTIVE=$NONINTERACTIVE" >> "$MANUL_TEST_LOG"\n' "$url" > "$out"
"#;

/// Fake `bash`: the installer is expected over stdin, never as a path, so
/// only a bare `-n` (syntax-check stdin) or `-s -- <args>` (run stdin) is
/// accepted, both with `/bin/sh`; no host bash or installer is ever reached.
#[cfg(unix)]
const FAKE_BASH: &str = "#!/bin/sh\ncase \"$*\" in\n  -n) exec /bin/sh -n ;;\n  '-s --'*) exec /bin/sh \"$@\" ;;\nesac\necho \"fake bash: unexpected args: $*\" >&2\nexit 97\n";

/// The installer script [`FAKE_CURL`] writes for `url`.
#[cfg(unix)]
fn installer_body(url: &str) -> String {
    format!("echo \"ran {url} args=$* NONINTERACTIVE=$NONINTERACTIVE\" >> \"$MANUL_TEST_LOG\"\n")
}

#[cfg(unix)]
fn android_url() -> String {
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    format!("https://dl.google.com/android/cli/latest/{os}_{arch}/install.sh")
}

/// Every remote installer `init` runs: (pin label, summary label, URL).
#[cfg(unix)]
fn installers() -> Vec<(&'static str, &'static str, String)> {
    vec![
        (
            "homebrew",
            "Homebrew",
            "https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh".into(),
        ),
        ("rustup", "Rust toolchain", "https://sh.rustup.rs".into()),
        ("android", "Android CLI", android_url()),
        (
            "gen-ai",
            "Picsart gen-ai CLI",
            "https://picsart.com/gen-ai-cli/install.sh".into(),
        ),
        ("sdkman", "SDKMAN", "https://get.sdkman.io".into()),
    ]
}

/// A real (non-dry-run) `init` against a temp HOME and a `PATH` holding only
/// fakes; `MANUL_INIT_SYSTEM_PATH` keeps the host's Homebrew directories out.
/// Each installer is pinned to the checksum of the script its own URL yields,
/// so a pin label paired with the wrong URL fails the checksum check.
#[cfg(unix)]
#[test]
fn init_runs_each_pinned_installer_with_isolated_tools() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("curl"), FAKE_CURL);
    make_executable(&bin.join("bash"), FAKE_BASH);
    make_executable(&bin.join("xcode-select"), "#!/bin/sh\nexit 0\n");
    let pins: Vec<String> = installers()
        .iter()
        .map(|(pin, _, url)| {
            format!(
                "\"{pin}|{:x}\"",
                Sha256::digest(installer_body(url).as_bytes())
            )
        })
        .collect();
    fs::write(
        config.join("config.toml"),
        format!(
            "init_brew_formulas = []\ninit_brew_casks = []\npin_sha256 = [{}]\n",
            pins.join(", ")
        ),
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("MANUL_INIT_SYSTEM_PATH", "")
        .env("HOME", &home)
        .env("PATH", &bin)
        .env_remove("HOMEBREW_PREFIX")
        .env_remove("NONINTERACTIVE")
        .current_dir(dir.path())
        // `--skip` wins over `--only`, so no update step runs after init.
        .args(["init", "--skip", "flutter,xcode", "--only", "xcode"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let log = fs::read_to_string(&log).unwrap_or_default();
    assert!(output.status.success(), "{stdout}\n{log}");
    assert!(!stdout.contains("checksum mismatch"), "{stdout}");

    let curls: Vec<&str> = log.lines().filter(|l| l.starts_with("curl ")).collect();
    let expected: Vec<String> = installers()
        .iter()
        .map(|(_, _, url)| format!("curl {url}"))
        .collect();
    assert_eq!(curls, expected, "{log}");
    for (_, label, url) in installers() {
        assert!(stdout.contains(&format!("✓ install {label}")), "{stdout}");
        let ran = log
            .lines()
            .find(|l| l.starts_with(&format!("ran {url} ")))
            .unwrap_or_else(|| panic!("{url} installer did not run:\n{log}"));
        match label {
            "Homebrew" => assert!(ran.ends_with("args= NONINTERACTIVE=1"), "{ran}"),
            "Rust toolchain" => assert!(ran.ends_with("args=-y NONINTERACTIVE="), "{ran}"),
            _ => assert!(ran.ends_with("args= NONINTERACTIVE="), "{ran}"),
        }
    }
    if cfg!(target_os = "macos") {
        assert!(
            stdout.contains("install Xcode Command Line Tools — already installed"),
            "{stdout}"
        );
    }
    assert!(!home.join(".zprofile").exists());
}

/// Without `brew` on `PATH`, `init`'s brew formula/cask installs and the
/// brew-backed `install mise` are skipped instead of run (issue #281).
#[cfg(unix)]
#[test]
fn init_skips_brew_actions_when_brew_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("config.toml"),
        "init_brew_formulas = [\"manul-no-such-cmd|some-formula\"]\n\
         init_brew_casks = [\"manul-no-such-app|some-cask\"]\n\
         steps = [{ id = \"mise-projects\", enabled = true }]\n",
    )
    .unwrap();

    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_INIT_SYSTEM_PATH", "")
        .env("HOME", &home)
        .env("PATH", &bin)
        .current_dir(dir.path())
        .args([
            "--dry-run",
            "init",
            "--skip",
            "flutter,xcode",
            "--only",
            "xcode",
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    for label in [
        "brew install some-formula",
        "brew install --cask some-cask",
        "install mise",
    ] {
        assert!(
            stdout.contains(&format!("{label} — Homebrew not installed")),
            "{stdout}"
        );
    }
    assert!(!stdout.contains("[dry-run] brew install"), "{stdout}");
}

/// A real `init --skip <skip>` without Homebrew against a temp `HOME` whose
/// `PATH` holds fake installers plus `tools` (name, script). Returns the
/// output, the fakes' log and the sandbox directory (`{root}` in `config` and
/// in the scripts).
#[cfg(unix)]
fn run_init(
    config_toml: &str,
    args: &[&str],
    tools: &[(&str, &str)],
) -> (std::process::Output, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().display().to_string();
    let home = dir.path().join("home");
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    let log = dir.path().join("commands.log");
    for d in [&home, &bin, &config] {
        fs::create_dir_all(d).unwrap();
    }
    make_executable(&bin.join("curl"), FAKE_CURL);
    make_executable(&bin.join("bash"), FAKE_BASH);
    make_executable(&bin.join("xcode-select"), "#!/bin/sh\nexit 0\n");
    for (name, script) in tools {
        make_executable(&bin.join(name), &script.replace("{root}", &root));
    }
    fs::write(
        config.join("config.toml"),
        config_toml.replace("{root}", &root),
    )
    .unwrap();
    let output = manul()
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_LOG", &log)
        .env("MANUL_INIT_SYSTEM_PATH", "")
        .env("HOME", &home)
        .env("PATH", &bin)
        .current_dir(dir.path())
        .args(["--only", "xcode", "init"])
        .args(args)
        .output()
        .unwrap();
    let log = fs::read_to_string(&log).unwrap_or_default();
    (output, log, dir)
}

#[cfg(unix)]
#[test]
fn init_skips_rtk_wiring_once_when_rtk_is_missing() {
    let config = "init_brew_formulas = []\ninit_brew_casks = []\n";
    let args = ["--skip", "flutter,xcode"];
    let agents = [("claude", "#!/bin/sh\n"), ("codex", "#!/bin/sh\n")];
    let (output, log, _dir) = run_init(config, &args, &agents);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}\n{log}");
    assert_eq!(
        stdout.matches("⊘ rtk init — rtk not installed").count(),
        1,
        "{stdout}"
    );
    assert!(!stdout.contains("rtk init →"), "{stdout}");

    let rtk = "#!/bin/sh\nprintf 'rtk %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n";
    let (output, log, _dir) = run_init(config, &args, &[agents[0], agents[1], ("rtk", rtk)]);
    assert!(output.status.success(), "{log}");
    let calls: Vec<&str> = log.lines().filter(|l| l.starts_with("rtk ")).collect();
    assert_eq!(
        calls,
        [
            "rtk init --global --auto-patch",
            "rtk init --codex --global"
        ]
    );
}

#[cfg(unix)]
#[test]
fn init_runs_android_sdk_install_only_with_configured_packages() {
    let android = "#!/bin/sh\nprintf 'android %s\\n' \"$*\" >> \"$MANUL_TEST_LOG\"\n";
    for (packages, expected) in [
        ("[]", &["android init"][..]),
        (
            "[\"platform-tools\"]",
            &["android init", "android sdk install platform-tools"],
        ),
    ] {
        let (output, log, _dir) = run_init(
            &format!(
                "init_brew_formulas = []\ninit_brew_casks = []\nandroid_sdk_packages = {packages}\n"
            ),
            &["--skip", "flutter,xcode"],
            &[("android", android)],
        );
        assert!(output.status.success(), "{log}");
        let calls: Vec<&str> = log.lines().filter(|l| l.starts_with("android ")).collect();
        assert_eq!(calls, expected);
    }
}

/// A `flutter_dir` from the chezmoi-managed config.toml is on `PATH` for the
/// rest of the same run, so the `flutter` step after `init` upgrades its SDK.
#[cfg(unix)]
#[test]
fn init_finds_flutter_in_the_directory_of_the_reloaded_config() {
    let chezmoi = r#"#!/bin/sh
case "$1" in
  source-path) echo '{root}/chezmoi-source' ;;
  init)
    /bin/mkdir -p '{root}/sdk/flutter/bin'
    echo '#!/bin/sh' > '{root}/sdk/flutter/bin/flutter'
    echo 'echo "flutter $*" >> "$MANUL_TEST_LOG"' >> '{root}/sdk/flutter/bin/flutter'
    /bin/chmod 755 '{root}/sdk/flutter/bin/flutter'
    printf 'init_brew_formulas = []\ninit_brew_casks = []\nflutter_dir = "{root}/sdk/flutter"\n' > "$MANUL_CONFIG_DIR/config.toml"
    ;;
esac
"#;
    let (output, log, _dir) = run_init(
        "init_brew_formulas = []\ninit_brew_casks = []\nflutter_dir = \"{root}/old/flutter\"\n",
        &[
            "--skip",
            "xcode",
            "--only",
            "flutter",
            "--chezmoi-repo",
            "user/dotfiles",
        ],
        &[("chezmoi", chezmoi)],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}\n{log}");
    assert!(stdout.contains("reloaded manul configuration"), "{stdout}");
    assert!(
        stdout.contains("install Flutter SDK — already installed"),
        "{stdout}"
    );
    assert!(log.contains("flutter upgrade"), "{stdout}\n{log}");
}
