use crate::app::App;
use crate::app::paths::{append_line_once, contains_line};
use crate::app::pins::{ANDROID, GEN_AI, HOMEBREW, RUSTUP, SDKMAN};
use crate::app::steps::configured_step_disabled;
use crate::config::home_dir;
use crate::runner::have;
use std::env;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Private environment variable replacing the system tool directories `init`
/// puts on `PATH` ([`DEFAULT_SYSTEM_PATHS`]) with a `PATH`-style list; an
/// empty value adds none. Tests use it to keep host tools out of reach.
const INIT_SYSTEM_PATH_ENV: &str = "MANUL_INIT_SYSTEM_PATH";

/// Where Homebrew (Apple silicon, Intel, then Linux) puts the tools `init`
/// installs.
const DEFAULT_SYSTEM_PATHS: [&str; 3] = [
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
];

/// The `PATH` `init` runs with: `~/.local/bin`, `~/.cargo/bin`, the system
/// directories (`system` when set, else [`DEFAULT_SYSTEM_PATHS`] plus the
/// per-user Linux Homebrew `~/.linuxbrew/bin`) and the Flutter SDK, ahead of
/// the inherited `current` `PATH`.
fn init_path(
    home: &Path,
    flutter_dir: &Path,
    system: Option<&OsStr>,
    current: Option<&OsStr>,
) -> Vec<PathBuf> {
    let mut paths = vec![home.join(".local/bin"), home.join(".cargo/bin")];
    match system {
        Some(system) => {
            paths.extend(env::split_paths(system).filter(|p| !p.as_os_str().is_empty()))
        }
        None => {
            paths.extend(DEFAULT_SYSTEM_PATHS.iter().map(PathBuf::from));
            paths.push(home.join(".linuxbrew/bin"));
        }
    }
    paths.push(flutter_dir.join("bin"));
    if let Some(current) = current {
        paths.extend(env::split_paths(current));
    }
    paths
}

/// Sets the process `PATH` to [`init_path`] for `flutter_dir`.
fn set_init_path(home: &Path, flutter_dir: &Path, inherited: Option<&OsStr>) {
    let system = env::var_os(INIT_SYSTEM_PATH_ENV);
    let paths = init_path(home, flutter_dir, system.as_deref(), inherited);
    if let Ok(path) = env::join_paths(paths) {
        // manul is single-threaded, so no other thread can concurrently
        // read or mutate the process environment.
        unsafe { env::set_var("PATH", path) };
    }
}

impl App {
    /// Bootstraps the toolchain. Sub-actions that belong to a step listed in
    /// `skip` (`--skip`) are recorded as skipped instead of run: an explicit
    /// `--skip` wins over everything else.
    pub(crate) fn init(&mut self, chezmoi_repo: Option<&str>, skip: &[String]) {
        let skipped = |id: &str| skip.iter().any(|s| s == id);
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.fail("init", e);
                return;
            }
        };
        let inherited_path = env::var_os("PATH");
        let flutter_dir = self.config.flutter_dir.clone();
        set_init_path(&home, &flutter_dir, inherited_path.as_deref());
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
            self.install_remote(&HOMEBREW, &[], &[("NONINTERACTIVE", "1")]);
        }
        // Dotfiles first, so a chezmoi-managed config.toml (reloaded after
        // apply) drives the remaining installs and steps.
        if skipped("chezmoi") {
            self.skip_init_action("chezmoi init", "chezmoi");
        } else {
            self.chezmoi_init(chezmoi_repo);
            // The reloaded configuration may name another Flutter directory.
            if self.config.flutter_dir != flutter_dir {
                set_init_path(&home, &self.config.flutter_dir, inherited_path.as_deref());
            }
        }
        if skipped("rust") {
            self.skip_init_action("install Rust toolchain", "rust");
        } else if !have("rustup") {
            self.install_remote(&RUSTUP, &["-y"], &[]);
        }
        if !self.config.cargo_tools.is_empty() || self.config.cargo_update_all {
            if skipped("cargo-tools") {
                self.skip_init_action("install cargo-update", "cargo-tools");
            } else if !have("cargo") {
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
        if skipped("android") {
            self.skip_init_action("install Android CLI", "android");
        } else if have("android") {
            self.runner.skip("install Android CLI", "already installed");
        } else {
            self.install_remote(&ANDROID, &[], &[]);
        }
        if !skipped("android") && have("android") {
            self.runner.command("android init", "android", ["init"]);
            if !self.config.android_sdk_packages.is_empty() {
                let mut args = vec!["sdk".to_owned(), "install".to_owned()];
                args.extend(self.config.android_sdk_packages.clone());
                self.runner.command("android sdk install", "android", args);
            }
        }
        let formulas = self.config.init_brew_formulas.clone();
        let casks = self.config.init_brew_casks.clone();
        let missing = |entries: &[String]| -> Vec<String> {
            entries
                .iter()
                .filter_map(|entry| entry.split_once('|'))
                .filter(|(cmd, _)| !have(cmd))
                .map(|(_, package)| package.to_owned())
                .collect()
        };
        let brew = have("brew");
        for package in missing(&formulas) {
            let label = format!("brew install {package}");
            if brew {
                self.runner.command(label, "brew", ["install", &package]);
            } else {
                self.runner.skip(label, "Homebrew not installed");
            }
        }
        for package in missing(&casks) {
            let label = format!("brew install --cask {package}");
            if brew {
                self.runner
                    .command(label, "brew", ["install", "--cask", &package]);
            } else {
                self.runner.skip(label, "Homebrew not installed");
            }
        }
        // mise is only needed by the opt-in `mise-projects` step.
        if skipped("mise-projects") {
            self.skip_init_action("install mise", "mise-projects");
        } else if !configured_step_disabled(&self.config, "mise-projects") {
            if !have("mise") && !have("brew") {
                self.runner.skip("install mise", "Homebrew not installed");
            } else {
                self.ensure("mise", "mise", "brew", &["install", "mise"]);
            }
        }
        if skipped("brew-install") {
            self.skip_init_action("install configured Homebrew packages", "brew-install");
        } else {
            self.brew_install();
        }
        let rtk_agents: Vec<String> = self
            .config
            .rtk_agents
            .iter()
            .filter(|entry| entry.split('|').nth(1).is_some_and(have))
            .cloned()
            .collect();
        // A dry run has not installed rtk yet, so it still previews the wiring.
        if !rtk_agents.is_empty() && !self.runner.dry_run && !have("rtk") {
            self.runner.skip("rtk init", "rtk not installed");
        } else {
            for entry in rtk_agents {
                let parts: Vec<_> = entry.split('|').collect();
                if parts.len() == 3 {
                    let mut args = vec!["init"];
                    args.extend(parts[2].split_whitespace());
                    self.runner
                        .command(format!("rtk init → {}", parts[0]), "rtk", args);
                }
            }
        }
        if have("gen-ai") {
            self.runner
                .skip("install Picsart gen-ai CLI", "already installed");
        } else {
            self.install_remote(&GEN_AI, &[], &[]);
        }
        if skipped("npm-tools") {
            self.skip_init_action("install npm tools", "npm-tools");
        } else if have("npm") {
            self.npm_tools(false);
        }
        if skipped("pipx") {
            self.skip_init_action("pipx install markitdown[all]", "pipx");
        } else if have("pipx") && !have("markitdown") {
            self.runner.command(
                "pipx install markitdown[all]",
                "pipx",
                ["install", "markitdown[all]"],
            );
        }
        if skipped("flutter") {
            self.skip_init_action("install Flutter SDK", "flutter");
        } else if !have("flutter") {
            self.install_flutter();
        } else {
            self.runner.skip("install Flutter SDK", "already installed");
        }
        if !skipped("flutter") && self.config.flutter_dir.join("bin/flutter").is_file() {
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
                        self.runner.dry_run_result("update ~/.zprofile", detail);
                    }
                    Err(e) => self.runner.fail("update ~/.zprofile", e),
                }
            } else if let Err(e) = append_line_once(&zprofile, &line) {
                self.runner.fail("update ~/.zprofile", e);
            }
        }
        if skipped("sdk") {
            self.skip_init_action("install SDKMAN", "sdk");
        } else if home.join(".sdkman/bin/sdkman-init.sh").is_file() {
            self.runner.skip("install SDKMAN", "already installed");
        } else {
            self.install_remote(&SDKMAN, &[], &[]);
        }
        if skipped("xcode") {
            self.skip_init_action("install/select Xcode", "xcode");
        } else {
            self.xcode(false);
        }
    }
    /// Records an `init` sub-action as skipped because its step is in `--skip`.
    fn skip_init_action(&mut self, label: &str, id: &str) {
        self.runner.skip(label, format!("skipped (--skip {id})"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_path_defaults_to_homebrew_dirs_ahead_of_current_path() {
        let paths = init_path(
            Path::new("/h"),
            Path::new("/f"),
            None,
            Some(OsStr::new("/usr/bin")),
        );
        let expected: Vec<PathBuf> = [
            "/h/.local/bin",
            "/h/.cargo/bin",
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/home/linuxbrew/.linuxbrew/bin",
            "/h/.linuxbrew/bin",
            "/f/bin",
            "/usr/bin",
        ]
        .iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(paths, expected);
    }

    #[test]
    fn init_path_system_override_replaces_or_drops_homebrew_dirs() {
        let paths = init_path(Path::new("/h"), Path::new("/f"), Some(OsStr::new("")), None);
        let expected: Vec<PathBuf> = ["/h/.local/bin", "/h/.cargo/bin", "/f/bin"]
            .iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(paths, expected);

        let paths = init_path(
            Path::new("/h"),
            Path::new("/f"),
            Some(OsStr::new("/a:/b")),
            None,
        );
        assert_eq!(paths[2..4], [PathBuf::from("/a"), PathBuf::from("/b")]);
        assert!(!paths.iter().any(|p| p.starts_with("/opt/homebrew")));
        assert!(!paths.iter().any(|p| p.ends_with(".linuxbrew/bin")));
    }
}
