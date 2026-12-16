//! The ordered step registry, step selection and per-step implementations.

pub(crate) mod agents;
pub(crate) mod brew;
mod cargo;
mod chezmoi;
mod cleanup;
pub(crate) mod flutter;
mod gh_ext;
mod macos;
mod mise;
mod npm;
mod pipx;
mod prune;
mod sdkman;
pub(crate) mod self_update;
pub(crate) mod skill_records;
pub(crate) mod skills;
mod uv;
mod xcode;

use crate::app::App;
use crate::config::Config;
use crate::runner::{Rgb, Runner, have};

#[derive(Clone, Copy)]
pub(crate) struct Step {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    /// The product's brand color for the step header; `None` keeps the
    /// default cyan (no product brand or no usable official color).
    pub(crate) color: Option<Rgb>,
}

// Official brand colors; a near-black official color is replaced by the
// product's documented lighter one so headers stay readable on dark terminals.
const HOMEBREW: Option<Rgb> = Some(Rgb(0xFB, 0xB0, 0x40));
const APP_STORE: Option<Rgb> = Some(Rgb(0x0D, 0x96, 0xF6));
const VSCODE: Option<Rgb> = Some(Rgb(0x00, 0x7A, 0xCC));
const DOCKER: Option<Rgb> = Some(Rgb(0x1D, 0x63, 0xED));
const ANDROID: Option<Rgb> = Some(Rgb(0x3D, 0xDC, 0x84));
const FLUTTER: Option<Rgb> = Some(Rgb(0x16, 0xB9, 0xFD));
const SDKMAN: Option<Rgb> = Some(Rgb(0xFB, 0x21, 0x27));
const XCODE: Option<Rgb> = Some(Rgb(0x14, 0x7E, 0xFB));
const RUST: Option<Rgb> = Some(Rgb(0xDE, 0xA5, 0x84));
const NPM: Option<Rgb> = Some(Rgb(0xCB, 0x38, 0x37));
const UV: Option<Rgb> = Some(Rgb(0xDE, 0x5F, 0xE9));
const PIPX: Option<Rgb> = Some(Rgb(0x2C, 0xFF, 0xAA));
const MISE: Option<Rgb> = Some(Rgb(0xED, 0x9F, 0xBC));
const GITHUB: Option<Rgb> = Some(Rgb(0xFF, 0xFF, 0xFF));
pub(crate) const CLAUDE: Option<Rgb> = Some(Rgb(0xD9, 0x77, 0x57));

pub(crate) const STEPS: &[Step] = &[
    Step {
        id: "self",
        title: "manul: self-update",
        color: None,
    },
    Step {
        id: "chezmoi",
        title: "Dotfiles: pull and apply managed configuration (chezmoi, opt-in)",
        color: None,
    },
    Step {
        id: "brew-install",
        title: "Packages: install all configured Homebrew and companion entries",
        color: HOMEBREW,
    },
    Step {
        id: "brew-update",
        title: "Homebrew: refresh metadata and show outdated packages",
        color: HOMEBREW,
    },
    Step {
        id: "brew-upgrade",
        title: "Homebrew: upgrade formulae",
        color: HOMEBREW,
    },
    Step {
        id: "brew-casks",
        title: "Homebrew: upgrade casks",
        color: HOMEBREW,
    },
    Step {
        id: "brew-mas",
        title: "Mac App Store: update configured apps",
        color: APP_STORE,
    },
    Step {
        id: "brew-vscode",
        title: "Visual Studio Code: update configured extensions",
        color: VSCODE,
    },
    Step {
        id: "brew-whalebrew",
        title: "Whalebrew: update configured images",
        color: DOCKER,
    },
    Step {
        id: "brew-autoremove",
        title: "Homebrew: remove orphaned dependencies",
        color: HOMEBREW,
    },
    Step {
        id: "brew-cleanup",
        title: "Homebrew: remove all cached downloads",
        color: HOMEBREW,
    },
    Step {
        id: "brew-doctor",
        title: "Homebrew: run diagnostic checks",
        color: HOMEBREW,
    },
    Step {
        id: "android",
        title: "Android: CLI update + SDK packages update",
        color: ANDROID,
    },
    Step {
        id: "android-skills",
        title: "Android skills: install/update via gh skill",
        color: ANDROID,
    },
    Step {
        id: "flutter",
        title: "Flutter: upgrade",
        color: FLUTTER,
    },
    Step {
        id: "sdk",
        title: "SDKMAN: update configured candidates",
        color: SDKMAN,
    },
    Step {
        id: "xcode",
        title: "Xcode: install/select the configured version via xcodes (opt-in)",
        color: XCODE,
    },
    Step {
        id: "rust",
        title: "Rust toolchains: rustup update (Cargo binaries: cargo-tools)",
        color: RUST,
    },
    Step {
        id: "cargo-tools",
        title: "Cargo tools: install/update configured Cargo binaries",
        color: RUST,
    },
    Step {
        id: "npm-tools",
        title: "npm tools: install/update configured global npm packages",
        color: NPM,
    },
    Step {
        id: "uv-tools",
        title: "uv tools: install/upgrade configured uv-managed Python tools",
        color: UV,
    },
    Step {
        id: "pipx",
        title: "pipx: upgrade all packages (reinstall venvs after Python changes)",
        color: PIPX,
    },
    Step {
        id: "mise-projects",
        title: "mise: install project-pinned toolchains in registered projects (opt-in)",
        color: MISE,
    },
    Step {
        id: "gh-ext",
        title: "GitHub CLI extensions: list and upgrade installed extensions",
        color: GITHUB,
    },
    Step {
        id: "skills",
        title: "Agent skills: install/update via gh skill",
        color: CLAUDE,
    },
    Step {
        id: "projects",
        title: "Project skills: refresh registered projects",
        color: CLAUDE,
    },
    Step {
        id: "agents",
        title: "Custom agents: sync from configured repository",
        color: CLAUDE,
    },
    Step {
        id: "claude-md",
        title: "Global CLAUDE.md: sync from configured repository",
        color: CLAUDE,
    },
    Step {
        id: "cleanup",
        title: "Cleanup: package-manager and developer caches",
        color: None,
    },
    Step {
        id: "mo-clean",
        title: "mo: clean",
        color: None,
    },
    Step {
        id: "mo-optimize",
        title: "mo: optimize",
        color: None,
    },
    Step {
        id: "cleanmymac-clean",
        title: "CleanMyMac CLI: clean",
        color: None,
    },
    Step {
        id: "cleanmymac-optimize",
        title: "CleanMyMac CLI: optimize",
        color: None,
    },
    Step {
        id: "mo-purge",
        title: "mo: purge project build artifacts",
        color: None,
    },
    Step {
        id: "cleanmymac-purge",
        title: "CleanMyMac CLI: purge project build artifacts",
        color: None,
    },
    Step {
        id: "mo-installer",
        title: "mo: remove installer files",
        color: None,
    },
    Step {
        id: "macos",
        title: "macOS system updates (check only)",
        color: None,
    },
];

/// Every Homebrew step; `brew` in `--only`/`--skip` expands to these.
pub(crate) const BREW_ALIAS: &[&str] = &[
    "brew-install",
    "brew-update",
    "brew-upgrade",
    "brew-casks",
    "brew-mas",
    "brew-vscode",
    "brew-whalebrew",
    "brew-autoremove",
    "brew-cleanup",
    "brew-doctor",
];

/// `--skip` always wins. Without a selection, configured disables apply. A
/// step named individually overrides its configured disable; one selected
/// only through an alias (`alias_only`) still honors it.
pub fn should_run(
    id: &str,
    only: &[String],
    skip: &[String],
    configured_disabled: bool,
    alias_only: bool,
) -> bool {
    (only.is_empty() || only.iter().any(|x| x == id))
        && !skip.iter().any(|x| x == id)
        && (!configured_disabled || (!only.is_empty() && !alias_only))
}

pub(crate) fn configured_step_disabled(config: &Config, id: &str) -> bool {
    config
        .steps
        .iter()
        .find(|step| step.id == id)
        .is_some_and(|step| !step.enabled)
}

pub(crate) fn validate_step_config(config: &Config) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for step in &config.steps {
        if !STEPS.iter().any(|known| known.id == step.id) {
            return Err(format!(
                "error: unknown step id in steps (config): {}",
                step.id
            ));
        }
        if !seen.insert(step.id.as_str()) {
            return Err(format!(
                "error: duplicate step id in steps (config): {}",
                step.id
            ));
        }
    }
    Ok(())
}

pub(crate) fn ordered_steps(config: &Config) -> Vec<&'static Step> {
    config
        .steps
        .iter()
        .filter_map(|configured| STEPS.iter().find(|step| step.id == configured.id))
        .chain(STEPS.iter().filter(|step| {
            !config
                .steps
                .iter()
                .any(|configured| configured.id == step.id)
        }))
        .collect()
}

/// Index of the first step a process should run: everything up to and
/// including `self` when resuming after a self-update handoff, else all.
pub(crate) fn resume_index(steps: &[&Step], resuming: bool) -> usize {
    if !resuming {
        return 0;
    }
    steps
        .iter()
        .position(|step| step.id == "self")
        .map_or(0, |index| index + 1)
}

/// Whether an installed tool must be reinstalled to honour its configured
/// pin: only when a pin is configured (`pin` is `Some`), the installed spec
/// could be read (`installed` is `Some`) and the two differ. Unpinned tools
/// and unreadable installed metadata never trigger a reinstall.
pub(crate) fn reinstall_needed<T: PartialEq>(pin: Option<T>, installed: Option<T>) -> bool {
    matches!((pin, installed), (Some(pin), Some(installed)) if pin != installed)
}

impl App {
    pub(crate) fn run_step(&mut self, id: &str) {
        match id {
            "self" => self.self_update(),
            "chezmoi" => self.chezmoi_update(),
            "brew-install" => self.brew_install(),
            "brew-update" => self.brew_update(),
            "brew-upgrade" => self.brew_upgrade(false),
            "brew-casks" => self.brew_upgrade(true),
            "brew-mas" => self.brew_extra_update("mas"),
            "brew-vscode" => self.brew_extra_update("vscode"),
            "brew-whalebrew" => self.brew_extra_update("whalebrew"),
            "brew-autoremove" => self.simple_if(
                "brew",
                "brew autoremove",
                "brew",
                &["autoremove"],
                "Homebrew not installed",
                true,
            ),
            "brew-cleanup" => self.simple_if(
                "brew",
                "brew cleanup --prune",
                "brew",
                &["cleanup", "--prune=all"],
                "Homebrew not installed",
                true,
            ),
            "brew-doctor" => self.simple_if(
                "brew",
                "brew doctor",
                "brew",
                &["doctor"],
                "Homebrew not installed",
                true,
            ),
            "android" => android_update(&mut self.runner, have("android")),
            "android-skills" => self.install_skills(true, None),
            "flutter" => self.flutter(),
            "sdk" => self.sdk(),
            "xcode" => self.xcode(true),
            "rust" => self.simple_if(
                "rustup",
                "rustup update",
                "rustup",
                &["update"],
                "not installed",
                true,
            ),
            "cargo-tools" => self.cargo_tools(),
            "npm-tools" => self.npm_tools(true),
            "uv-tools" => self.uv_tools(),
            "pipx" => self.pipx(),
            "mise-projects" => self.mise_projects(),
            "gh-ext" => self.gh_extensions(),
            "skills" => self.install_skills(false, None),
            "projects" => self.refresh_projects(),
            "agents" => self.sync_agents(),
            "claude-md" => self.sync_claude_md(),
            "cleanup" => self.cleanup(),
            "mo-clean" => self.simple_if("mo", "mo clean", "mo", &["clean"], "not installed", true),
            "mo-optimize" => self.simple_if(
                "mo",
                "mo optimize",
                "mo",
                &["optimize"],
                "not installed",
                true,
            ),
            "cleanmymac-clean" => self.simple_if(
                "cleanmymac",
                "cleanmymac clean",
                "cleanmymac",
                &["clean"],
                "not installed",
                true,
            ),
            "cleanmymac-optimize" => self.simple_if(
                "cleanmymac",
                "cleanmymac optimize",
                "cleanmymac",
                &["optimize"],
                "not installed",
                true,
            ),
            "mo-purge" => self.simple_if("mo", "mo purge", "mo", &["purge"], "not installed", true),
            "cleanmymac-purge" => self.simple_if(
                "cleanmymac",
                "cleanmymac purge",
                "cleanmymac",
                &["purge"],
                "not installed",
                true,
            ),
            "mo-installer" => self.simple_if(
                "mo",
                "mo installer",
                "mo",
                &["installer"],
                "not installed",
                true,
            ),
            "macos" => self.macos_updates(),
            _ => {}
        }
    }
    pub(crate) fn simple_if(
        &mut self,
        check: &str,
        label: &str,
        cmd: &str,
        args: &[&str],
        reason: &str,
        record: bool,
    ) {
        if have(check) {
            self.runner.command(label, cmd, args);
        } else if record {
            self.runner.skip(label, reason);
        }
    }
}

/// Recurring Android update: refreshes the `android` CLI and every installed
/// SDK package (unscoped). `android_sdk_packages` is only the `manul init`
/// install list. A missing CLI yields a single skip for the whole step.
fn android_update(runner: &mut Runner, installed: bool) {
    if !installed {
        runner.skip("android", "android not installed");
        return;
    }
    runner.command("android update", "android", ["update"]);
    runner.command("android sdk update", "android", ["sdk", "update"]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::ResultKind;

    #[test]
    fn step_brand_colors_follow_the_product() {
        let color = |id: &str| STEPS.iter().find(|s| s.id == id).unwrap().color;
        for id in BREW_ALIAS {
            if !matches!(*id, "brew-mas" | "brew-vscode" | "brew-whalebrew") {
                assert_eq!(color(id), HOMEBREW, "{id}");
            }
        }
        assert_eq!(color("gh-ext"), Some(Rgb(0xFF, 0xFF, 0xFF)));
        let unbranded = |id: &str| {
            matches!(id, "self" | "chezmoi" | "cleanup" | "macos")
                || id.starts_with("mo-")
                || id.starts_with("cleanmymac-")
        };
        for step in STEPS {
            assert_eq!(step.color.is_none(), unbranded(step.id), "{}", step.id);
        }
    }

    #[test]
    fn default_steps_cover_every_registered_step() {
        let config = Config::default();
        validate_step_config(&config).unwrap();
        for step in STEPS {
            assert!(
                config.steps.iter().any(|s| s.id == step.id),
                "{} is missing from default_steps()",
                step.id
            );
        }
    }

    #[test]
    fn android_step_skips_once_when_cli_is_missing() {
        let mut runner = Runner::new(true);
        android_update(&mut runner, false);
        assert_eq!(runner.results.len(), 1);
        assert_eq!(runner.results[0].kind, ResultKind::Skipped);
        assert_eq!(runner.results[0].detail, "android not installed");
        assert!(!runner.failed);
    }

    #[test]
    fn reinstall_needed_only_for_a_known_mismatching_pin() {
        assert!(reinstall_needed(Some("1.1.0"), Some("1.0.0")));
        assert!(!reinstall_needed(Some("1.0.0"), Some("1.0.0")));
        assert!(!reinstall_needed(None, Some("1.0.0")));
        assert!(!reinstall_needed(Some("1.0.0"), None));
        assert!(!reinstall_needed::<&str>(None, None));
    }

    #[test]
    fn android_step_updates_cli_then_all_sdk_packages() {
        let mut runner = Runner::new(true);
        android_update(&mut runner, true);
        let labels: Vec<_> = runner.results.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["android update", "android sdk update"]);
        assert!(runner.results.iter().all(|r| r.kind == ResultKind::DryRun));
    }

    #[test]
    fn cargo_tools_is_opt_in_and_follows_rust() {
        let config = Config::default();
        let ids: Vec<_> = ordered_steps(&config).iter().map(|s| s.id).collect();
        let rust = ids.iter().position(|id| *id == "rust").unwrap();
        assert_eq!(ids[rust + 1], "cargo-tools");
        assert!(configured_step_disabled(&config, "cargo-tools"));
        assert!(!should_run("cargo-tools", &[], &[], true, false));
        assert!(should_run(
            "cargo-tools",
            &args(&["cargo-tools"]),
            &[],
            true,
            false
        ));
    }

    #[test]
    fn npm_tools_follows_cargo_tools_and_is_enabled() {
        let config = Config::default();
        let ids: Vec<_> = ordered_steps(&config).iter().map(|s| s.id).collect();
        let cargo = ids.iter().position(|id| *id == "cargo-tools").unwrap();
        assert_eq!(ids[cargo + 1], "npm-tools");
        assert!(!configured_step_disabled(&config, "npm-tools"));
        assert!(should_run("npm-tools", &[], &[], false, false));
        assert!(!should_run(
            "npm-tools",
            &args(&["npm-tools"]),
            &args(&["npm-tools"]),
            false,
            false
        ));
    }

    #[test]
    fn uv_tools_follows_npm_tools_and_is_enabled() {
        let config = Config::default();
        let ids: Vec<_> = ordered_steps(&config).iter().map(|s| s.id).collect();
        let npm = ids.iter().position(|id| *id == "npm-tools").unwrap();
        assert_eq!(ids[npm + 1], "uv-tools");
        assert_eq!(ids[npm + 2], "pipx");
        assert!(!configured_step_disabled(&config, "uv-tools"));
        assert!(!should_run(
            "uv-tools",
            &args(&["uv-tools"]),
            &args(&["uv-tools"]),
            false,
            false
        ));
    }

    #[test]
    fn mise_projects_is_opt_in_and_follows_the_toolchain_steps() {
        let config = Config::default();
        let ids: Vec<_> = ordered_steps(&config).iter().map(|s| s.id).collect();
        let pipx = ids.iter().position(|id| *id == "pipx").unwrap();
        assert_eq!(ids[pipx + 1], "mise-projects");
        assert!(configured_step_disabled(&config, "mise-projects"));
        assert!(!should_run("mise-projects", &[], &[], true, false));
        assert!(should_run(
            "mise-projects",
            &args(&["mise-projects"]),
            &[],
            true,
            false
        ));
    }

    #[test]
    fn selection_rules() {
        assert!(should_run("rust", &[], &[], false, false));
        assert!(!should_run("rust", &[], &[], true, false));
        assert!(should_run("rust", &["rust".into()], &[], true, false));
        assert!(!should_run(
            "rust",
            &["rust".into()],
            &["rust".into()],
            false,
            false
        ));
        // Alias-selected steps honor configured disables; enabled ones run.
        let only = args(BREW_ALIAS);
        assert!(!should_run("brew-cleanup", &only, &[], true, true));
        assert!(should_run("brew-upgrade", &only, &[], false, true));
        assert!(!should_run("brew-autoremove", &only, &[], true, true));
        // An individually named step still overrides its disable.
        assert!(should_run("brew-cleanup", &only, &[], true, false));
        assert!(should_run("brew-autoremove", &only, &[], true, false));
        // --skip brew covers the new step too.
        assert!(!should_run("brew-autoremove", &only, &only, false, false));
        // --skip still wins over an individually named step.
        assert!(!should_run(
            "brew-doctor",
            &args(&["brew-doctor"]),
            &only,
            true,
            false
        ));
    }

    #[test]
    fn brew_autoremove_is_disabled_by_default_and_precedes_cleanup() {
        let config = Config::default();
        assert!(configured_step_disabled(&config, "brew-autoremove"));
        assert!(BREW_ALIAS.contains(&"brew-autoremove"));
        let ids: Vec<&str> = ordered_steps(&config).iter().map(|s| s.id).collect();
        let pos = |id| ids.iter().position(|x| *x == id).unwrap();
        assert_eq!(pos("brew-autoremove") + 1, pos("brew-cleanup"));
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn resuming_after_a_self_update_skips_steps_through_self() {
        let mut config = Config::default();
        config.steps.clear();
        let steps = ordered_steps(&config);
        assert_eq!(resume_index(&steps, false), 0);
        assert_eq!(steps[resume_index(&steps, true)].id, "chezmoi");
        let reordered = [steps[2], steps[0], steps[1]];
        assert_eq!(resume_index(&reordered, true), 2);
        assert_eq!(resume_index(&[steps[1]], true), 0);
    }
}
