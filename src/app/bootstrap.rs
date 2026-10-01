use crate::app::App;
use crate::app::paths::{append_line_once, contains_line};
use crate::app::steps::configured_step_disabled;
use crate::config::home_dir;
use crate::runner::{ResultKind, RunResult, have};
use std::env;
use std::path::PathBuf;
use std::process::Command;

impl App {
    pub(crate) fn init(&mut self, chezmoi_repo: Option<&str>) {
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("init", e);
                return;
            }
        };
        let mut paths = vec![
            home.join(".local/bin"),
            home.join(".cargo/bin"),
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
            self.config.flutter_dir.join("bin"),
        ];
        if let Some(current) = env::var_os("PATH") {
            paths.extend(env::split_paths(&current));
        }
        if let Ok(path) = env::join_paths(paths) {
            // manul is single-threaded, so no other thread can concurrently
            // read or mutate the process environment.
            unsafe { env::set_var("PATH", path) };
        }
        if cfg!(target_os = "macos") {
            if Command::new("xcode-select")
                .arg("-p")
                .status()
                .is_ok_and(|s| s.success())
            {
                self.runner
                    .skip("install Xcode Command Line Tools", "already installed");
            } else {
                self.runner.command(
                    "install Xcode Command Line Tools",
                    "xcode-select",
                    ["--install"],
                );
            }
        }
        if have("brew") {
            self.runner.skip("install Homebrew", "already installed");
        } else {
            self.install_script_env(
                "homebrew",
                "Homebrew",
                "https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh",
                &[],
                &[("NONINTERACTIVE", "1")],
            );
        }
        // Dotfiles first, so a chezmoi-managed config.toml (reloaded after
        // apply) drives the remaining installs and steps.
        self.chezmoi_init(chezmoi_repo);
        if !have("rustup") {
            self.install_script_args("rustup", "Rust toolchain", "https://sh.rustup.rs", &["-y"]);
        }
        if !self.config.cargo_tools.is_empty() || self.config.cargo_update_all {
            if !have("cargo") {
                self.runner
                    .skip("install cargo-update", "cargo not installed");
            } else if have("cargo-install-update") {
                self.runner
                    .skip("install cargo-update", "already installed");
            } else {
                self.runner
                    .command("install cargo-update", "cargo", ["install", "cargo-update"]);
            }
        }
        if have("android") {
            self.runner.skip("install Android CLI", "already installed");
        } else {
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
            self.install_script(
                "android",
                "Android CLI",
                &format!("https://dl.google.com/android/cli/latest/{os}_{arch}/install.sh"),
            );
        }
        if have("android") {
            self.runner.command("android init", "android", ["init"]);
            let mut args = vec!["sdk".to_owned(), "install".to_owned()];
            args.extend(self.config.android_sdk_packages.clone());
            self.runner.command("android sdk install", "android", args);
        }
        for entry in self.config.init_brew_formulas.clone() {
            if let Some((cmd, package)) = entry.split_once('|')
                && !have(cmd)
            {
                self.runner.command(
                    format!("brew install {package}"),
                    "brew",
                    ["install", package],
                );
            }
        }
        for entry in self.config.init_brew_casks.clone() {
            if let Some((cmd, package)) = entry.split_once('|')
                && !have(cmd)
            {
                self.runner.command(
                    format!("brew install --cask {package}"),
                    "brew",
                    ["install", "--cask", package],
                );
            }
        }
        // mise is only needed by the opt-in `mise-projects` step.
        if !configured_step_disabled(&self.config, "mise-projects") {
            self.ensure("mise", "mise", "brew", &["install", "mise"]);
        }
        self.brew_install();
        for entry in self.config.rtk_agents.clone() {
            let parts: Vec<_> = entry.split('|').collect();
            if parts.len() == 3 && have(parts[1]) {
                let mut args = vec!["init"];
                args.extend(parts[2].split_whitespace());
                self.runner
                    .command(format!("rtk init → {}", parts[0]), "rtk", args);
            }
        }
        if have("gen-ai") {
            self.runner
                .skip("install Picsart gen-ai CLI", "already installed");
        } else {
            self.install_script(
                "gen-ai",
                "Picsart gen-ai CLI",
                "https://picsart.com/gen-ai-cli/install.sh",
            );
        }
        if have("npm") {
            self.npm_tools(false);
        }
        if have("pipx") && !have("markitdown") {
            self.runner.command(
                "pipx install markitdown[all]",
                "pipx",
                ["install", "markitdown[all]"],
            );
        }
        if !have("flutter") {
            self.install_flutter();
        } else {
            self.runner.skip("install Flutter SDK", "already installed");
        }
        if self.config.flutter_dir.join("bin/flutter").is_file() {
            let line = format!(
                "export PATH=\"{}/bin:$PATH\"",
                self.config.flutter_dir.display()
            );
            let zprofile = home.join(".zprofile");
            if self.runner.dry_run {
                match contains_line(&zprofile, &line) {
                    Ok(true) => {}
                    Ok(false) => {
                        let detail = format!("would append `{line}` to {}", zprofile.display());
                        println!("[dry-run] update ~/.zprofile — {detail}");
                        self.runner.results.push(RunResult {
                            kind: ResultKind::DryRun,
                            label: "update ~/.zprofile".into(),
                            detail,
                        });
                    }
                    Err(e) => self.runner.fail("update ~/.zprofile", e),
                }
            } else if let Err(e) = append_line_once(&zprofile, &line) {
                self.runner.fail("update ~/.zprofile", e);
            }
        }
        if home.join(".sdkman/bin/sdkman-init.sh").is_file() {
            self.runner.skip("install SDKMAN", "already installed");
        } else {
            self.install_script("sdkman", "SDKMAN", "https://get.sdkman.io");
        }
        self.xcode(false);
    }
    fn ensure(&mut self, command: &str, label: &str, installer: &str, args: &[&str]) {
        if have(command) {
            self.runner
                .skip(format!("install {label}"), "already installed");
        } else {
            self.runner
                .command(format!("install {label}"), installer, args);
        }
    }
}
