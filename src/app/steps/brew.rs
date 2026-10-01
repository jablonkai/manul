use crate::app::App;
use crate::runner::{BrewSummaryKind, have};
use std::collections::HashSet;
use std::ffi::OsString;
use std::process::{Command, Stdio};

/// A snapshot of everything Homebrew currently has installed, loaded once so
/// that checking many configured taps/formulae/casks against it costs no
/// additional `brew` subprocesses (see GitHub issue #123).
struct BrewInventory {
    taps: HashSet<String>,
    formulae: HashSet<String>,
    casks: HashSet<String>,
}

impl BrewInventory {
    /// Loads the full inventory via three `brew` invocations total,
    /// regardless of how many packages are configured. Returns `None` if any
    /// of them fails, so callers can fall back to the old per-item checks.
    fn load() -> Option<Self> {
        Some(Self {
            taps: brew_list_lines(["tap"])?,
            formulae: with_short_formula_names(brew_list_lines([
                "list",
                "--formula",
                "--full-name",
            ])?),
            casks: brew_list_lines(["list", "--cask"])?,
        })
    }
    /// In-memory approximation of `brew_item_installed`'s per-kind lookup.
    /// A miss is not authoritative for formulae/casks: listings omit aliases
    /// (`python3`, `gnupg2`) and tap-qualified cask names, so callers confirm
    /// misses with `installed` (GitHub issue #244).
    fn contains(&self, kind: &str, package: &str) -> bool {
        match kind {
            "tap" => self.taps.contains(package),
            "cask" => self.casks.contains(package),
            "brew" => self.formulae.contains(package),
            _ => self.formulae.contains(package) || self.casks.contains(package),
        }
    }
    /// Fast in-memory check, falling back to the per-item `brew list` check
    /// on a formula/cask miss so aliases and tap-qualified casks count as
    /// installed. `brew tap` output is exactly what the inventory holds, so
    /// a tap miss is final.
    fn installed(&self, kind: &str, package: &str) -> bool {
        self.contains(kind, package) || (kind != "tap" && brew_item_installed(kind, package))
    }
}

/// `brew list --formula --full-name` prints tap formulae as `user/tap/foo`,
/// while configured entries may use either that or the short `foo` (both of
/// which `brew list --formula <name>` accepts), so keep both spellings.
fn with_short_formula_names(formulae: HashSet<String>) -> HashSet<String> {
    let short: Vec<String> = formulae
        .iter()
        .filter_map(|name| name.rsplit_once('/').map(|(_, short)| short.to_owned()))
        .collect();
    formulae.into_iter().chain(short).collect()
}

fn brew_list_lines<const N: usize>(args: [&str; N]) -> Option<HashSet<String>> {
    let output = Command::new("brew").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

pub(crate) fn brew_item_installed(kind: &str, package: &str) -> bool {
    match kind {
        "tap" => Command::new("brew")
            .arg("tap")
            .output()
            .ok()
            .is_some_and(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|x| x == package)
            }),
        "cask" => brew_list_succeeds(["list", "--cask", package]),
        "brew" => brew_list_succeeds(["list", "--formula", package]),
        _ => {
            brew_list_succeeds(["list", "--formula", package])
                || brew_list_succeeds(["list", "--cask", package])
        }
    }
}

pub(crate) fn mas_app_installed(package: &str) -> bool {
    Command::new("mas")
        .args(["list", package])
        .output()
        .ok()
        .is_some_and(|output| output.status.success() && !output.stdout.is_empty())
}

pub(crate) fn vscode_extension_installed(extension: &str) -> bool {
    let extension = extension.split_once('@').map_or(extension, |(id, _)| id);
    Command::new("code")
        .arg("--list-extensions")
        .output()
        .ok()
        .is_some_and(|output| {
            output.status.success()
                && String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .any(|installed| installed.trim().eq_ignore_ascii_case(extension))
        })
}

pub(crate) fn whalebrew_installed_command(image: &str) -> Option<String> {
    let output = Command::new("whalebrew").arg("list").output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?, fields.next()?))
        })
        .find_map(|(command, installed_image)| {
            (installed_image == image).then(|| command.to_owned())
        })
}

fn brew_summary_item(kind: &str, package: &str) -> String {
    let kind = match kind {
        "tap" => "tap",
        "cask" => "cask",
        "mas" => "mas",
        "vscode" => "vscode",
        "whalebrew" => "whalebrew",
        _ => "formula",
    };
    format!("{package} ({kind})")
}

fn brew_outdated(casks: bool) -> Option<Vec<String>> {
    let kind = if casks { "--cask" } else { "--formula" };
    let output = Command::new("brew")
        .args(["outdated", kind, "--quiet"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let packages: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    Some(if packages.is_empty() {
        vec![if casks {
            "no outdated casks".to_owned()
        } else {
            "no outdated formulae".to_owned()
        }]
    } else {
        packages
    })
}

fn brew_list_succeeds<const N: usize>(args: [&str; N]) -> bool {
    Command::new("brew")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

impl App {
    pub(crate) fn brew_install(&mut self) {
        if self.brew_checked {
            return;
        }
        self.brew_checked = true;
        let mut configured: Vec<(&str, String)> = Vec::new();
        configured.extend(self.config.brew_taps.iter().cloned().map(|x| ("tap", x)));
        configured.extend(self.config.brew_brews.iter().cloned().map(|x| ("brew", x)));
        configured.extend(self.config.brew_casks.iter().cloned().map(|x| ("cask", x)));
        configured.extend(
            self.config
                .legacy_brew_packages
                .iter()
                .cloned()
                .map(|x| ("package", x)),
        );
        if !configured.is_empty() && !have("brew") {
            self.runner.skip("brew install", "Homebrew not installed");
        } else {
            // Load the tap/formula/cask inventory once and check every
            // configured entry against it in memory, instead of shelling out
            // to `brew` per item (see GitHub issue #123); only misses are
            // re-checked per item (issue #244). If the inventory
            // itself fails to load, fall back to the old per-item subprocess
            // checks so behavior/output is unchanged on error.
            let inventory = if configured.is_empty() {
                None
            } else {
                BrewInventory::load()
            };
            for (kind, package) in configured {
                let installed = match &inventory {
                    Some(inventory) => inventory.installed(kind, &package),
                    None => brew_item_installed(kind, &package),
                };
                if installed {
                    self.runner
                        .skip(format!("brew {kind} {package}"), "already installed");
                    self.runner.group_last_brew_result(
                        BrewSummaryKind::AlreadyInstalled,
                        [brew_summary_item(kind, &package)],
                    );
                    continue;
                }
                let args: Vec<&str> = match kind {
                    "tap" => vec!["tap", &package],
                    "brew" => vec!["install", "--formula", &package],
                    "cask" => vec!["install", "--cask", &package],
                    _ => vec!["install", &package],
                };
                self.runner
                    .command(format!("brew {kind} {package}"), "brew", args);
                self.runner.group_last_brew_result(
                    BrewSummaryKind::Installed,
                    [brew_summary_item(kind, &package)],
                );
            }
        }
        self.install_mas_apps();
        self.install_vscode_extensions();
        self.install_whalebrew_images();
    }
    fn install_mas_apps(&mut self) {
        if self.config.brew_mas.is_empty() {
            return;
        }
        if !have("mas") {
            self.runner.skip("mas apps", "mas CLI not installed");
            return;
        }
        for app in self.config.brew_mas.clone() {
            self.install_extra_item(
                "mas",
                &app,
                mas_app_installed(&app),
                "mas",
                ["install", app.as_str()],
            );
        }
    }
    fn install_vscode_extensions(&mut self) {
        if self.config.brew_vscode.is_empty() {
            return;
        }
        if !have("code") {
            self.runner
                .skip("VS Code extensions", "code CLI not installed");
            return;
        }
        for extension in self.config.brew_vscode.clone() {
            self.install_extra_item(
                "vscode",
                &extension,
                vscode_extension_installed(&extension),
                "code",
                ["--install-extension", extension.as_str()],
            );
        }
    }
    fn install_whalebrew_images(&mut self) {
        if self.config.brew_whalebrew.is_empty() {
            return;
        }
        if !have("whalebrew") {
            self.runner
                .skip("Whalebrew images", "whalebrew CLI not installed");
            return;
        }
        for image in self.config.brew_whalebrew.clone() {
            self.install_extra_item(
                "whalebrew",
                &image,
                whalebrew_installed_command(&image).is_some(),
                "whalebrew",
                ["install", image.as_str()],
            );
        }
    }
    fn install_extra_item<const N: usize>(
        &mut self,
        kind: &str,
        package: &str,
        installed: bool,
        program: &str,
        args: [&str; N],
    ) {
        if installed {
            self.runner
                .skip(format!("{kind} {package}"), "already installed");
            self.runner.group_last_brew_result(
                BrewSummaryKind::AlreadyInstalled,
                [brew_summary_item(kind, package)],
            );
        } else {
            self.runner
                .command(format!("{kind} {package}"), program, args);
            self.runner.group_last_brew_result(
                BrewSummaryKind::Installed,
                [brew_summary_item(kind, package)],
            );
        }
    }
    pub(crate) fn brew_upgrade(&mut self, casks: bool) {
        if !have("brew") {
            self.runner.skip(
                if casks { "brew casks" } else { "brew upgrade" },
                "Homebrew not installed",
            );
            return;
        }
        let args = if casks {
            vec!["upgrade", "--cask", "--yes", "--no-quit", "--verbose"]
        } else {
            vec!["upgrade", "--formula", "--yes", "--verbose"]
        };
        let outdated = if self.runner.dry_run {
            vec![if casks {
                "configured casks".to_owned()
            } else {
                "installed formulae".to_owned()
            }]
        } else {
            brew_outdated(casks).unwrap_or_else(|| {
                vec![if casks {
                    "casks (package list unavailable)".to_owned()
                } else {
                    "formulae (package list unavailable)".to_owned()
                }]
            })
        };
        self.runner.command_env(
            if casks { "brew casks" } else { "brew upgrade" },
            "brew",
            args,
            &[(
                OsString::from("HOMEBREW_NO_INSTALL_CLEANUP"),
                OsString::from("1"),
            )],
        );
        self.runner
            .group_last_brew_result(BrewSummaryKind::Upgraded, outdated);
    }
    pub(crate) fn brew_extra_update(&mut self, kind: &str) {
        let packages = match kind {
            "mas" => self.config.brew_mas.clone(),
            "vscode" => self.config.brew_vscode.clone(),
            "whalebrew" => self.config.brew_whalebrew.clone(),
            _ => return,
        };
        if packages.is_empty() {
            self.runner
                .skip_without_summary(format!("{kind} update"), "no packages configured");
            return;
        }
        let required = if kind == "vscode" { "code" } else { kind };
        if !have(required) {
            self.runner.skip(
                format!("{kind} update"),
                format!("{required} CLI not installed"),
            );
            return;
        }
        if kind == "whalebrew" && !have("docker") {
            self.runner
                .skip("whalebrew update", "docker CLI not installed");
            return;
        }
        for package in packages {
            let installed = match kind {
                "mas" => mas_app_installed(&package),
                "vscode" => vscode_extension_installed(&package),
                "whalebrew" => whalebrew_installed_command(&package).is_some(),
                _ => false,
            };
            if !installed {
                self.runner.skip(
                    format!("{kind} {package}"),
                    "not installed (run brew-install)",
                );
                continue;
            }
            match kind {
                "mas" => {
                    self.runner.command(
                        format!("mas update {package}"),
                        "mas",
                        ["update", package.as_str()],
                    );
                }
                "vscode" => {
                    self.runner.command(
                        format!("vscode update {package}"),
                        "code",
                        ["--install-extension", package.as_str(), "--force"],
                    );
                }
                "whalebrew" => {
                    self.runner.command(
                        format!("whalebrew update {package}"),
                        "docker",
                        ["pull", package.as_str()],
                    );
                }
                _ => unreachable!(),
            }
            self.runner.group_last_brew_result(
                BrewSummaryKind::Upgraded,
                [brew_summary_item(kind, &package)],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::{EnvVarGuard, PATH_ENV_LOCK, prepend_to_path};
    use crate::config::Config;
    use crate::runner::{ResultKind, Runner};
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    #[cfg(unix)]
    const FAKE_BREW_SCRIPT: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE_BREW_LOG"
case "$1" in
  tap)
    if [ -z "$2" ]; then
      if [ "$FAKE_BREW_FAIL_TAP" = "1" ]; then exit 1; fi
      printf '%s\n' $FAKE_BREW_TAPS
      exit 0
    fi
    exit 0
    ;;
  list)
    if [ "$2" = "--formula" ]; then
      if [ -z "$3" ] || [ "$3" = "--full-name" ]; then
        if [ "$FAKE_BREW_FAIL_FORMULA" = "1" ]; then exit 1; fi
        printf '%s\n' $FAKE_BREW_FORMULAE
        exit 0
      fi
      case " $FAKE_BREW_FORMULAE $FAKE_BREW_ALIASES " in
        *" $3 "*) exit 0 ;;
        *) exit 1 ;;
      esac
    elif [ "$2" = "--cask" ]; then
      if [ -z "$3" ]; then
        if [ "$FAKE_BREW_FAIL_CASK" = "1" ]; then exit 1; fi
        printf '%s\n' $FAKE_BREW_CASKS
        exit 0
      fi
      case " $FAKE_BREW_CASKS $FAKE_BREW_ALIASES " in
        *" $3 "*) exit 0 ;;
        *) exit 1 ;;
      esac
    fi
    exit 0
    ;;
  *)
    exit 0
    ;;
esac
"#;

    #[cfg(unix)]
    fn write_fake_brew(bin_dir: &Path) -> PathBuf {
        fs::create_dir_all(bin_dir).unwrap();
        let brew_path = bin_dir.join("brew");
        fs::write(&brew_path, FAKE_BREW_SCRIPT).unwrap();
        fs::set_permissions(&brew_path, fs::Permissions::from_mode(0o755)).unwrap();
        brew_path
    }

    #[test]
    fn inventory_matches_fully_qualified_and_short_tap_formula_names() {
        // GitHub issue #210: configured `user/tap/foo` must match the
        // inventory just like the per-item `brew list --formula` fallback.
        let inventory = BrewInventory {
            taps: HashSet::new(),
            formulae: with_short_formula_names(
                ["jq".to_owned(), "tw93/tap/mole".to_owned()].into(),
            ),
            casks: HashSet::new(),
        };
        assert!(inventory.contains("brew", "jq"));
        assert!(inventory.contains("brew", "tw93/tap/mole"));
        assert!(inventory.contains("brew", "mole"));
        assert!(inventory.contains("package", "tw93/tap/mole"));
        assert!(!inventory.contains("brew", "other/tap/mole"));
        assert!(!inventory.contains("brew", "tap/mole"));
    }

    #[cfg(unix)]
    #[test]
    fn brew_install_loads_inventory_once_regardless_of_package_count() {
        let _lock = PATH_ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_brew(&bin_dir);
        let log_path = dir.path().join("brew.log");
        fs::write(&log_path, "").unwrap();

        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_BREW_LOG", log_path.clone().into());
        let _taps = EnvVarGuard::set("FAKE_BREW_TAPS", "user/tap-a user/tap-b".into());
        let _formulae = EnvVarGuard::set("FAKE_BREW_FORMULAE", "already-formula".into());
        let _casks = EnvVarGuard::set("FAKE_BREW_CASKS", "already-cask".into());

        // Seven configured entries across all four kinds; a per-item
        // subprocess design would issue at least that many `brew` calls.
        let mut app = App {
            config: Config {
                brew_taps: vec![
                    "user/tap-a".into(),
                    "user/tap-b".into(),
                    "user/tap-c".into(),
                ],
                brew_brews: vec!["already-formula".into(), "missing-formula".into()],
                brew_casks: vec!["already-cask".into(), "missing-cask".into()],
                legacy_brew_packages: vec!["missing-legacy".into()],
                ..Config::default()
            },
            // dry_run: an actual install/tap for a missing item is only
            // recorded, never executed, so the log reflects only the
            // inventory-loading calls.
            runner: Runner::new(true),
            brew_checked: false,
            self_updated: false,
            xcode_done: false,
            chezmoi_done: false,
        };
        app.brew_install();

        // 3 inventory calls (tap, list --formula, list --cask), then one
        // confirming `brew list` per formula/cask miss (two for the legacy
        // entry); inventory hits and tap misses cost nothing extra.
        let log = fs::read_to_string(&log_path).unwrap();
        let invocations: Vec<&str> = log.lines().collect();
        assert_eq!(
            invocations,
            [
                "tap",
                "list --formula --full-name",
                "list --cask",
                "list --formula missing-formula",
                "list --cask missing-cask",
                "list --formula missing-legacy",
                "list --cask missing-legacy",
            ],
            "unexpected brew invocations:\n{log}"
        );

        let skipped: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::Skipped)
            .map(|r| r.label.as_str())
            .collect();
        assert!(skipped.iter().any(|l| l.contains("user/tap-a")));
        assert!(skipped.iter().any(|l| l.contains("user/tap-b")));
        assert!(skipped.iter().any(|l| l.contains("already-formula")));
        assert!(skipped.iter().any(|l| l.contains("already-cask")));

        let attempted: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::DryRun)
            .map(|r| r.label.as_str())
            .collect();
        assert!(attempted.iter().any(|l| l.contains("user/tap-c")));
        assert!(attempted.iter().any(|l| l.contains("missing-formula")));
        assert!(attempted.iter().any(|l| l.contains("missing-cask")));
        assert!(attempted.iter().any(|l| l.contains("missing-legacy")));
    }

    #[cfg(unix)]
    #[test]
    fn brew_install_falls_back_to_per_item_checks_when_inventory_load_fails() {
        let _lock = PATH_ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_brew(&bin_dir);
        let log_path = dir.path().join("brew.log");
        fs::write(&log_path, "").unwrap();

        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_BREW_LOG", log_path.clone().into());
        let _taps = EnvVarGuard::set("FAKE_BREW_TAPS", "user/tap-a".into());
        let _formulae = EnvVarGuard::set("FAKE_BREW_FORMULAE", "already-formula".into());
        let _casks = EnvVarGuard::set("FAKE_BREW_CASKS", "already-cask".into());
        // Simulate the inventory's formula listing failing; behavior must
        // still be correct via the old per-item fallback, just at the cost
        // of one subprocess call per configured item.
        let _fail = EnvVarGuard::set("FAKE_BREW_FAIL_FORMULA", "1".into());

        let mut app = App {
            config: Config {
                brew_taps: vec!["user/tap-a".into()],
                brew_brews: vec!["already-formula".into(), "missing-formula".into()],
                brew_casks: vec!["already-cask".into()],
                ..Config::default()
            },
            runner: Runner::new(true),
            brew_checked: false,
            self_updated: false,
            xcode_done: false,
            chezmoi_done: false,
        };
        app.brew_install();

        // 2 calls for the failed inventory-load attempt (tap, then the
        // failing formula listing short-circuits before the cask listing)
        // + 4 per-item fallback calls (one per configured entry) = 6.
        let log = fs::read_to_string(&log_path).unwrap();
        let invocations = log.lines().count();
        assert_eq!(
            invocations, 6,
            "expected the failed inventory load plus one fallback call per item, got:\n{log}"
        );

        let skipped: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::Skipped)
            .map(|r| r.label.as_str())
            .collect();
        assert!(skipped.iter().any(|l| l.contains("user/tap-a")));
        assert!(skipped.iter().any(|l| l.contains("already-formula")));
        assert!(skipped.iter().any(|l| l.contains("already-cask")));

        let attempted: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::DryRun)
            .map(|r| r.label.as_str())
            .collect();
        assert!(attempted.iter().any(|l| l.contains("missing-formula")));
    }

    #[cfg(unix)]
    #[test]
    fn brew_install_treats_aliases_and_tap_qualified_casks_as_installed() {
        // GitHub issue #244: `brew list` output omits formula aliases and
        // tap-qualified cask names, but `brew list --formula python3` and
        // `brew list --cask user/tap/foo` succeed.
        let _lock = PATH_ENV_LOCK.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_brew(&bin_dir);
        let log_path = dir.path().join("brew.log");
        fs::write(&log_path, "").unwrap();

        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_BREW_LOG", log_path.clone().into());
        let _taps = EnvVarGuard::set("FAKE_BREW_TAPS", "".into());
        let _formulae = EnvVarGuard::set("FAKE_BREW_FORMULAE", "python@3.14".into());
        let _casks = EnvVarGuard::set("FAKE_BREW_CASKS", "foo".into());
        let _aliases = EnvVarGuard::set("FAKE_BREW_ALIASES", "python3 user/tap/foo".into());

        let mut app = App {
            config: Config {
                brew_taps: Vec::new(),
                brew_brews: vec!["python3".into(), "missing-formula".into()],
                brew_casks: vec!["user/tap/foo".into()],
                ..Config::default()
            },
            runner: Runner::new(true),
            brew_checked: false,
            self_updated: false,
            xcode_done: false,
            chezmoi_done: false,
        };
        app.brew_install();

        let labels = |kind: ResultKind| -> Vec<String> {
            app.runner
                .results
                .iter()
                .filter(|r| r.kind == kind)
                .map(|r| r.label.clone())
                .collect()
        };
        let skipped = labels(ResultKind::Skipped);
        assert!(skipped.iter().any(|l| l.contains("python3")));
        assert!(skipped.iter().any(|l| l.contains("user/tap/foo")));
        let attempted = labels(ResultKind::DryRun);
        assert_eq!(attempted.len(), 1, "{attempted:?}");
        assert!(attempted[0].contains("missing-formula"));
    }
}
