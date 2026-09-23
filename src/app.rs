use crate::VERSION;
use crate::config::{
    Config, USER_CONFIG_TEMPLATE, home_dir, normalize_python_name, npm_package_name,
    parse_xcode_version_file, uv_tool_name, valid_brew_package, validate_chezmoi_repo,
    xcode_version_key,
};
use crate::projects::{self, PROJECT_CONFIG_TEMPLATE, Registry};
use crate::runner::{BrewSummaryKind, ResultKind, RunResult, Runner, have};
use crate::skills;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy)]
struct Step {
    id: &'static str,
    title: &'static str,
}
const STEPS: &[Step] = &[
    Step {
        id: "self",
        title: "manul: self-update",
    },
    Step {
        id: "chezmoi",
        title: "Dotfiles: pull and apply managed configuration (chezmoi, opt-in)",
    },
    Step {
        id: "brew-install",
        title: "Packages: install all configured Homebrew and companion entries",
    },
    Step {
        id: "brew-update",
        title: "Homebrew: refresh metadata and show outdated packages",
    },
    Step {
        id: "brew-upgrade",
        title: "Homebrew: upgrade formulae",
    },
    Step {
        id: "brew-casks",
        title: "Homebrew: upgrade casks",
    },
    Step {
        id: "brew-mas",
        title: "Mac App Store: update configured apps",
    },
    Step {
        id: "brew-vscode",
        title: "Visual Studio Code: update configured extensions",
    },
    Step {
        id: "brew-whalebrew",
        title: "Whalebrew: update configured images",
    },
    Step {
        id: "brew-cleanup",
        title: "Homebrew: remove all cached downloads",
    },
    Step {
        id: "brew-doctor",
        title: "Homebrew: run diagnostic checks",
    },
    Step {
        id: "android",
        title: "Android: CLI update + SDK packages update",
    },
    Step {
        id: "android-skills",
        title: "Android skills: install/update via gh skill",
    },
    Step {
        id: "flutter",
        title: "Flutter: upgrade",
    },
    Step {
        id: "sdk",
        title: "SDKMAN: update and warm up Kotlin toolchain",
    },
    Step {
        id: "xcode",
        title: "Xcode: install/select the configured version via xcodes (opt-in)",
    },
    Step {
        id: "rust",
        title: "Rust toolchain: rustup update",
    },
    Step {
        id: "cargo-tools",
        title: "Cargo tools: install/update configured Cargo binaries",
    },
    Step {
        id: "npm-tools",
        title: "npm tools: install/update configured global npm packages",
    },
    Step {
        id: "uv-tools",
        title: "uv tools: install/upgrade configured uv-managed Python tools",
    },
    Step {
        id: "pipx",
        title: "pipx: upgrade all packages",
    },
    Step {
        id: "gh-ext",
        title: "GitHub CLI extensions: upgrade all",
    },
    Step {
        id: "skills",
        title: "Agent skills: install/update via gh skill",
    },
    Step {
        id: "projects",
        title: "Project skills: refresh registered projects",
    },
    Step {
        id: "agents",
        title: "Custom agents: sync from configured repository",
    },
    Step {
        id: "claude-md",
        title: "Global CLAUDE.md: sync from configured repository",
    },
    Step {
        id: "cleanup",
        title: "Cleanup: package-manager and developer caches",
    },
    Step {
        id: "mo-clean",
        title: "mo: clean",
    },
    Step {
        id: "mo-optimize",
        title: "mo: optimize",
    },
    Step {
        id: "cleanmymac-clean",
        title: "CleanMyMac CLI: clean",
    },
    Step {
        id: "cleanmymac-optimize",
        title: "CleanMyMac CLI: optimize",
    },
    Step {
        id: "mo-purge",
        title: "mo: purge project build artifacts",
    },
    Step {
        id: "cleanmymac-purge",
        title: "CleanMyMac CLI: purge project build artifacts",
    },
    Step {
        id: "mo-installer",
        title: "mo: remove installer files",
    },
    Step {
        id: "macos",
        title: "macOS system updates (check only)",
    },
];
/// Private handoff contract after a self-update (not user settings): the
/// guard makes a process resume after the `self` step without updating again,
/// and the marker path is created by the new binary once its startup
/// (config loading and argument validation) has succeeded.
const SELF_UPDATE_GUARD_ENV: &str = "MANUL_SELF_UPDATE_GUARD";
const SELF_UPDATE_MARKER_ENV: &str = "MANUL_SELF_UPDATE_MARKER";
const BREW_ALIAS: &[&str] = &["brew-update", "brew-upgrade", "brew-casks", "brew-cleanup"];

#[derive(Debug, Default)]
struct Options {
    dry_run: bool,
    init: bool,
    only: Vec<String>,
    skip: Vec<String>,
    /// `init --chezmoi-repo <repo>`: overrides `[chezmoi].repo` for the
    /// bootstrap on a fresh machine (validated like the config value).
    chezmoi_repo: Option<String>,
}

pub fn run(args: Vec<String>) -> Result<i32, String> {
    // `--version`, `config` (in both its `--path` and editor-opening forms),
    // and `--help` must stay usable even when the user's config.toml is
    // malformed, since they're precisely how a user diagnoses and fixes a
    // broken config. So they're dispatched here, before `Config::load()`'s
    // strict validation of the user file — everything else still goes
    // through it unchanged below.
    if matches!(args.first().map(String::as_str), Some("-V" | "--version")) {
        println!("manul {VERSION}");
        return Ok(0);
    }
    if args.first().map(String::as_str) == Some("config") {
        return config_command(&args[1..]);
    }
    if matches!(args.first().map(String::as_str), Some("-h" | "--help")) {
        usage(&Config::default());
        warn_on_invalid_user_config();
        return Ok(0);
    }
    let mut config = Config::load()?;
    validate_step_config(&config)?;
    if let Some(first) = args.first().map(String::as_str) {
        match first {
            "project" => return project_command(&config, &args[1..]),
            "brew"
                if matches!(
                    args.get(1).map(String::as_str),
                    Some("install" | "update" | "uninstall")
                ) =>
            {
                return brew_command(&mut config, &args[1..]);
            }
            _ => {}
        }
    }
    let options = parse_options(&args, &config)?;
    // Startup (config loading and argument validation) succeeded: tell a
    // parent that handed this invocation over after a self-update not to roll
    // this binary back.
    if let Some(marker) = env::var_os(SELF_UPDATE_MARKER_ENV) {
        fs::write(&marker, b"")
            .map_err(|e| format!("error: could not write self-update startup marker: {e}"))?;
    }
    let resuming = env::var_os(SELF_UPDATE_GUARD_ENV).is_some();
    let mut app = App {
        config,
        runner: Runner::new(options.dry_run),
        brew_checked: false,
        self_updated: false,
        xcode_done: false,
        chezmoi_done: false,
    };
    app.auto_register()?;
    // A process resuming after a self-update handoff (or rollback) continues
    // after the `self` step: the parent already ran `init` and every step
    // ordered up to and including `self`, and skipping `self` prevents loops.
    if options.init && !resuming {
        app.runner
            .step("Init: install the full toolchain from scratch");
        app.init(options.chezmoi_repo.as_deref());
    }
    let steps = ordered_steps(&app.config);
    for step in &steps[resume_index(&steps, resuming)..] {
        if should_run(
            step.id,
            &options.only,
            &options.skip,
            configured_step_disabled(&app.config, step.id),
        ) {
            app.runner.step(step.title);
            app.run_step(step.id);
            if app.self_updated {
                if app.runner.failed {
                    app.runner.summary();
                }
                let code = hand_off_after_self_update(&app.config.manul_install_path, &args);
                return Ok(combine_exit_code(app.runner.failed, code));
            }
        }
    }
    app.runner.summary();
    if options.init {
        print_auth_reminder();
    }
    Ok(i32::from(app.runner.failed))
}

fn parse_options(args: &[String], config: &Config) -> Result<Options, String> {
    let mut o = Options::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                usage(config);
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("manul {VERSION}");
                std::process::exit(0);
            }
            "-l" | "--list" => {
                list_steps(config);
                std::process::exit(0);
            }
            "-n" | "--dry-run" => o.dry_run = true,
            "init" => o.init = true,
            "--chezmoi-repo" => {
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| "error: --chezmoi-repo requires an argument".to_string())?;
                set_chezmoi_repo(&mut o, value)?;
            }
            x if x.starts_with("--chezmoi-repo=") => set_chezmoi_repo(&mut o, &x[15..])?,
            "-o" | "--only" | "-s" | "--skip" => {
                let flag = args[i].clone();
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| format!("error: {flag} requires an argument"))?;
                add_csv(
                    if flag == "-s" || flag == "--skip" {
                        &mut o.skip
                    } else {
                        &mut o.only
                    },
                    value,
                    &flag,
                )?;
            }
            x if x.starts_with("--only=") => add_csv(&mut o.only, &x[7..], "--only")?,
            x if x.starts_with("--skip=") => add_csv(&mut o.skip, &x[7..], "--skip")?,
            "--" => {
                o.only.extend_from_slice(&args[i + 1..]);
                break;
            }
            x if x.starts_with('-') => return Err(format!("error: unknown option: {x}")),
            x => o.only.push(x.into()),
        }
        i += 1;
    }
    if o.chezmoi_repo.is_some() && !o.init {
        return Err("error: --chezmoi-repo is only valid with 'manul init'".into());
    }
    let used_alias = o.only.iter().chain(&o.skip).any(|s| s == "brew");
    o.only = expand_alias(o.only);
    o.skip = expand_alias(o.skip);
    if used_alias {
        eprintln!(
            "warning: 'brew' is deprecated; use brew-update, brew-upgrade, brew-casks, and brew-cleanup"
        );
    }
    for id in o.only.iter().chain(&o.skip) {
        if !STEPS.iter().any(|s| s.id == id) {
            return Err(format!(
                "error: unknown step id: {id}\nrun 'manul --list' to see available IDs"
            ));
        }
    }
    Ok(o)
}
/// Records `init --chezmoi-repo`, validating the untrusted value exactly like
/// `[chezmoi].repo` before anything runs.
fn set_chezmoi_repo(o: &mut Options, value: &str) -> Result<(), String> {
    if o.chezmoi_repo.is_some() {
        return Err("error: --chezmoi-repo given more than once".into());
    }
    validate_chezmoi_repo(value).map_err(|e| format!("error: --chezmoi-repo: {e}"))?;
    o.chezmoi_repo = Some(value.to_owned());
    Ok(())
}
fn add_csv(out: &mut Vec<String>, value: &str, flag: &str) -> Result<(), String> {
    if value.split(',').any(str::is_empty) {
        return Err(format!(
            "error: {flag} requires a non-empty value (no empty comma-separated elements)"
        ));
    }
    out.extend(value.split(',').map(str::to_owned));
    Ok(())
}
fn expand_alias(items: Vec<String>) -> Vec<String> {
    items
        .into_iter()
        .flat_map(|x| {
            if x == "brew" {
                BREW_ALIAS.iter().map(|s| (*s).to_owned()).collect()
            } else {
                vec![x]
            }
        })
        .collect()
}
pub fn should_run(id: &str, only: &[String], skip: &[String], configured_disabled: bool) -> bool {
    (only.is_empty() || only.iter().any(|x| x == id))
        && !skip.iter().any(|x| x == id)
        && (!only.is_empty() || !configured_disabled)
}
fn configured_step_disabled(config: &Config, id: &str) -> bool {
    config
        .steps
        .iter()
        .find(|step| step.id == id)
        .is_some_and(|step| !step.enabled)
}
fn validate_step_config(config: &Config) -> Result<(), String> {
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
fn ordered_steps(config: &Config) -> Vec<&'static Step> {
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

struct App {
    config: Config,
    runner: Runner,
    brew_checked: bool,
    /// Set once the `self` step activated a new binary, so the invocation is
    /// handed off to it instead of continuing in this (now outdated) process.
    self_updated: bool,
    /// Set once Xcode management ran, so `manul init xcode` does not install
    /// or select Xcode twice.
    xcode_done: bool,
    /// Set once `manul init` initialized and applied the chezmoi repository,
    /// so `manul init chezmoi` does not immediately update it again.
    chezmoi_done: bool,
}
impl App {
    fn auto_register(&mut self) -> Result<(), String> {
        let cwd = env::current_dir().map_err(|e| e.to_string())?;
        if let Some(root) = projects::find_root(&cwd) {
            let registry = Registry::new(&self.config);
            if !registry.contains(&root)? {
                if self.runner.dry_run {
                    println!("[dry-run] would register project: {}", root.display());
                } else {
                    registry.add(&root)?;
                    println!("registered project for skill updates: {}", root.display());
                }
            }
        }
        Ok(())
    }
    fn run_step(&mut self, id: &str) {
        match id {
            "self" => self.self_update(),
            "chezmoi" => self.chezmoi_update(),
            "brew-install" => self.brew_install(),
            "brew-update" => {
                let before = self.runner.results.len();
                self.simple_if(
                    "brew",
                    "brew update",
                    "brew",
                    &["update", "--verbose"],
                    "Homebrew not installed",
                    true,
                );
                if self.runner.results.len() > before {
                    self.runner
                        .group_last_brew_result(BrewSummaryKind::Update, ["metadata"]);
                }
                if have("brew") {
                    self.runner
                        .command("brew outdated", "brew", ["outdated", "--verbose"]);
                    self.runner.group_last_brew_result(
                        BrewSummaryKind::Update,
                        ["outdated packages checked"],
                    );
                }
            }
            "brew-upgrade" => self.brew_upgrade(false),
            "brew-casks" => self.brew_upgrade(true),
            "brew-mas" => self.brew_extra_update("mas"),
            "brew-vscode" => self.brew_extra_update("vscode"),
            "brew-whalebrew" => self.brew_extra_update("whalebrew"),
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
            "android" => {
                self.simple_if(
                    "android",
                    "android update",
                    "android",
                    &["update"],
                    "not installed",
                    true,
                );
                if have("android") {
                    self.runner
                        .command("android sdk update", "android", ["sdk", "update"]);
                }
            }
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
            "pipx" => self.simple_if(
                "pipx",
                "pipx upgrade-all",
                "pipx",
                &["upgrade-all"],
                "not installed",
                true,
            ),
            "gh-ext" => self.simple_if(
                "gh",
                "gh extension upgrade --all",
                "gh",
                &["extension", "upgrade", "--all"],
                "not installed",
                true,
            ),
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
            "macos" => self.simple_if(
                "softwareupdate",
                "softwareupdate -l",
                "softwareupdate",
                &["-l"],
                "not available",
                true,
            ),
            _ => {}
        }
    }
    /// Optionally selects the configured Flutter channel, then upgrades.
    /// A failed channel selection records the failure and skips the upgrade.
    fn flutter(&mut self) {
        let args = self.config.flutter_upgrade_mode.upgrade_args();
        let label = flutter_upgrade_label(args);
        if !have("flutter") {
            self.runner.skip(label, "not installed");
            return;
        }
        let channel = self.config.flutter_channel.clone();
        if !channel.is_empty() {
            let channel_args = flutter_channel_args(&channel);
            let channel_label = flutter_upgrade_label(&channel_args);
            if !self.runner.command(channel_label, "flutter", channel_args) {
                self.runner.skip(label, "flutter channel selection failed");
                return;
            }
        }
        self.runner.command(label, "flutter", args);
    }
    /// Installs missing `[cargo].tools`, updates the installed ones one by one
    /// via cargo-update, and runs `cargo install-update --all` only when
    /// `[cargo].update_all` is set. Rustup components are never touched here.
    fn cargo_tools(&mut self) {
        let tools = self.config.cargo_tools.clone();
        let update_all = self.config.cargo_update_all;
        if !have("cargo") {
            self.runner.skip("cargo tools", "cargo not installed");
            return;
        }
        if tools.is_empty() && !update_all {
            self.runner
                .skip("cargo tools", "no tools configured in [cargo].tools");
            return;
        }
        let has_updater = have("cargo-install-update");
        let no_updater =
            "cargo-update not installed (run 'manul init' or 'cargo install cargo-update')";
        if !tools.is_empty() {
            let installed = match cargo_install_list() {
                Ok(installed) => installed,
                Err(e) => {
                    self.runner.fail("cargo install --list", e);
                    return;
                }
            };
            for tool in &tools {
                if !installed.contains(tool) {
                    self.runner.command(
                        format!("cargo install {tool}"),
                        "cargo",
                        ["install", tool.as_str()],
                    );
                } else if has_updater {
                    self.runner.command(
                        format!("cargo install-update {tool}"),
                        "cargo",
                        ["install-update", tool.as_str()],
                    );
                } else {
                    self.runner
                        .skip(format!("cargo install-update {tool}"), no_updater);
                }
            }
        }
        if update_all {
            if has_updater {
                self.runner.command(
                    "cargo install-update --all",
                    "cargo",
                    ["install-update", "--all"],
                );
            } else {
                self.runner.skip("cargo install-update --all", no_updater);
            }
        }
    }
    /// Installs missing `[npm].tools` packages and, when `update` is set,
    /// re-resolves installed ones with `npm install -g <spec>` one by one, so
    /// scoped names and version specs are preserved and unrelated global
    /// packages are never touched (no blanket `npm update -g`). A missing
    /// package whose executable is already provided by another package
    /// manager (e.g. Homebrew) is skipped with a warning instead of being
    /// installed on top of it.
    fn npm_tools(&mut self, update: bool) {
        let tools = self.config.npm_tools.clone();
        if !have("npm") {
            self.runner.skip("npm tools", "npm not installed");
            return;
        }
        if tools.is_empty() {
            self.runner
                .skip("npm tools", "no tools configured in [npm].tools");
            return;
        }
        let root = match npm_global_root() {
            Ok(root) => root,
            Err(e) => {
                self.runner.fail("npm root -g", e);
                return;
            }
        };
        let npm_root = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        for spec in &tools {
            let Some(name) = npm_package_name(spec) else {
                self.runner
                    .fail(format!("npm {spec}"), "invalid npm package spec");
                continue;
            };
            let package_dir = root.join(name);
            let installed = package_dir.join("package.json").is_file();
            let foreign = npm_executables(name, &package_dir)
                .into_iter()
                .find_map(|exe| {
                    let path = find_in_path(&exe)?;
                    npm_foreign_owner(&path, &npm_root).map(|owner| (exe, path, owner))
                });
            let install_label = format!("npm install {name} ({spec})");
            match (installed, foreign) {
                (false, Some((exe, path, owner))) => {
                    self.runner.skip(
                        install_label,
                        format!(
                            "warning: '{exe}' is already provided by {owner} ({}); not installing {name} with npm",
                            path.display()
                        ),
                    );
                }
                (true, _) if !update => {
                    self.runner.skip(install_label, "already installed");
                }
                (installed, foreign) => {
                    if let Some((exe, path, owner)) = foreign {
                        self.runner.warn(format!(
                            "'{exe}' resolves to {} owned by {owner}, shadowing or conflicting with npm's {name}",
                            path.display()
                        ));
                    }
                    let label = if installed {
                        format!("npm update {name} ({spec})")
                    } else {
                        install_label
                    };
                    self.runner
                        .command(label, "npm", ["install", "--global", spec.as_str()]);
                }
            }
        }
    }
    /// Installs missing `[uv].tools` with `uv tool install <spec>` (keeping
    /// extras and version constraints as written) and upgrades installed ones
    /// one by one with `uv tool upgrade <name>`, which respects the
    /// constraints recorded at install time. `uv tool upgrade --all` is never
    /// run, so unrelated uv tools stay untouched. A missing tool whose
    /// executable is already provided by pipx is skipped with a warning so
    /// pipx and uv keep separate ownership.
    fn uv_tools(&mut self) {
        let tools = self.config.uv_tools.clone();
        if !have("uv") {
            self.runner.skip("uv tools", "uv not installed");
            return;
        }
        if tools.is_empty() {
            self.runner
                .skip("uv tools", "no tools configured in [uv].tools");
            return;
        }
        let installed = match uv_tool_list() {
            Ok(installed) => installed,
            Err(e) => {
                self.runner.fail("uv tool list", e);
                return;
            }
        };
        for spec in &tools {
            let Some(name) = uv_tool_name(spec) else {
                self.runner
                    .fail(format!("uv tool {spec}"), "invalid uv tool spec");
                continue;
            };
            if installed.contains(&normalize_python_name(name)) {
                self.runner.command(
                    format!("uv tool upgrade {name}"),
                    "uv",
                    ["tool", "upgrade", name],
                );
                continue;
            }
            let label = if spec == name {
                format!("uv tool install {name}")
            } else {
                format!("uv tool install {name} ({spec})")
            };
            if let Some(path) = find_in_path(name).filter(|path| pipx_owned(path)) {
                self.runner.skip(
                    label,
                    format!(
                        "warning: '{name}' is already provided by pipx ({}); not installing it with uv",
                        path.display()
                    ),
                );
                continue;
            }
            self.runner
                .command(label, "uv", ["tool", "install", spec.as_str()]);
        }
    }
    /// Opt-in Xcode management with xcodes: installs xcodes via Homebrew when
    /// missing, installs the exact configured (or project `.xcode-version`)
    /// Xcode unless `xcodes installed` already lists it, optionally selects
    /// it, then installs the configured simulator runtimes. Only active when
    /// `[xcode].version` is set; `report_unconfigured` records a skip for the
    /// explicit `xcode` step (init stays silent). Each failure is recorded
    /// with xcodes' exit status and later dependent actions are skipped.
    fn xcode(&mut self, report_unconfigured: bool) {
        if self.xcode_done {
            return;
        }
        if self.config.xcode_version.is_empty() {
            if report_unconfigured {
                self.runner
                    .skip("xcode", "no version configured in [xcode].version");
            }
            return;
        }
        self.xcode_done = true;
        if !cfg!(target_os = "macos") {
            self.runner.skip("xcode", "Xcode requires macOS");
            return;
        }
        let version = match self.project_xcode_version() {
            Ok(Some((path, version))) => {
                println!(
                    "using Xcode {version} from {} (overrides [xcode].version {})",
                    path.display(),
                    self.config.xcode_version
                );
                version
            }
            Ok(None) => self.config.xcode_version.clone(),
            Err(e) => {
                self.runner.fail("xcode (.xcode-version)", e);
                return;
            }
        };
        if have("xcodes") {
            self.runner.skip("install xcodes", "already installed");
        } else if !have("brew") {
            self.runner.fail(
                "install xcodes",
                "xcodes not installed and Homebrew unavailable",
            );
            return;
        } else if !self
            .runner
            .command("brew install xcodes", "brew", ["install", "xcodes"])
        {
            self.runner.skip(
                format!("xcodes install {version}"),
                "xcodes installation failed",
            );
            return;
        }
        // `xcodes installed` is local and read-only, so it also runs during
        // dry-run (when xcodes exists) to report what would change.
        let installed = if have("xcodes") {
            match xcodes_installed() {
                Ok(installed) => installed,
                Err(e) => {
                    self.runner.fail("xcodes installed", e);
                    return;
                }
            }
        } else {
            Vec::new()
        };
        let wanted = xcode_version_key(&version);
        let current = installed.iter().find(|x| Some(x.key) == wanted);
        let selected = current.is_some_and(|x| x.selected);
        if current.is_some() {
            self.runner
                .skip(format!("xcodes install {version}"), "already installed");
        } else if !self.xcodes_command(
            format!("xcodes install {version}"),
            ["install", version.as_str()],
        ) {
            if self.config.xcode_select {
                self.runner.skip(
                    format!("xcodes select {version}"),
                    "Xcode installation failed",
                );
            }
            if !self.config.xcode_runtimes.is_empty() {
                self.runner
                    .skip("xcodes runtimes install", "Xcode installation failed");
            }
            return;
        }
        if self.config.xcode_select {
            if selected {
                self.runner
                    .skip(format!("xcodes select {version}"), "already selected");
            } else if !self.xcodes_command(
                format!("xcodes select {version}"),
                ["select", version.as_str()],
            ) {
                if !self.config.xcode_runtimes.is_empty() {
                    self.runner
                        .skip("xcodes runtimes install", "Xcode selection failed");
                }
                return;
            }
        }
        let runtimes = self.config.xcode_runtimes.clone();
        if runtimes.is_empty() {
            return;
        }
        // `xcodes runtimes` fetches Apple's runtime list over the network, so
        // dry-run skips it and prints every configured install instead.
        let installed_runtimes = if self.runner.dry_run {
            HashSet::new()
        } else {
            match xcodes_installed_runtimes() {
                Ok(runtimes) => runtimes,
                Err(e) => {
                    self.runner.fail("xcodes runtimes", e);
                    return;
                }
            }
        };
        for runtime in &runtimes {
            let label = format!("xcodes runtimes install {runtime}");
            if installed_runtimes.contains(runtime) {
                self.runner.skip(label, "already installed");
            } else {
                self.xcodes_command(label, ["runtimes", "install", runtime.as_str()]);
            }
        }
    }
    /// Runs one `xcodes` action and, on failure, annotates the recorded
    /// result with the exit status and the usual causes.
    fn xcodes_command<const N: usize>(&mut self, label: String, args: [&str; N]) -> bool {
        if self.runner.command(label, "xcodes", args) {
            return true;
        }
        let status = self.runner.last_status;
        if let Some(result) = self.runner.results.last_mut() {
            result.detail = format!(
                "xcodes exited with status {status}; check Apple ID sign-in, free disk space, sudo access and macOS/Xcode compatibility in the output above"
            );
        }
        false
    }
    /// The `.xcode-version` of the registered project containing the current
    /// directory, read as untrusted data (never executed): a regular file of
    /// at most 64 bytes holding one exact stable version.
    fn project_xcode_version(&self) -> Result<Option<(PathBuf, String)>, String> {
        let Ok(cwd) = env::current_dir() else {
            return Ok(None);
        };
        let Some(root) = projects::find_root(&cwd) else {
            return Ok(None);
        };
        let path = root.join(".xcode-version");
        read_xcode_version_file(&path).map(|v| v.map(|v| (path, v)))
    }
    fn simple_if(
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
    fn brew_install(&mut self) {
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
            // to `brew` per item (see GitHub issue #123). If the inventory
            // itself fails to load, fall back to the old per-item subprocess
            // checks so behavior/output is unchanged on error.
            let inventory = if configured.is_empty() {
                None
            } else {
                BrewInventory::load()
            };
            for (kind, package) in configured {
                let installed = match &inventory {
                    Some(inventory) => inventory.contains(kind, &package),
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
    fn brew_upgrade(&mut self, casks: bool) {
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
    fn brew_extra_update(&mut self, kind: &str) {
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
    fn self_update(&mut self) {
        let current = env::current_exe().unwrap_or_default();
        if current != self.config.manul_install_path {
            self.runner.skip(
                "manul self-update",
                format!(
                    "running {}, not installed {}",
                    current.display(),
                    self.config.manul_install_path.display()
                ),
            );
            return;
        }
        if !have("cargo") {
            self.runner.skip("manul self-update", "cargo not installed");
            return;
        }
        let temp = match tempfile::tempdir() {
            Ok(t) => t,
            Err(e) => {
                self.runner.fail("manul self-update", e.to_string());
                return;
            }
        };
        // Compare with the latest stable GitHub Release before building
        // anything. A dry run never touches the network, so it only shows the
        // build command for the (unresolved) latest release tag.
        let tag = if self.runner.dry_run {
            "<latest-release-tag>".to_owned()
        } else {
            let api = format!(
                "https://api.github.com/repos/{}/releases/latest",
                self.config.manul_repo
            );
            let installed = env!("CARGO_PKG_VERSION");
            let newer = fetch_text(
                &api,
                "manul release metadata",
                &["Accept: application/vnd.github+json"],
            )
            .and_then(|metadata| select_manul_release(&metadata))
            .and_then(|latest| {
                let tag = latest.tag.clone();
                newer_manul_release(installed, latest).map(|newer| (tag, newer))
            });
            match newer {
                Ok((_, Some(release))) => {
                    println!("manul {installed} → {}", release.tag);
                    release.tag
                }
                Ok((latest, None)) => {
                    self.runner.skip(
                        "manul self-update",
                        format!("up to date ({installed}; latest release {latest})"),
                    );
                    return;
                }
                Err(e) => {
                    self.runner.fail("manul self-update", e);
                    return;
                }
            }
        };
        let url = format!("https://github.com/{}.git", self.config.manul_repo);
        if self.runner.command(
            format!("build manul {tag}"),
            "cargo",
            [
                "install",
                "--git",
                &url,
                "--tag",
                &tag,
                "--root",
                temp.path().to_str().unwrap(),
                "--force",
            ],
        ) && !self.runner.dry_run
        {
            let built = temp.path().join("bin/manul");
            let expected = tag.strip_prefix('v').unwrap_or(&tag).to_owned();
            match install_executable(&built, &self.config.manul_install_path, |staged| {
                verify_manul_binary(staged, &expected)
            }) {
                Ok(()) => self.self_updated = true,
                Err(e) => self
                    .runner
                    .fail("manul self-update", format!("install failed: {e}")),
            }
        }
    }
    fn install_skills(
        &mut self,
        android_only: bool,
        project: Option<(&Path, &projects::ProjectConfig)>,
    ) {
        if !have("gh") {
            self.runner.skip("skills", "gh CLI not installed");
            return;
        }
        let (selected, extras, targets) = match project {
            Some((_, p)) => (&p.groups, &p.skills, &p.targets),
            None => (
                &self.config.enabled_groups,
                &self.config.extra_skills,
                &self.config.skill_targets,
            ),
        };
        let resolved = match skills::resolve(&self.config.groups, selected, extras) {
            Ok(r) => r,
            Err(e) => {
                self.runner.fail("skills", e);
                return;
            }
        };
        for warning in &resolved.warnings {
            eprintln!("warning: {warning}");
        }
        let base = match project {
            Some((root, _)) => root.to_path_buf(),
            None => match home_dir() {
                Ok(h) => h,
                Err(e) => {
                    self.runner.skip("skills", e);
                    return;
                }
            },
        };
        let cwd = project.map(|(root, _)| root);
        let (targets, warnings) = skills::skill_targets(targets, &base);
        for warning in &warnings {
            eprintln!("warning: {warning}");
        }
        if android_only {
            if resolved.android.is_empty() {
                self.runner
                    .skip("android skills", "no android skills in enabled groups");
                return;
            }
            for name in &resolved.android {
                self.gh_skill(cwd, "android/skills", name, None, &targets);
            }
            return;
        }
        if project.is_some() && !resolved.android.is_empty() {
            eprintln!(
                "warning: ignoring android skill entries in project config (android skills are global-only): {}",
                resolved.android.join(", ")
            );
        }
        for skill in &resolved.github {
            self.gh_skill(
                cwd,
                &skill.repo,
                &skill.path,
                skill.version.as_deref(),
                &targets,
            );
        }
    }
    fn gh_skill(
        &mut self,
        root: Option<&Path>,
        repo: &str,
        skill_arg: &str,
        version: Option<&str>,
        targets: &[skills::SkillTarget],
    ) {
        let name = skills::skill_name(skill_arg);
        let mut installed_known = false;
        let mut installed_common: Option<&skills::SkillTarget> = None;
        for target in targets {
            if target.dir.join(name).join("SKILL.md").is_file() {
                if target.custom_dir {
                    installed_common = Some(target);
                } else {
                    installed_known = true;
                }
                self.runner.skip_without_summary(
                    format!("gh skill install {name} → {}", target.name),
                    "already installed, will update",
                );
                continue;
            }
            let mut args: Vec<String> = vec![
                "skill".into(),
                "install".into(),
                repo.into(),
                match version {
                    Some(v) => format!("{skill_arg}@{v}"),
                    None => skill_arg.into(),
                },
                "--agent".into(),
                target.agent.clone(),
            ];
            if target.custom_dir {
                args.push("--dir".into());
                args.push(target.dir.display().to_string());
            } else {
                args.push("--scope".into());
                args.push(if root.is_some() { "project" } else { "user" }.into());
            }
            args.push("--force".into());
            let label = format!("gh skill install {name} → {}", target.name);
            match root {
                Some(dir) => {
                    self.runner.command_at(label, dir, "gh", args);
                }
                None => {
                    self.runner.command(label, "gh", args);
                }
            }
        }
        if !installed_known && installed_common.is_none() {
            return;
        }
        if version.is_some() {
            self.runner
                .skip_without_summary(format!("gh skill update {name}"), "pinned version");
            return;
        }
        let mut run_update = |label: String, args: Vec<String>| match root {
            Some(root) => self.runner.command_at(label, root, "gh", args),
            None => self.runner.command(label, "gh", args),
        };
        if installed_known {
            run_update(
                format!("gh skill update {name}"),
                vec!["skill".into(), "update".into(), name.into(), "--all".into()],
            );
        }
        if let Some(common) = installed_common {
            run_update(
                format!("gh skill update {name} → {}", common.name),
                vec![
                    "skill".into(),
                    "update".into(),
                    name.into(),
                    "--dir".into(),
                    common.dir.display().to_string(),
                    "--all".into(),
                ],
            );
        }
    }
    fn refresh_projects(&mut self) {
        let entries = match Registry::new(&self.config).entries() {
            Ok(entries) => entries,
            Err(e) => {
                self.runner.skip("project skills", e);
                return;
            }
        };
        let entries: Vec<_> = entries.into_iter().filter(|p| p.is_dir()).collect();
        if entries.is_empty() {
            self.runner.skip(
                "project skills",
                "no registered projects (see 'project add')",
            );
            return;
        }
        for root in entries {
            match projects::load(&root) {
                Ok(p) => self.install_skills(false, Some((&root, &p))),
                Err(e) => self.runner.fail(format!("project {}", root.display()), e),
            }
        }
    }
    fn sdk(&mut self) {
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("sdk", e);
                return;
            }
        };
        let init = home.join(".sdkman/bin/sdkman-init.sh");
        if !init.is_file() {
            self.runner.skip("sdk", "SDKMAN not installed");
            return;
        }
        for args in [
            "selfupdate",
            "update",
            "upgrade",
            "install kotlintoolchain",
            "upgrade kotlintoolchain",
        ] {
            let script = format!(
                "source '{}' && yes 2>/dev/null | sdk {args}",
                init.display()
            );
            self.runner
                .command(format!("sdk {args}"), "bash", ["-c", &script]);
        }
        self.simple_if(
            "kotlin",
            "kotlin toolchain warm-up",
            "kotlin",
            &["--version"],
            "kotlin not on PATH",
            true,
        );
    }
    fn sync_agents(&mut self) {
        if !have("gh") {
            self.runner.skip("custom agents", "gh not installed");
            return;
        }
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("custom agents", e);
                return;
            }
        };
        for name in self.config.agents.clone() {
            let api = format!(
                "repos/{}/contents/{}/{}.agent.md",
                self.config.source_repo, self.config.agents_path, name
            );
            self.fetch_raw(
                &api,
                &home.join(".claude/agents").join(format!("{name}.md")),
                format!("agent {name}"),
            );
        }
    }
    fn sync_claude_md(&mut self) {
        if !have("gh") {
            self.runner.skip("global CLAUDE.md", "gh not installed");
            return;
        }
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("global CLAUDE.md", e);
                return;
            }
        };
        let api = format!(
            "repos/{}/contents/{}",
            self.config.source_repo, self.config.claude_md_path
        );
        self.fetch_raw(
            &api,
            &home.join(".claude/CLAUDE.md"),
            "global CLAUDE.md".into(),
        );
    }
    fn fetch_raw(&mut self, api: &str, dest: &Path, label: String) {
        if self.runner.dry_run {
            self.runner.command(
                label,
                "gh",
                ["api", api, "-H", "Accept: application/vnd.github.raw+json"],
            );
            return;
        }
        let output = Command::new("gh")
            .args(["api", api, "-H", "Accept: application/vnd.github.raw+json"])
            .output();
        match output {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => {
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                match fs::write(dest, o.stdout) {
                    Ok(()) => self.runner.results.push(RunResult {
                        kind: ResultKind::Ok,
                        label,
                        detail: dest.display().to_string(),
                    }),
                    Err(e) => self.runner.fail(label, e.to_string()),
                }
            }
            Ok(o) => {
                self.runner
                    .fail(label, String::from_utf8_lossy(&o.stderr).trim().to_owned());
            }
            Err(e) => {
                self.runner.fail(label, e.to_string());
            }
        }
    }
    fn cleanup(&mut self) {
        let commands: &[(&str, &[&str])] = &[
            ("npm", &["cache", "clean", "--force"]),
            ("pnpm", &["store", "prune"]),
            ("yarn", &["cache", "clean"]),
            ("poetry", &["cache", "clear", "--all"]),
            ("gem", &["cleanup"]),
            ("dotnet", &["nuget", "locals", "all", "--clear"]),
            ("docker", &["system", "prune", "-f"]),
        ];
        for (cmd, args) in commands {
            self.simple_if(
                cmd,
                &format!("{cmd} {}", args.join(" ")),
                cmd,
                args,
                "not installed",
                false,
            );
        }
        if have("pip") {
            self.runner
                .command("pip cache purge", "pip", ["cache", "purge"]);
        } else if have("pip3") {
            self.runner
                .command("pip3 cache purge", "pip3", ["cache", "purge"]);
        }
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("developer cache cleanup", e);
                return;
            }
        };
        let dirs = [
            "Library/Caches/deno",
            ".bun/install/cache",
            "Library/Caches/ms-playwright",
            ".m2/repository",
            ".gradle/caches",
            ".cargo/registry/cache",
            "Library/Caches/go-build",
            ".cocoapods/repos",
            "Library/Developer/Xcode/DerivedData",
            "Library/Caches/org.swift.swiftpm",
            "Library/Caches/JetBrains",
            ".bazel",
            ".cache/pants",
        ];
        for rel in dirs {
            let path = home.join(rel);
            if !path.is_dir() {
                continue;
            }
            let label = format!("rm -rf ~/{}", rel);
            if is_strictly_within_home(&home, &path) {
                self.runner
                    .command(label, "rm", [OsString::from("-rf"), path.into_os_string()]);
            } else {
                self.runner.skip(
                    label,
                    "refusing: target is not a verified descendant of $HOME",
                );
            }
        }
        let google_caches = home.join("Library/Caches/Google");
        if let Ok(entries) = fs::read_dir(&google_caches) {
            for path in entries.flatten().map(|e| e.path()).filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("AndroidStudio"))
            }) {
                let label = format!(
                    "rm -rf ~/{path}",
                    path = path.strip_prefix(&home).unwrap_or(&path).display()
                );
                if is_strictly_within_home(&home, &path) {
                    self.runner.command(
                        label,
                        "rm",
                        [OsString::from("-rf"), path.into_os_string()],
                    );
                } else {
                    self.runner.skip(
                        label,
                        "refusing: target is not a verified descendant of $HOME",
                    );
                }
            }
        }
        let library_caches = home.join("Library/Caches");
        if let Ok(entries) = fs::read_dir(&library_caches) {
            for path in entries.flatten().map(|e| e.path()) {
                let label = format!(
                    "rm -rf ~/Library/Caches/{}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
                if is_strictly_within_home(&home, &path) {
                    self.runner.command(
                        label,
                        "rm",
                        [OsString::from("-rf"), path.into_os_string()],
                    );
                } else {
                    self.runner.skip(
                        label,
                        "refusing: target is not a verified descendant of $HOME",
                    );
                }
            }
        }
    }
    /// `manul init` dotfile bootstrap: when a repository is configured (or
    /// given with `--chezmoi-repo`), installs chezmoi with Homebrew if it is
    /// missing and runs `chezmoi init` unless a chezmoi source directory
    /// already exists (it is never replaced). With `apply_on_init` the
    /// managed state is applied in the same call and the manul configuration
    /// is reloaded, so a chezmoi-managed config.toml affects the rest of the
    /// run. Scripts are excluded unless `run_scripts` is set.
    fn chezmoi_init(&mut self, repo_override: Option<&str>) {
        let repo = repo_override.map_or_else(|| self.config.chezmoi_repo.clone(), str::to_owned);
        if repo.is_empty() {
            return;
        }
        if let Err(e) = validate_chezmoi_repo(&repo) {
            self.runner.fail("chezmoi init", e);
            return;
        }
        if have("chezmoi") {
            self.runner.skip("install chezmoi", "already installed");
        } else if !have("brew") && !self.runner.dry_run {
            self.runner.fail(
                "install chezmoi",
                "chezmoi not installed and Homebrew unavailable",
            );
            return;
        } else if !self
            .runner
            .command("brew install chezmoi", "brew", ["install", "chezmoi"])
        {
            self.runner
                .skip("chezmoi init", "chezmoi installation failed");
            return;
        } else if !self.runner.dry_run && !have("chezmoi") {
            self.runner.fail(
                "chezmoi init",
                "chezmoi not found on PATH after installation",
            );
            return;
        }
        let source = match chezmoi_source_dir() {
            Ok(source) => source,
            Err(e) => {
                self.runner.fail("chezmoi source-path", e);
                return;
            }
        };
        if chezmoi_source_exists(&source) {
            self.runner.skip(
                "chezmoi init",
                format!(
                    "source directory {} already exists; not reinitialized (run `manul chezmoi` to update)",
                    source.display()
                ),
            );
            return;
        }
        let apply = self.config.chezmoi_apply_on_init;
        if !self.runner.command(
            format!("chezmoi init {repo}"),
            "chezmoi",
            chezmoi_init_args(&repo, apply, self.config.chezmoi_run_scripts),
        ) || !apply
        {
            return;
        }
        self.chezmoi_done = true;
        if self.runner.dry_run {
            println!(
                "[dry-run] would reload manul configuration from {}",
                self.config.user_config().display()
            );
        } else {
            self.reload_config();
        }
    }
    /// Reloads the user configuration from the current config directory
    /// after chezmoi applied dotfiles. On error the failure is recorded and
    /// the previous configuration stays in effect for the remaining steps.
    fn reload_config(&mut self) {
        let reloaded = Config::load_in(self.config.config_dir.clone())
            .and_then(|config| validate_step_config(&config).map(|()| config));
        match reloaded {
            Ok(config) => {
                println!(
                    "reloaded manul configuration from {}",
                    config.user_config().display()
                );
                self.config = config;
            }
            Err(e) => self.runner.fail(
                "reload manul configuration",
                format!("{e} (continuing with the previous configuration)"),
            ),
        }
    }
    /// Opt-in `chezmoi` step: `chezmoi update` (git pull + apply) for an
    /// initialized source directory, excluding scripts unless `run_scripts`
    /// is set. `--force` is never passed, so chezmoi keeps its normal
    /// conflict handling.
    fn chezmoi_update(&mut self) {
        if self.chezmoi_done {
            self.runner
                .skip("chezmoi update", "initialized and applied by init");
            return;
        }
        if !have("chezmoi") {
            self.runner.skip(
                "chezmoi update",
                "chezmoi not installed (set [chezmoi].repo or use `manul init --chezmoi-repo <repo>`)",
            );
            return;
        }
        let source = match chezmoi_source_dir() {
            Ok(source) => source,
            Err(e) => {
                self.runner.fail("chezmoi source-path", e);
                return;
            }
        };
        if !chezmoi_source_exists(&source) {
            self.runner.skip(
                "chezmoi update",
                format!(
                    "not initialized: no chezmoi source directory at {} (run `manul init --chezmoi-repo <repo>`)",
                    source.display()
                ),
            );
            return;
        }
        self.runner.command(
            "chezmoi update",
            "chezmoi",
            chezmoi_update_args(self.config.chezmoi_run_scripts),
        );
    }
    fn init(&mut self, chezmoi_repo: Option<&str>) {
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
        self.ensure("brew", "Homebrew", "bash", &["-c", "NONINTERACTIVE=1 bash -c \"$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)\""]);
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
            if let Err(e) = append_line_once(&home.join(".zprofile"), &line) {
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
    fn install_script(&mut self, pin_label: &str, label: &str, url: &str) {
        self.install_script_args(pin_label, label, url, &[]);
    }
    fn install_script_args(
        &mut self,
        pin_label: &str,
        label: &str,
        url: &str,
        script_args: &[&str],
    ) {
        let temp = match tempfile::NamedTempFile::new() {
            Ok(file) => file,
            Err(e) => {
                self.runner.fail(format!("install {label}"), e.to_string());
                return;
            }
        };
        let path = temp.path().to_owned();
        if !self.runner.command(
            format!("download {label} installer"),
            "curl",
            ["-fsSL", url, "-o", path.to_str().unwrap_or_default()],
        ) || self.runner.dry_run
        {
            return;
        }
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.runner.fail(format!("install {label}"), e.to_string());
                return;
            }
        };
        if let Err(e) = verify_sha(pin_label, &bytes, &self.config.pin_sha256) {
            self.runner.fail(format!("install {label}"), e);
            return;
        }
        if self.runner.command(
            format!("validate {label} installer"),
            "bash",
            ["-n", path.to_str().unwrap_or_default()],
        ) {
            let mut args = vec![path.to_string_lossy().into_owned()];
            args.extend(script_args.iter().map(|s| (*s).to_owned()));
            self.runner
                .command(format!("install {label}"), "bash", args);
        }
    }
    fn install_flutter(&mut self) {
        self.install_flutter_for(env::consts::OS);
    }
    /// Does the real work of [`Self::install_flutter`], taking the target OS
    /// as a parameter instead of reading `env::consts::OS` directly so tests
    /// can drive the unsupported-platform gate without needing to compile for
    /// (or run on) an actually-unsupported OS.
    fn install_flutter_for(&mut self, os: &str) {
        const LABEL: &str = "install Flutter SDK";
        let platform = match flutter_platform(os) {
            Ok(platform) => platform,
            Err(e) => {
                self.runner.fail(LABEL, e);
                return;
            }
        };
        let parent = self
            .config
            .flutter_dir
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        let pin = self
            .config
            .pin_sha256
            .iter()
            .find_map(|p| {
                p.split_once('|')
                    .filter(|(l, _)| *l == "flutter")
                    .map(|(_, h)| h)
            })
            .unwrap_or("");
        if !pin.is_empty() && !is_sha256_hex(pin) {
            self.runner
                .fail(LABEL, "flutter pin must be a 64-character SHA-256");
            return;
        }
        let archive_name = platform.archive_name();
        let extract_cmd =
            platform.extract_command(&format!("$tmp/{archive_name}"), "$MANUL_PARENT");
        let script = format!(
            r#"set -e
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
test -n "$MANUL_URL" -a -n "$MANUL_EXPECTED"
curl -fsSL "$MANUL_URL" -o "$tmp/{archive_name}"
actual=$({checksum_tool} "$tmp/{archive_name}" | cut -d' ' -f1)
test "$actual" = "$MANUL_EXPECTED"
test -z "$MANUL_PIN" || test "$actual" = "$MANUL_PIN"
mkdir -p "$MANUL_PARENT"
{extract_cmd}
"#,
            archive_name = archive_name,
            checksum_tool = platform.checksum_tool,
            extract_cmd = extract_cmd,
        );
        let manifest_url = platform.manifest_url();
        // Resolve the archive before anything is downloaded or extracted: an
        // unknown version or an incompatible platform/arch fails here. A
        // dry run never touches the network, so it only shows the command.
        let release = if self.runner.dry_run {
            FlutterRelease::default()
        } else {
            let selected =
                fetch_text(&manifest_url, "Flutter release manifest", &[]).and_then(|manifest| {
                    select_flutter_release(
                        &manifest,
                        &self.config.flutter_version,
                        arch,
                        platform.archive_ext,
                    )
                });
            match selected {
                Ok(release) => release,
                Err(e) => {
                    self.runner.fail(LABEL, e);
                    return;
                }
            }
        };
        let label = if self.config.flutter_version.is_empty() {
            LABEL.to_owned()
        } else {
            format!("{LABEL} {}", self.config.flutter_version)
        };
        self.runner.command_env(
            label,
            "bash",
            ["-c", script.as_str()],
            &[
                (OsString::from("MANUL_URL"), OsString::from(release.url)),
                (
                    OsString::from("MANUL_EXPECTED"),
                    OsString::from(release.sha256),
                ),
                (OsString::from("MANUL_PIN"), OsString::from(pin)),
                (
                    OsString::from("MANUL_PARENT"),
                    parent.as_os_str().to_owned(),
                ),
            ],
        );
    }
}

/// Downloads a small text document (a release manifest or release metadata)
/// into memory; `what` names it in error messages.
fn fetch_text(url: &str, what: &str, headers: &[&str]) -> Result<String, String> {
    let mut command = Command::new("curl");
    command.arg("-fsSL");
    for header in headers {
        command.args(["-H", header]);
    }
    let output = command
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not download {what}: {e}"))?;
    if !output.status.success() {
        return Err(format!("could not download {what} ({})", output.status));
    }
    String::from_utf8(output.stdout).map_err(|_| format!("{what} is not valid UTF-8"))
}

/// A stable `MAJOR.MINOR.PATCH` version, ordered numerically per component.
type StableVersion = (u64, u64, u64);

/// Parses a plain `MAJOR.MINOR.PATCH` version (no prefix, pre-release or
/// build suffix). Components are decimal digits without leading zeros, as in
/// SemVer, so `0.10.0` sorts after `0.9.0`.
fn parse_stable_version(text: &str) -> Option<StableVersion> {
    let mut parts = text.split('.');
    let mut next = || {
        let part = parts.next()?;
        let valid = !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'));
        if valid { part.parse().ok() } else { None }
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// Parses a release tag; only `vMAJOR.MINOR.PATCH` is accepted.
fn parse_release_tag(tag: &str) -> Option<StableVersion> {
    parse_stable_version(tag.strip_prefix('v')?)
}

/// The latest stable manul release, from GitHub's latest-release metadata.
#[derive(Debug, PartialEq, Eq)]
struct ManulRelease {
    tag: String,
    version: StableVersion,
}

/// Validates GitHub `releases/latest` metadata: drafts, prereleases and tags
/// other than `vMAJOR.MINOR.PATCH` are rejected.
fn select_manul_release(metadata: &str) -> Result<ManulRelease, String> {
    let value: serde_json::Value = serde_json::from_str(metadata)
        .map_err(|e| format!("invalid manul release metadata: {e}"))?;
    let flag = |key: &str| value.get(key).and_then(serde_json::Value::as_bool);
    if flag("draft") != Some(false) || flag("prerelease") != Some(false) {
        return Err("latest manul release is not a published stable release".into());
    }
    let tag = value
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .ok_or("manul release metadata has no tag_name")?;
    let version = parse_release_tag(tag)
        .ok_or_else(|| format!("manul release tag {tag:?} is not vMAJOR.MINOR.PATCH"))?;
    Ok(ManulRelease {
        tag: tag.to_owned(),
        version,
    })
}

/// Returns the release to install, or `None` when `installed` is already as
/// new as (or newer than) the latest stable release.
fn newer_manul_release(
    installed: &str,
    latest: ManulRelease,
) -> Result<Option<ManulRelease>, String> {
    let installed = parse_stable_version(installed)
        .ok_or_else(|| format!("installed manul version {installed:?} is not MAJOR.MINOR.PATCH"))?;
    Ok((latest.version > installed).then_some(latest))
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

/// The archive `manul init` downloads, resolved from the release manifest.
#[derive(Debug, Default, PartialEq, Eq)]
struct FlutterRelease {
    url: String,
    sha256: String,
}

/// Selects the Flutter SDK archive from an official release manifest.
///
/// An empty `version` selects the manifest's current stable release;
/// otherwise the release whose `version` matches exactly. The archive must be
/// built for `arch` (a missing `dart_sdk_arch` means x64, as in old
/// manifests) and have the platform's `archive_ext`. The manifest SHA-256 is
/// required and normalized to lowercase so it can be compared with
/// `shasum`/`sha256sum` output.
fn select_flutter_release(
    manifest: &str,
    version: &str,
    arch: &str,
    archive_ext: &str,
) -> Result<FlutterRelease, String> {
    let value: serde_json::Value = serde_json::from_str(manifest)
        .map_err(|e| format!("invalid Flutter release manifest: {e}"))?;
    let base_url = value
        .get("base_url")
        .and_then(serde_json::Value::as_str)
        .filter(|u| u.starts_with("https://"))
        .ok_or("Flutter release manifest has no https base_url")?;
    let releases = value
        .get("releases")
        .and_then(serde_json::Value::as_array)
        .ok_or("Flutter release manifest has no releases")?;
    fn field<'a>(r: &'a serde_json::Value, k: &str) -> Option<&'a str> {
        r.get(k).and_then(serde_json::Value::as_str)
    }
    let (wanted, candidates): (String, Vec<&serde_json::Value>) = if version.is_empty() {
        let hash = value
            .pointer("/current_release/stable")
            .and_then(serde_json::Value::as_str)
            .ok_or("Flutter release manifest has no current stable release")?;
        (
            "latest stable Flutter release".to_owned(),
            releases
                .iter()
                .filter(|r| field(r, "hash") == Some(hash))
                .collect(),
        )
    } else {
        let matches: Vec<_> = releases
            .iter()
            .filter(|r| field(r, "version") == Some(version))
            .collect();
        if matches.is_empty() {
            return Err(format!(
                "Flutter version {version} not found in the release manifest"
            ));
        }
        (format!("Flutter version {version}"), matches)
    };
    let suffix = format!(".{archive_ext}");
    let release = candidates
        .into_iter()
        .find(|r| {
            field(r, "dart_sdk_arch").unwrap_or("x64") == arch
                && field(r, "archive").is_some_and(|a| a.ends_with(&suffix))
        })
        .ok_or_else(|| format!("{wanted} has no {arch} {archive_ext} archive"))?;
    let archive = field(release, "archive").unwrap_or_default();
    if archive.starts_with('/') || archive.split('/').any(|part| part == "..") {
        return Err(format!("{wanted} has an unsafe archive path"));
    }
    let sha256 = field(release, "sha256")
        .filter(|h| is_sha256_hex(h))
        .ok_or_else(|| format!("{wanted} has no valid SHA-256 in the manifest"))?;
    Ok(FlutterRelease {
        url: format!("{}/{archive}", base_url.trim_end_matches('/')),
        sha256: sha256.to_ascii_lowercase(),
    })
}

/// Official Flutter release manifest/archive selection for the current OS.
///
/// Kept pure and independent of `cfg!(target_os = ..)` so the decision can be
/// unit-tested for every supported (and unsupported) platform without a
/// network call; the caller supplies `std::env::consts::OS` at runtime.
struct FlutterPlatform {
    manifest_os: &'static str,
    archive_ext: &'static str,
    checksum_tool: &'static str,
}

impl FlutterPlatform {
    fn archive_name(&self) -> String {
        format!("flutter.{}", self.archive_ext)
    }
    fn manifest_url(&self) -> String {
        format!(
            "https://storage.googleapis.com/flutter_infra_release/releases/releases_{}.json",
            self.manifest_os
        )
    }
    fn extract_command(&self, archive_path: &str, dest_dir: &str) -> String {
        match self.archive_ext {
            "zip" => format!("unzip -q \"{archive_path}\" -d \"{dest_dir}\""),
            _ => format!("tar -xJf \"{archive_path}\" -C \"{dest_dir}\""),
        }
    }
}

/// Human-readable label for the `flutter` step command, e.g.
/// `flutter upgrade` or `flutter upgrade --force`.
fn flutter_upgrade_label(args: &[&str]) -> String {
    std::iter::once("flutter")
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Arguments for `flutter channel <channel>`; the channel is one argument.
fn flutter_channel_args(channel: &str) -> [&str; 2] {
    ["channel", channel]
}

fn flutter_platform(os: &str) -> Result<FlutterPlatform, String> {
    match os {
        "macos" => Ok(FlutterPlatform {
            manifest_os: "macos",
            archive_ext: "zip",
            checksum_tool: "shasum -a 256",
        }),
        "linux" => Ok(FlutterPlatform {
            manifest_os: "linux",
            archive_ext: "tar.xz",
            checksum_tool: "sha256sum",
        }),
        other => Err(format!(
            "unsupported platform for Flutter SDK install: {other}"
        )),
    }
}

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
            formulae: brew_list_lines(["list", "--formula"])?,
            casks: brew_list_lines(["list", "--cask"])?,
        })
    }
    /// Mirrors `brew_item_installed`'s per-kind lookup semantics, but as an
    /// in-memory set membership check instead of a subprocess call.
    fn contains(&self, kind: &str, package: &str) -> bool {
        match kind {
            "tap" => self.taps.contains(package),
            "cask" => self.casks.contains(package),
            "brew" => self.formulae.contains(package),
            _ => self.formulae.contains(package) || self.casks.contains(package),
        }
    }
}

/// Runs `brew` with `args` and returns its stdout as a set of trimmed,
/// non-empty lines, or `None` if the command could not be run or exited
/// unsuccessfully.
/// Runs the read-only `cargo install --list` query (also during dry-run) and
/// returns the installed crate names.
fn cargo_install_list() -> Result<HashSet<String>, String> {
    let output = Command::new("cargo")
        .args(["install", "--list"])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    Ok(parse_cargo_install_list(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// Parses `cargo install --list` output into installed crate names. Crate
/// lines look like `name v1.2.3:` or `name v1.2.3 (source):`; the indented
/// lines below them list binaries and are ignored.
fn parse_cargo_install_list(text: &str) -> HashSet<String> {
    text.lines()
        .filter(|line| !line.starts_with(char::is_whitespace) && line.trim_end().ends_with(':'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let version = parts.next()?;
            version.starts_with('v').then(|| name.to_owned())
        })
        .collect()
}

/// Runs the read-only `uv tool list` query (also during dry-run) and returns
/// the normalized names of the installed uv tools.
fn uv_tool_list() -> Result<HashSet<String>, String> {
    let output = Command::new("uv")
        .args(["tool", "list"])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    Ok(parse_uv_tool_list(&String::from_utf8_lossy(&output.stdout)))
}

/// Parses `uv tool list` output into normalized tool names. Tool lines look
/// like `name v1.2.3`, optionally followed by annotations such as
/// `[required: >=1]` or a path; the `- executable` lines below them and any
/// other text are ignored.
fn parse_uv_tool_list(text: &str) -> HashSet<String> {
    text.lines()
        .filter(|line| !line.starts_with(char::is_whitespace) && !line.starts_with('-'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let version = parts.next()?.strip_prefix('v')?;
            (version.starts_with(|c: char| c.is_ascii_digit()) && uv_tool_name(name) == Some(name))
                .then(|| normalize_python_name(name))
        })
        .collect()
}

/// `chezmoi init` arguments. `--` ends option parsing before the
/// (already validated) repository; scripts are excluded from the initial
/// apply unless explicitly enabled.
fn chezmoi_init_args(repo: &str, apply: bool, run_scripts: bool) -> Vec<String> {
    let mut args = vec!["init".to_owned()];
    if apply {
        args.push("--apply".into());
        if !run_scripts {
            args.push("--exclude=scripts".into());
        }
    }
    args.push("--".into());
    args.push(repo.to_owned());
    args
}
/// `chezmoi update` arguments; never `--force`.
fn chezmoi_update_args(run_scripts: bool) -> Vec<String> {
    let mut args = vec!["update".to_owned()];
    if !run_scripts {
        args.push("--exclude=scripts".into());
    }
    args
}
/// The chezmoi source directory: `chezmoi source-path` when chezmoi is
/// installed (honours a custom `sourceDir`), otherwise chezmoi's default
/// `$XDG_DATA_HOME/chezmoi` (`~/.local/share/chezmoi`).
fn chezmoi_source_dir() -> Result<PathBuf, String> {
    if have("chezmoi") {
        let output = Command::new("chezmoi")
            .arg("source-path")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(format!("exited with {}", output.status));
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if path.is_empty() || !Path::new(&path).is_absolute() {
            return Err(format!("unexpected source path '{path}'"));
        }
        return Ok(PathBuf::from(path));
    }
    match env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(data) if data.is_absolute() => Ok(data.join("chezmoi")),
        _ => Ok(home_dir()?.join(".local/share/chezmoi")),
    }
}
/// Whether a chezmoi source directory is present. Only a missing path or an
/// empty directory counts as absent; anything else (including an unreadable
/// path or a non-directory) is treated as existing so it is never replaced.
fn chezmoi_source_exists(path: &Path) -> bool {
    match fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_some(),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

/// One Xcode listed by `xcodes installed`.
#[derive(Debug, PartialEq)]
struct InstalledXcode {
    key: [u32; 3],
    selected: bool,
}

/// Runs the local, read-only `xcodes installed` query.
fn xcodes_installed() -> Result<Vec<InstalledXcode>, String> {
    let output = Command::new("xcodes")
        .arg("installed")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    Ok(parse_xcodes_installed(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// Parses `xcodes installed` lines such as
/// `16.4 (16F6) (Selected) /Applications/Xcode-16.4.0.app`. Only stable
/// releases count: the version must be directly followed by the `(build)`
/// token, so `16.0 Beta 3 (…)` or `16.0 Release Candidate (…)` never match.
fn parse_xcodes_installed(text: &str) -> Vec<InstalledXcode> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let key = xcode_version_key(parts.next()?)?;
            parts.next()?.starts_with('(').then_some(())?;
            Some(InstalledXcode {
                key,
                selected: line.contains("(Selected)"),
            })
        })
        .collect()
}

/// Runs `xcodes runtimes` and returns the runtime names it marks as
/// installed or bundled with the selected Xcode.
fn xcodes_installed_runtimes() -> Result<HashSet<String>, String> {
    let output = Command::new("xcodes")
        .arg("runtimes")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    Ok(parse_xcodes_runtimes(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

/// Parses `xcodes runtimes` lines such as `iOS 26.0 (Installed)` or
/// `iOS 26.0 (Bundled with selected Xcode)` into installed runtime names.
fn parse_xcodes_runtimes(text: &str) -> HashSet<String> {
    text.lines()
        .filter_map(|line| {
            let (name, notes) = line.trim().split_once(" (")?;
            (notes.contains("Installed") || notes.contains("Bundled")).then(|| name.to_owned())
        })
        .collect()
}

/// Reads a project `.xcode-version` as data. Missing files yield `None`;
/// non-regular or oversized files and invalid contents are errors.
fn read_xcode_version_file(path: &Path) -> Result<Option<String>, String> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !metadata.is_file() || metadata.len() > 64 {
        return Err(format!(
            "{}: expected a regular file of at most 64 bytes",
            path.display()
        ));
    }
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_xcode_version_file(&text)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Whether the executable at `path` resolves into a pipx virtual environment
/// (`.../pipx/venvs/...`, or below `$PIPX_HOME`).
fn pipx_owned(path: &Path) -> bool {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let components: Vec<_> = resolved.components().map(|c| c.as_os_str()).collect();
    components
        .windows(2)
        .any(|pair| pair[0] == "pipx" && pair[1] == "venvs")
        || env::var_os("PIPX_HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())
            .is_some_and(|home| resolved.starts_with(fs::canonicalize(&home).unwrap_or(home)))
}

/// Runs the read-only `npm root --global` query (also during dry-run) and
/// returns the global `node_modules` directory.
fn npm_global_root() -> Result<PathBuf, String> {
    let output = Command::new("npm")
        .args(["root", "--global"])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if root.is_empty() || !Path::new(&root).is_absolute() {
        return Err(format!("unexpected global root '{root}'"));
    }
    Ok(PathBuf::from(root))
}

/// Executable names a global npm package provides: the `bin` entries of its
/// installed `package.json`, or — when it is not installed (or declares no
/// usable `bin`) — a best-effort guess from the package name
/// (`name`, and `scope-name` / `name` for `@scope/name`).
fn npm_executables(name: &str, package_dir: &Path) -> Vec<String> {
    let simple = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    let unscoped = name.rsplit('/').next().unwrap_or(name);
    let from_manifest = fs::read_to_string(package_dir.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|value| match value.get("bin")? {
            serde_json::Value::String(_) => Some(vec![unscoped.to_owned()]),
            serde_json::Value::Object(map) => Some(map.keys().cloned().collect()),
            _ => None,
        })
        .unwrap_or_default();
    let mut exes: Vec<String> = from_manifest.into_iter().filter(|e| simple(e)).collect();
    if exes.is_empty() {
        if let Some((scope, pkg)) = name.strip_prefix('@').and_then(|n| n.split_once('/')) {
            exes.push(format!("{scope}-{pkg}"));
        }
        exes.push(unscoped.to_owned());
        exes.retain(|e| simple(e));
    }
    exes
}

/// Returns the first `PATH` entry containing an executable named `program`.
fn find_in_path(program: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(program))
        .find(|path| path.is_file())
}

/// Classifies who owns the executable at `path`: `None` when it resolves
/// into npm's global `node_modules` (`npm_root`, canonicalized), otherwise
/// a short owner description such as `Homebrew`.
fn npm_foreign_owner(path: &Path, npm_root: &Path) -> Option<String> {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if resolved.starts_with(npm_root) {
        return None;
    }
    let brew_prefixes = env::var_os("HOMEBREW_PREFIX")
        .map(PathBuf::from)
        .into_iter()
        .chain(["/opt/homebrew", "/home/linuxbrew/.linuxbrew"].map(PathBuf::from));
    let homebrew = resolved
        .components()
        .any(|c| c.as_os_str() == "Cellar" || c.as_os_str() == "Caskroom")
        || brew_prefixes
            .into_iter()
            .any(|prefix| resolved.starts_with(prefix));
    Some(if homebrew {
        "Homebrew".to_owned()
    } else {
        "another package manager".to_owned()
    })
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

fn brew_item_installed(kind: &str, package: &str) -> bool {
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

fn mas_app_installed(package: &str) -> bool {
    Command::new("mas")
        .args(["list", package])
        .output()
        .ok()
        .is_some_and(|output| output.status.success() && !output.stdout.is_empty())
}

fn vscode_extension_installed(extension: &str) -> bool {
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

fn whalebrew_installed_command(image: &str) -> Option<String> {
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
/// Prints a non-fatal warning when the user's config.toml fails strict
/// validation, without letting that failure block the caller (`--help`,
/// which must render from embedded defaults regardless of user config
/// validity — see `run`).
fn warn_on_invalid_user_config() {
    if let Err(e) = Config::load() {
        eprintln!("warning: {e}");
    }
}

/// Handles the `config` subcommand: `manul config --path` prints the config
/// file path, and `manul config` opens it in an editor (creating it from the
/// template first if missing). Both resolve the config directory directly
/// (via `resolve_config_dir`) instead of going through `Config::load`'s
/// strict validation, and `manul config` only warns — never fails — when an
/// existing file has invalid TOML or an unknown key, so a broken config
/// remains editable.
fn config_command(args: &[String]) -> Result<i32, String> {
    let config_dir = Config::resolve_config_dir()?;
    let path = config_dir.join("config.toml");
    if args == ["--path"] {
        println!("{}", path.display());
        return Ok(0);
    }
    if !path.is_file() {
        fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
        fs::write(&path, USER_CONFIG_TEMPLATE).map_err(|e| e.to_string())?;
        println!("created: {}", path.display());
    } else if let Err(e) = Config::default().apply_file(&path) {
        eprintln!("warning: {e}");
        eprintln!(
            "warning: opening it anyway — fix the error above, or delete the file to regenerate the template"
        );
    }
    let editor = resolve_editor(env::var("VISUAL").ok(), env::var("EDITOR").ok());
    let argv = editor_argv(&editor, &path);
    let (program, rest) = argv.split_first().ok_or("error: empty editor command")?;
    Ok(Command::new(program)
        .args(rest)
        .status()
        .map_err(|e| e.to_string())?
        .code()
        .unwrap_or(1))
}
/// Picks the editor command to use: `VISUAL`, then `EDITOR`, then `vi`.
fn resolve_editor(visual: Option<String>, editor: Option<String>) -> String {
    visual.or(editor).unwrap_or_else(|| "vi".to_owned())
}
/// Builds the argv vector to invoke the configured editor on `path`, without
/// shell evaluation of the `VISUAL`/`EDITOR` value.
///
/// The editor string is split on whitespace only, so quoted arguments with
/// embedded spaces (e.g. `EDITOR="my editor" --wait`) are not supported; this
/// mirrors the limitation noted in the originating issue.
fn editor_argv(editor: &str, path: &Path) -> Vec<String> {
    let mut argv: Vec<String> = editor.split_whitespace().map(str::to_owned).collect();
    if argv.is_empty() {
        argv.push("vi".to_owned());
    }
    argv.push(path.display().to_string());
    argv
}
fn brew_command(config: &mut Config, args: &[String]) -> Result<i32, String> {
    let usage = "usage: manul brew install|update|uninstall [--]TYPE PACKAGE\n\
                 TYPE: brew|formula|cask|mas|vscode|whalebrew\n\
                 the TYPE argument may omit --; formulae and casks also support the legacy PACKAGE-only form";
    let (action, kind, package) = match args {
        [action, package] => (action.as_str(), "auto", package),
        [action, kind, package] => {
            let kind = kind.strip_prefix("--").unwrap_or(kind);
            if !matches!(
                kind,
                "brew" | "formula" | "cask" | "mas" | "vscode" | "whalebrew"
            ) {
                return Err(usage.into());
            }
            (action.as_str(), kind, package)
        }
        _ => return Err(usage.into()),
    };
    if !matches!(action, "install" | "update" | "uninstall") {
        return Err(usage.into());
    }
    if !valid_brew_package(package) {
        return Err(format!("error: invalid package name: {package}"));
    }
    let kind = if kind == "formula" { "brew" } else { kind };
    if kind == "whalebrew" && !have("whalebrew") {
        return Err("error: whalebrew is not installed".into());
    }
    let required = match (kind, action) {
        ("auto" | "brew" | "cask", _) => "brew",
        ("vscode", _) => "code",
        ("whalebrew", "update") => "docker",
        (other, _) => other,
    };
    if !have(required) {
        return Err(format!("error: {required} is not installed"));
    }
    let installed = managed_item_installed(kind, package);
    if action == "install" {
        if !installed && !managed_item_command("install", kind, package)? {
            return Ok(1);
        }
        let saved_kind = if kind == "auto" {
            if brew_item_installed("cask", package) {
                "cask"
            } else {
                "brew"
            }
        } else {
            kind
        };
        if config_contains(config, saved_kind, package) {
            println!("already in {}: {package}", config.user_config().display());
        } else {
            config_add(config, saved_kind, package.clone());
            save_brew(config)?;
            println!("added to {}: {package}", config.user_config().display());
        }
    } else if action == "update" {
        if !installed {
            return Err(format!("error: {package} is not installed"));
        }
        let update_kind = if kind == "auto" && brew_item_installed("cask", package) {
            "cask"
        } else {
            kind
        };
        if !managed_item_command("update", update_kind, package)? {
            return Ok(1);
        }
    } else if action == "uninstall" {
        if installed && !managed_item_command("uninstall", kind, package)? {
            return Ok(1);
        }
        if config_remove(config, kind, package) {
            save_brew(config)?;
            println!("removed from {}: {package}", config.user_config().display());
        } else {
            println!("not in {}: {package}", config.user_config().display());
        }
    }
    Ok(0)
}

fn managed_item_installed(kind: &str, package: &str) -> bool {
    match kind {
        "auto" => brew_item_installed("package", package),
        "brew" | "cask" => brew_item_installed(kind, package),
        "mas" => mas_app_installed(package),
        "vscode" => vscode_extension_installed(package),
        "whalebrew" => whalebrew_installed_command(package).is_some(),
        _ => false,
    }
}

fn managed_item_command(action: &str, kind: &str, package: &str) -> Result<bool, String> {
    let mut command = match (action, kind) {
        ("install", "auto") => {
            let mut command = Command::new("brew");
            command.args(["install", package]);
            command
        }
        ("install", "brew") => {
            let mut command = Command::new("brew");
            command.args(["install", "--formula", package]);
            command
        }
        ("install", "cask") => {
            let mut command = Command::new("brew");
            command.args(["install", "--cask", package]);
            command
        }
        ("install", "mas") => {
            let mut command = Command::new("mas");
            command.args(["install", package]);
            command
        }
        ("install", "vscode") => {
            let mut command = Command::new("code");
            command.args(["--install-extension", package]);
            command
        }
        ("install", "whalebrew") => {
            let mut command = Command::new("whalebrew");
            command.args(["install", package]);
            command
        }
        ("update", "auto" | "brew") => {
            let mut command = Command::new("brew");
            command.args(["upgrade", "--formula", package]);
            command
        }
        ("update", "cask") => {
            let mut command = Command::new("brew");
            command.args(["upgrade", "--cask", "--yes", "--no-quit", package]);
            command
        }
        ("update", "mas") => {
            let mut command = Command::new("mas");
            command.args(["update", package]);
            command
        }
        ("update", "vscode") => {
            let mut command = Command::new("code");
            command.args(["--install-extension", package, "--force"]);
            command
        }
        ("update", "whalebrew") => {
            let mut command = Command::new("docker");
            command.args(["pull", package]);
            command
        }
        ("uninstall", "auto") => {
            let mut command = Command::new("brew");
            command.args(["uninstall", package]);
            command
        }
        ("uninstall", "brew") => {
            let mut command = Command::new("brew");
            command.args(["uninstall", "--formula", package]);
            command
        }
        ("uninstall", "cask") => {
            let mut command = Command::new("brew");
            command.args(["uninstall", "--cask", package]);
            command
        }
        ("uninstall", "mas") => {
            let mut command = Command::new("mas");
            command.args(["uninstall", package]);
            command
        }
        ("uninstall", "vscode") => {
            let mut command = Command::new("code");
            command.args(["--uninstall-extension", package]);
            command
        }
        ("uninstall", "whalebrew") => {
            let installed_command = whalebrew_installed_command(package)
                .ok_or_else(|| format!("error: Whalebrew image is not installed: {package}"))?;
            let mut command = Command::new("whalebrew");
            command.args(["uninstall", &installed_command]);
            command
        }
        _ => return Err("error: unsupported package operation".into()),
    };
    command
        .status()
        .map(|status| status.success())
        .map_err(|error| error.to_string())
}

fn config_contains(config: &Config, kind: &str, package: &str) -> bool {
    match kind {
        "brew" => {
            config.brew_brews.iter().any(|item| item == package)
                || config
                    .legacy_brew_packages
                    .iter()
                    .any(|item| item == package)
        }
        "cask" => {
            config.brew_casks.iter().any(|item| item == package)
                || config
                    .legacy_brew_packages
                    .iter()
                    .any(|item| item == package)
        }
        "mas" => config.brew_mas.iter().any(|item| item == package),
        "vscode" => config.brew_vscode.iter().any(|item| item == package),
        "whalebrew" => config.brew_whalebrew.iter().any(|item| item == package),
        _ => false,
    }
}

fn config_add(config: &mut Config, kind: &str, package: String) {
    match kind {
        "brew" => config.brew_brews.push(package),
        "cask" => config.brew_casks.push(package),
        "mas" => config.brew_mas.push(package),
        "vscode" => config.brew_vscode.push(package),
        "whalebrew" => config.brew_whalebrew.push(package),
        _ => {}
    }
}

fn config_remove(config: &mut Config, kind: &str, package: &str) -> bool {
    let before = config.brew_brews.len()
        + config.brew_casks.len()
        + config.brew_mas.len()
        + config.brew_vscode.len()
        + config.brew_whalebrew.len()
        + config.legacy_brew_packages.len();
    match kind {
        "brew" => config.brew_brews.retain(|item| item != package),
        "cask" => config.brew_casks.retain(|item| item != package),
        "mas" => config.brew_mas.retain(|item| item != package),
        "vscode" => config.brew_vscode.retain(|item| item != package),
        "whalebrew" => config.brew_whalebrew.retain(|item| item != package),
        "auto" => {
            config.brew_brews.retain(|item| item != package);
            config.brew_casks.retain(|item| item != package);
            config.legacy_brew_packages.retain(|item| item != package);
        }
        _ => {}
    }
    before
        != config.brew_brews.len()
            + config.brew_casks.len()
            + config.brew_mas.len()
            + config.brew_vscode.len()
            + config.brew_whalebrew.len()
            + config.legacy_brew_packages.len()
}

/// Homebrew's own classification of a package name, independent of whether
/// it happens to be installed right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrewKind {
    Formula,
    Cask,
    /// Homebrew has no formula or cask by this name, claims both (a
    /// same-named formula+cask pair), or could not be queried at all
    /// (offline, `brew` missing, malformed output). The caller must not
    /// guess in this case.
    Unresolved,
}

/// Classifies `brew info --json=v2 PACKAGE`-shaped JSON: a legacy package
/// name is a formula when only `formulae` is non-empty, a cask when only
/// `casks` is non-empty, and unresolved otherwise (neither present, both
/// present, or the JSON itself is not the expected shape).
fn brew_info_kind(json: &str) -> BrewKind {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return BrewKind::Unresolved;
    };
    let is_non_empty_array = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    match (is_non_empty_array("formulae"), is_non_empty_array("casks")) {
        (true, false) => BrewKind::Formula,
        (false, true) => BrewKind::Cask,
        _ => BrewKind::Unresolved,
    }
}

/// Queries Homebrew metadata for `package`'s real type, regardless of
/// whether it is currently installed.
fn brew_lookup_kind(package: &str) -> BrewKind {
    let Ok(output) = Command::new("brew")
        .args(["info", "--json=v2", package])
        .output()
    else {
        return BrewKind::Unresolved;
    };
    brew_info_kind(&String::from_utf8_lossy(&output.stdout))
}

/// Resolves a legacy `packages` entry to its real Homebrew type. Trusts a
/// currently-installed state first (cheap and unambiguous), then falls back
/// to querying Homebrew metadata so an absent cask is never misclassified as
/// a formula (see GitHub issue #117).
fn classify_legacy_brew_package(package: &str) -> BrewKind {
    if brew_item_installed("cask", package) {
        BrewKind::Cask
    } else if brew_item_installed("brew", package) {
        BrewKind::Formula
    } else {
        brew_lookup_kind(package)
    }
}

/// Drains `config.legacy_brew_packages`, classifying each entry with
/// `classify` and sorting it into `brew_casks`/`brew_brews`, or leaving it in
/// `legacy_brew_packages` when unresolved so callers never guess. Takes the
/// classifier as a parameter so this migration logic is unit-testable
/// without shelling out to a real `brew` (see the tests module).
fn migrate_legacy_brew_packages(config: &mut Config, classify: impl Fn(&str) -> BrewKind) {
    for p in std::mem::take(&mut config.legacy_brew_packages) {
        match classify(&p) {
            BrewKind::Cask => {
                if !config.brew_casks.contains(&p) {
                    config.brew_casks.push(p);
                }
            }
            BrewKind::Formula => {
                if !config.brew_brews.contains(&p) {
                    config.brew_brews.push(p);
                }
            }
            BrewKind::Unresolved => {
                // Don't guess: keep it as an unresolved legacy entry (see
                // the "unresolved_packages" key below) rather than writing
                // it into `brews`/`casks` under an assumed type.
                if !config.legacy_brew_packages.contains(&p) {
                    config.legacy_brew_packages.push(p);
                }
            }
        }
    }
}

fn save_brew(config: &mut Config) -> Result<(), String> {
    migrate_legacy_brew_packages(config, classify_legacy_brew_package);
    write_brew_config(config)
}

/// Rewrites the user's `[brew]` table from `config`'s current in-memory
/// state (no classification — that is `migrate_legacy_brew_packages`'s job).
/// Split out from `save_brew` so the on-disk rendering/round-trip can be unit
/// tested without invoking a real `brew` process.
fn write_brew_config(config: &mut Config) -> Result<(), String> {
    fs::create_dir_all(&config.config_dir).map_err(|e| e.to_string())?;
    let path = config.user_config();
    let text = fs::read_to_string(&path).unwrap_or_else(|_| USER_CONFIG_TEMPLATE.into());
    // Older manul versions could mis-save root-level settings after [brew];
    // `Config::apply_str` already recovers those into memory. Since the
    // rewrite below discards every physical line inside [brew], capture the
    // recognized ones here so they get written back at the root instead of
    // being silently dropped.
    let recovered = crate::config::misplaced_root_settings(&text)?;
    let mut out = Vec::new();
    let mut in_brew = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed == "[brew]" {
            in_brew = true;
            continue;
        }
        if in_brew && trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_brew = false;
        }
        if !in_brew {
            out.push(line.to_owned());
        }
    }
    if !recovered.is_empty() {
        let mut table = toml::Table::new();
        for (key, value) in recovered {
            table.insert(key, value);
        }
        out.push(String::new());
        out.push(
            toml::to_string(&table)
                .map_err(|e| format!("failed to render recovered settings: {e}"))?
                .trim_end()
                .to_owned(),
        );
    }
    out.push(String::new());
    out.push("[brew]".into());
    for (key, values) in [
        ("taps", &config.brew_taps),
        ("brews", &config.brew_brews),
        ("casks", &config.brew_casks),
        ("mas", &config.brew_mas),
        ("vscode", &config.brew_vscode),
        ("whalebrew", &config.brew_whalebrew),
        ("unresolved_packages", &config.legacy_brew_packages),
    ] {
        out.push(format!("{key} = ["));
        out.extend(values.iter().map(|v| format!("  \"{v}\",")));
        out.push("]".into());
    }
    let rendered = format!("{}\n", out.join("\n"));
    toml::from_str::<toml::Table>(&rendered)
        .map_err(|e| format!("refusing to write invalid Homebrew configuration: {e}"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(&config.config_dir).map_err(|e| e.to_string())?;
    write!(tmp, "{rendered}").map_err(|e| e.to_string())?;
    tmp.persist(&path).map_err(|e| e.to_string())?;
    Ok(())
}
fn project_command(config: &Config, args: &[String]) -> Result<i32, String> {
    let action = args.first().map(String::as_str).unwrap_or("");
    if action == "hooks" {
        return project_hooks_command(config, &args[1..]);
    }
    let supplied = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or(env::current_dir().map_err(|e| e.to_string())?);
    let registry = Registry::new(config);
    match action {
        "list" => {
            for path in registry.entries()? {
                println!(
                    "{}{}",
                    path.display(),
                    if path.is_dir() {
                        ""
                    } else {
                        "  (missing — run 'manul project prune')"
                    }
                );
            }
        }
        "prune" => {
            let removed = registry.prune()?;
            if removed.is_empty() {
                println!("nothing to prune");
            } else {
                for p in removed {
                    println!("pruned: {}", p.display());
                }
            }
        }
        "add" | "init" => {
            let root = supplied
                .canonicalize()
                .map_err(|_| format!("error: no such directory: {}", supplied.display()))?;
            let conf = root.join(".manul.conf");
            if action == "init" && !conf.is_file() {
                fs::write(&conf, PROJECT_CONFIG_TEMPLATE).map_err(|e| e.to_string())?;
                println!("created: {}", conf.display());
            }
            if !conf.is_file() {
                return Err(format!("error: {} has no .manul.conf", root.display()));
            }
            registry.add(&root)?;
            println!("registered: {}", root.display());
        }
        "remove" => {
            let root = if supplied.exists() {
                supplied.canonicalize().map_err(|e| e.to_string())?
            } else if supplied.is_absolute() {
                supplied
            } else {
                env::current_dir()
                    .map_err(|e| e.to_string())?
                    .join(supplied)
            };
            if registry.remove(&root)? {
                println!("removed: {}", root.display());
            } else {
                return Ok(1);
            }
        }
        "refresh" => {
            let start = supplied
                .canonicalize()
                .map_err(|_| format!("error: no such directory: {}", supplied.display()))?;
            let root = projects::find_root(&start)
                .ok_or_else(|| "error: no surrounding .manul.conf".to_owned())?;
            let mut app = App {
                config: config.clone(),
                runner: Runner::new(false),
                brew_checked: false,
                self_updated: false,
                xcode_done: false,
                chezmoi_done: false,
            };
            let p = projects::load(&root)?;
            app.install_skills(false, Some((&root, &p)));
            app.runner.summary();
            return Ok(i32::from(app.runner.failed));
        }
        _ => {
            return Err(format!(
                "usage: manul project add|remove|list|prune|init|refresh [PATH]\n       {PROJECT_HOOKS_USAGE}"
            ));
        }
    }
    Ok(0)
}
const PROJECT_HOOKS_USAGE: &str = "usage: manul project hooks [-n|--dry-run] [--all | PATH]";

#[derive(Debug, Default, PartialEq)]
struct HooksOptions {
    dry_run: bool,
    all: bool,
    path: Option<PathBuf>,
}

fn parse_hooks_args(args: &[String]) -> Result<HooksOptions, String> {
    let mut o = HooksOptions::default();
    for arg in args {
        match arg.as_str() {
            "-n" | "--dry-run" => o.dry_run = true,
            "--all" => o.all = true,
            a if a.starts_with('-') => {
                return Err(format!("error: unknown option {a}\n{PROJECT_HOOKS_USAGE}"));
            }
            _ if o.path.is_some() => {
                return Err(format!(
                    "error: only one PATH allowed\n{PROJECT_HOOKS_USAGE}"
                ));
            }
            _ => o.path = Some(PathBuf::from(arg)),
        }
    }
    if o.all && o.path.is_some() {
        return Err(format!(
            "error: --all and PATH are mutually exclusive\n{PROJECT_HOOKS_USAGE}"
        ));
    }
    Ok(o)
}

/// `manul project hooks`: installs pre-commit hooks for one registered
/// project (PATH, default the current directory, like the other `project`
/// subcommands) or every registered project with `--all`. Trust-sensitive:
/// pre-commit fetches and installs hook code the repository declares, so the
/// command is explicit and never part of the normal step sequence.
fn project_hooks_command(config: &Config, args: &[String]) -> Result<i32, String> {
    let options = parse_hooks_args(args)?;
    let registered = Registry::new(config).entries()?;
    let targets = if options.all {
        registered
    } else {
        let supplied = match options.path {
            Some(path) => path,
            None => env::current_dir().map_err(|e| e.to_string())?,
        };
        if !supplied.is_dir() {
            return Err(format!("error: no such directory: {}", supplied.display()));
        }
        let root = projects::registered_root(&supplied, &registered).ok_or_else(|| {
            format!(
                "error: {} is not a registered project (see 'manul project add')",
                supplied.display()
            )
        })?;
        vec![root]
    };
    let mut runner = Runner::new(options.dry_run);
    runner.step("Project hooks: install pre-commit hooks");
    install_project_hooks(&mut runner, &targets);
    runner.summary();
    Ok(i32::from(runner.failed))
}

fn install_project_hooks(runner: &mut Runner, targets: &[PathBuf]) {
    if targets.is_empty() {
        runner.skip(
            "pre-commit hooks",
            "no registered projects (see 'project add')",
        );
        return;
    }
    let mut eligible = Vec::new();
    for root in targets {
        match projects::hooks_skip_reason(root) {
            Some(reason) => runner.skip(format!("pre-commit hooks {}", root.display()), reason),
            None => eligible.push(root),
        }
    }
    if eligible.is_empty() {
        return;
    }
    if !have("pre-commit") {
        runner.fail(
            "pre-commit hooks",
            "pre-commit not found on PATH; add \"pre-commit\" to [uv] tools and run 'manul --only uv-tools'",
        );
        return;
    }
    for root in eligible {
        runner.command_at(
            format!("pre-commit hooks {}", root.display()),
            root,
            "pre-commit",
            projects::PRE_COMMIT_INSTALL_ARGS,
        );
    }
}
fn usage(config: &Config) {
    println!(
        "Usage: manul [options] [step-id ...]\n\nOptions:\n  -h, --help\n  -V, --version\n  -n, --dry-run\n  -l, --list\n  -o, --only IDS\n  -s, --skip IDS\n\nSubcommands:\n  init [--chezmoi-repo REPO]\n  project add|remove|list|prune|init|refresh [PATH]\n  project hooks [-n|--dry-run] [--all | PATH]\n  brew install|update|uninstall [--]TYPE PACKAGE\n    TYPE: brew|formula|cask|mas|vscode|whalebrew\n  config [--path]\n\nAvailable steps:"
    );
    list_steps(config);
}
fn list_steps(config: &Config) {
    for step in ordered_steps(config) {
        println!(
            "{:<20} {}{}",
            step.id,
            step.title,
            if configured_step_disabled(config, step.id) {
                " (skipped by config)"
            } else {
                ""
            }
        );
    }
}
/// True only when `target`, once canonicalized, is strictly inside the
/// canonicalized `home` directory: never equal to it, never outside it, and
/// never `/`. Defense in depth for destructive cleanup commands — `home`
/// itself is already validated by [`home_dir`], but every individual
/// deletion target is re-verified before it can be handed to `rm -rf`.
fn is_strictly_within_home(home: &Path, target: &Path) -> bool {
    let Ok(canonical_home) = home.canonicalize() else {
        return false;
    };
    if canonical_home == Path::new("/") || canonical_home.as_os_str().is_empty() {
        return false;
    }
    let Ok(canonical_target) = target.canonicalize() else {
        return false;
    };
    canonical_target != canonical_home && canonical_target.starts_with(&canonical_home)
}
fn append_line_once(path: &Path, line: &str) -> Result<(), String> {
    let existing = fs::read_to_string(path).unwrap_or_default();
    if existing.lines().any(|candidate| candidate == line) {
        return Ok(());
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}
/// The single rollback copy kept next to an installed executable.
fn backup_path(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}
/// Copies `source` into a temporary file in `dir`, preserving its
/// permissions and syncing it to disk. The file is deleted when the returned
/// path is dropped unless it is persisted.
fn stage_copy(source: &Path, dir: &Path, prefix: &str) -> Result<tempfile::TempPath, String> {
    let mut source_file = fs::File::open(source).map_err(|e| e.to_string())?;
    let mut staged = tempfile::Builder::new()
        .prefix(prefix)
        .tempfile_in(dir)
        .map_err(|e| e.to_string())?;
    std::io::copy(&mut source_file, staged.as_file_mut()).map_err(|e| e.to_string())?;
    staged
        .as_file()
        .set_permissions(
            fs::metadata(source)
                .map_err(|e| e.to_string())?
                .permissions(),
        )
        .map_err(|e| e.to_string())?;
    staged.as_file().sync_all().map_err(|e| e.to_string())?;
    // Close the handle so the staged executable can be run for verification.
    Ok(staged.into_temp_path())
}
/// Checks that a staged executable is a non-empty, executable manul binary
/// reporting `expected_version`.
fn verify_manul_binary(staged: &Path, expected_version: &str) -> Result<(), String> {
    let metadata = fs::metadata(staged).map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err("replacement binary is empty or not a file".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return Err("replacement binary is not executable".to_owned());
        }
    }
    // A process forked concurrently while the staged file was still open for
    // writing can briefly hold that descriptor, making exec fail with ETXTBSY.
    let mut attempts = 0;
    let output = loop {
        match Command::new(staged)
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => break result.map_err(|e| format!("replacement binary does not run: {e}"))?,
        }
    };
    let reported = String::from_utf8_lossy(&output.stdout);
    let reported = reported.trim();
    if !output.status.success() || reported != format!("manul {expected_version}") {
        return Err(format!(
            "replacement binary reported {reported:?}, expected \"manul {expected_version}\""
        ));
    }
    Ok(())
}
/// Transactionally replaces `destination` with `source`: the replacement is
/// staged next to `destination`, verified, the current executable is copied to
/// the single `<destination>.bak` rollback path, and the replacement is
/// activated with an atomic rename. Temporary files are removed on every path
/// and `destination` is left untouched on any failure.
fn install_executable(
    source: &Path,
    destination: &Path,
    verify: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let parent = destination
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", destination.display()))?;
    let staged = stage_copy(source, parent, ".manul-update-")?;
    verify(&staged)?;
    if destination.exists() {
        let backup = stage_copy(destination, parent, ".manul-backup-")?;
        backup
            .persist(backup_path(destination))
            .map_err(|e| format!("backup failed: {}", e.error))?;
    }
    staged
        .persist(destination)
        .map_err(|e| format!("activation failed: {}", e.error))?;
    Ok(())
}
/// Index of the first step a process should run: everything up to and
/// including `self` when resuming after a self-update handoff, else all.
fn resume_index(steps: &[&Step], resuming: bool) -> usize {
    if !resuming {
        return 0;
    }
    steps
        .iter()
        .position(|step| step.id == "self")
        .map_or(0, |index| index + 1)
}
/// The final exit code once a handed-off process exited with `code`: failures
/// recorded before the handoff still make the invocation fail.
fn combine_exit_code(failed_before: bool, code: i32) -> i32 {
    if failed_before && code == 0 { 1 } else { code }
}
/// What the parent does once the handed-off process exited.
#[derive(Debug, PartialEq, Eq)]
enum HandoffOutcome {
    /// Startup succeeded: keep the new binary and exit with this code.
    Propagate(i32),
    /// The new binary failed before its startup marker: roll back.
    Rollback,
}
fn handoff_outcome(started: bool, code: Option<i32>) -> HandoffOutcome {
    if started {
        // Killed by a signal after startup still counts as a failure.
        HandoffOutcome::Propagate(code.unwrap_or(1))
    } else {
        HandoffOutcome::Rollback
    }
}
/// Runs `command` to completion, retrying briefly while a freshly written
/// executable is still busy (ETXTBSY) from a concurrently forked descriptor.
fn status_retrying_busy(command: &mut Command) -> std::io::Result<std::process::ExitStatus> {
    let mut attempts = 0;
    loop {
        match command.status() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}
/// Continues this invocation under the freshly installed binary with the same
/// arguments. The child runs with the private guard (it resumes after the
/// `self` step and never updates again) and a private startup-marker path. If
/// it exits without creating the marker, `<install>.bak` is restored and the
/// previous version is run once with the same guard. Returns the exit code to
/// propagate; the marker directory is removed on every path.
fn hand_off_after_self_update(install: &Path, args: &[String]) -> i32 {
    let marker_dir = match tempfile::tempdir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!(
                "error: manul was updated but could not restart ({e}); rerun manul to continue"
            );
            return 1;
        }
    };
    let marker = marker_dir.path().join("started");
    println!(
        "\nmanul: restarting the updated binary to continue this run: {}",
        install.display()
    );
    let status = status_retrying_busy(
        Command::new(install)
            .args(args)
            .env(SELF_UPDATE_GUARD_ENV, "1")
            .env(SELF_UPDATE_MARKER_ENV, &marker),
    );
    let started = marker.exists();
    let code = status.as_ref().ok().and_then(|status| status.code());
    let detail = match &status {
        Ok(status) => status.to_string(),
        Err(e) => e.to_string(),
    };
    drop(marker_dir);
    match handoff_outcome(started, code) {
        HandoffOutcome::Propagate(code) => code,
        HandoffOutcome::Rollback => {
            let backup = backup_path(install);
            eprintln!(
                "error: updated manul failed to start ({detail}); restoring the previous version from {}",
                backup.display()
            );
            if let Err(e) = restore_backup(install) {
                eprintln!("error: rollback failed: {e}");
                return 1;
            }
            println!("manul: continuing this run with the restored previous version");
            match status_retrying_busy(
                Command::new(install)
                    .args(args)
                    .env(SELF_UPDATE_GUARD_ENV, "1")
                    .env_remove(SELF_UPDATE_MARKER_ENV),
            ) {
                // The self-update itself failed, so even a clean run of the
                // restored version exits non-zero.
                Ok(status) => status.code().filter(|&code| code != 0).unwrap_or(1),
                Err(e) => {
                    eprintln!("error: could not run the restored manul: {e}");
                    1
                }
            }
        }
    }
}
/// Atomically restores `<install>.bak` over `install`, keeping the backup.
fn restore_backup(install: &Path) -> Result<(), String> {
    let parent = install
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", install.display()))?;
    stage_copy(&backup_path(install), parent, ".manul-rollback-")?
        .persist(install)
        .map_err(|e| e.error.to_string())
}
fn print_auth_reminder() {
    println!(
        "\n⚠ Manual authentication still required\n  gh             gh auth login\n  Claude Code    claude → /login\n  Codex          sign in on first run\n  Antigravity    sign in on first run\n  Cursor         cursor-agent login\n  Kiro           sign in on first run\n  Copilot        GitHub sign-in on first run\n  OpenCode       opencode auth login\n  Kilo           sign in on first run\n  Picsart        gen-ai login"
    );
}
pub fn verify_sha(label: &str, bytes: &[u8], pins: &[String]) -> Result<(), String> {
    let Some(expected) = pins.iter().find_map(|x| {
        x.split_once('|')
            .filter(|(l, _)| *l == label)
            .map(|(_, h)| h)
    }) else {
        return Ok(());
    };
    let actual = format!("{:x}", Sha256::digest(bytes));
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{label} installer checksum mismatch (expected {expected}, got {actual})"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FlutterUpgradeMode;
    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    #[test]
    fn parses_project_hooks_arguments() {
        let args = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_hooks_args(&[]).unwrap(), HooksOptions::default());
        assert_eq!(
            parse_hooks_args(&args(&["--dry-run", "repo"])).unwrap(),
            HooksOptions {
                dry_run: true,
                all: false,
                path: Some(PathBuf::from("repo")),
            }
        );
        assert!(parse_hooks_args(&args(&["-n", "--all"])).unwrap().all);
        assert!(parse_hooks_args(&args(&["--all", "repo"])).is_err());
        assert!(parse_hooks_args(&args(&["a", "b"])).is_err());
        assert!(parse_hooks_args(&args(&["--overwrite"])).is_err());
    }
    #[test]
    fn project_hooks_skip_ineligible_projects_without_running_anything() {
        let dir = tempfile::tempdir().unwrap();
        let mut runner = Runner::new(true);
        install_project_hooks(&mut runner, &[dir.path().to_owned()]);
        assert!(!runner.failed);
        assert_eq!(runner.results.len(), 1);
        assert_eq!(runner.results[0].kind, ResultKind::Skipped);
        assert_eq!(runner.results[0].detail, "no .pre-commit-config.yaml");
        let mut runner = Runner::new(true);
        install_project_hooks(&mut runner, &[]);
        assert_eq!(runner.results[0].kind, ResultKind::Skipped);
    }
    #[test]
    fn flutter_upgrade_command_follows_mode() {
        assert_eq!(
            flutter_upgrade_label(FlutterUpgradeMode::Safe.upgrade_args()),
            "flutter upgrade"
        );
        assert_eq!(
            flutter_upgrade_label(FlutterUpgradeMode::Force.upgrade_args()),
            "flutter upgrade --force"
        );
    }
    #[test]
    fn flutter_channel_command_passes_single_argument() {
        let args = flutter_channel_args("beta");
        assert_eq!(args, ["channel", "beta"]);
        assert_eq!(flutter_upgrade_label(&args), "flutter channel beta");
    }
    #[test]
    fn parses_cargo_install_list() {
        let text = "cargo-edit v0.13.0:\n    cargo-add\n    cargo-rm\n\
                    cargo-nextest v0.9.72 (registry+https://github.com/rust-lang/crates.io-index):\n    cargo-nextest\n\
                    my-tool v0.1.0 (/Users/demo/src/my-tool):\n    my-tool\n\
                    \n\
                    garbage line\n\
                    notversion x:\n";
        let installed = parse_cargo_install_list(text);
        let mut names: Vec<_> = installed.iter().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["cargo-edit", "cargo-nextest", "my-tool"]);
        assert!(parse_cargo_install_list("").is_empty());
    }
    #[test]
    fn cargo_tools_is_opt_in_and_follows_rust() {
        let config = Config::default();
        let ids: Vec<_> = ordered_steps(&config).iter().map(|s| s.id).collect();
        let rust = ids.iter().position(|id| *id == "rust").unwrap();
        assert_eq!(ids[rust + 1], "cargo-tools");
        assert!(configured_step_disabled(&config, "cargo-tools"));
        assert!(!should_run("cargo-tools", &[], &[], true));
        assert!(should_run(
            "cargo-tools",
            &args(&["cargo-tools"]),
            &[],
            true
        ));
    }
    #[test]
    fn npm_tools_follows_cargo_tools_and_is_enabled() {
        let config = Config::default();
        let ids: Vec<_> = ordered_steps(&config).iter().map(|s| s.id).collect();
        let cargo = ids.iter().position(|id| *id == "cargo-tools").unwrap();
        assert_eq!(ids[cargo + 1], "npm-tools");
        assert!(!configured_step_disabled(&config, "npm-tools"));
        assert!(should_run("npm-tools", &[], &[], false));
        assert!(!should_run(
            "npm-tools",
            &args(&["npm-tools"]),
            &args(&["npm-tools"]),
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
            false
        ));
    }
    #[test]
    fn parses_uv_tool_list() {
        let text = "black v24.8.0\n- black\n- blackd\n\
                    Pre_Commit v3.8.0 [required: >=3]\n- pre-commit\n\
                    mkdocs v1.6.1 (/Users/demo/.local/share/uv/tools/mkdocs)\n- mkdocs\n\
                    \n\
                    No tools installed\n\
                    warning: something odd\n\
                    notversion x\n";
        let installed = parse_uv_tool_list(text);
        let mut names: Vec<_> = installed.iter().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["black", "mkdocs", "pre-commit"]);
        assert!(parse_uv_tool_list("").is_empty());
    }
    #[cfg(unix)]
    #[test]
    fn pipx_owned_detects_pipx_venvs() {
        let dir = tempfile::tempdir().unwrap();
        let venv = dir.path().join("pipx/venvs/ruff/bin");
        let bin = dir.path().join("bin");
        fs::create_dir_all(&venv).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::write(venv.join("ruff"), "").unwrap();
        fs::write(bin.join("other"), "").unwrap();
        std::os::unix::fs::symlink(venv.join("ruff"), bin.join("ruff")).unwrap();
        assert!(pipx_owned(&bin.join("ruff")));
        assert!(!pipx_owned(&bin.join("other")));
    }
    #[test]
    fn npm_executables_prefer_manifest_bins() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("@playwright/cli");
        fs::create_dir_all(&pkg).unwrap();
        assert_eq!(
            npm_executables("@playwright/cli", &pkg),
            ["playwright-cli", "cli"]
        );
        fs::write(
            pkg.join("package.json"),
            r#"{"bin":{"playwright-cli":"x.js","../evil":"y.js"}}"#,
        )
        .unwrap();
        assert_eq!(npm_executables("@playwright/cli", &pkg), ["playwright-cli"]);
        let plain = dir.path().join("ctx7");
        fs::create_dir_all(&plain).unwrap();
        fs::write(plain.join("package.json"), r#"{"bin":"dist/index.js"}"#).unwrap();
        assert_eq!(npm_executables("ctx7", &plain), ["ctx7"]);
    }
    #[cfg(unix)]
    #[test]
    fn npm_foreign_owner_detects_non_npm_executables() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("lib/node_modules");
        let cellar = dir.path().join("Cellar/ctx7/1.0/bin");
        let bin = dir.path().join("bin");
        fs::create_dir_all(root.join("ctx7")).unwrap();
        fs::create_dir_all(&cellar).unwrap();
        fs::create_dir_all(&bin).unwrap();
        fs::write(root.join("ctx7/cli.js"), "").unwrap();
        fs::write(cellar.join("ctx7"), "").unwrap();
        fs::write(bin.join("other"), "").unwrap();
        std::os::unix::fs::symlink(root.join("ctx7/cli.js"), bin.join("ctx7")).unwrap();
        std::os::unix::fs::symlink(cellar.join("ctx7"), bin.join("brewed")).unwrap();
        let root = fs::canonicalize(&root).unwrap();
        assert_eq!(npm_foreign_owner(&bin.join("ctx7"), &root), None);
        assert_eq!(
            npm_foreign_owner(&bin.join("brewed"), &root).as_deref(),
            Some("Homebrew")
        );
        assert!(npm_foreign_owner(&bin.join("other"), &root).is_some());
    }
    #[test]
    fn parses_xcodes_installed_stable_versions_only() {
        let text = "15.4 (15F31d) /Applications/Xcode-15.4.0.app\n\
                    16.4 (16F6) (Selected) /Applications/Xcode-16.4.0.app\n\
                    26.0 Beta 3 (17A5276g) /Applications/Xcode-26.0.0-Beta.3.app\n\
                    garbage line\n";
        assert_eq!(
            parse_xcodes_installed(text),
            vec![
                InstalledXcode {
                    key: [15, 4, 0],
                    selected: false,
                },
                InstalledXcode {
                    key: [16, 4, 0],
                    selected: true,
                },
            ]
        );
    }
    #[test]
    fn parses_xcodes_runtimes_installed_markers() {
        let text = "-- iOS --\niOS 17.0\niOS 18.0 (Bundled with selected Xcode)\niOS 26.0 (Installed)\n-- watchOS --\nwatchOS 11.0\n";
        let installed = parse_xcodes_runtimes(text);
        assert!(installed.contains("iOS 18.0"));
        assert!(installed.contains("iOS 26.0"));
        assert!(!installed.contains("iOS 17.0"));
        assert!(!installed.contains("watchOS 11.0"));
    }
    #[test]
    fn reads_xcode_version_file_strictly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".xcode-version");
        assert_eq!(read_xcode_version_file(&path).unwrap(), None);
        fs::write(&path, "16.4\n").unwrap();
        assert_eq!(
            read_xcode_version_file(&path).unwrap(),
            Some("16.4".to_string())
        );
        fs::write(&path, "16.0 Beta 3\n").unwrap();
        assert!(read_xcode_version_file(&path).is_err());
        fs::write(&path, "1".repeat(65)).unwrap();
        assert!(read_xcode_version_file(&path).is_err());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(read_xcode_version_file(&path).is_err());
    }
    #[test]
    fn selection_rules() {
        assert!(should_run("rust", &[], &[], false));
        assert!(!should_run("rust", &[], &[], true));
        assert!(should_run("rust", &["rust".into()], &[], true));
        assert!(!should_run(
            "rust",
            &["rust".into()],
            &["rust".into()],
            false
        ));
    }
    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn explicit_empty_only_equals_form_is_rejected() {
        let config = Config::default();
        let err = parse_options(&args(&["--only="]), &config).unwrap_err();
        assert!(err.contains("--only"), "unexpected error: {err}");
    }
    #[test]
    fn explicit_empty_only_via_variable_is_rejected() {
        let empty = String::new();
        let config = Config::default();
        let err = parse_options(&args(&["--only", &empty]), &config).unwrap_err();
        assert!(err.contains("--only"), "unexpected error: {err}");
    }
    #[test]
    fn explicit_empty_skip_is_rejected() {
        let config = Config::default();
        let err = parse_options(&args(&["--skip="]), &config).unwrap_err();
        assert!(err.contains("--skip"), "unexpected error: {err}");

        let err = parse_options(&args(&["-s", ""]), &config).unwrap_err();
        assert!(err.contains("-s"), "unexpected error: {err}");
    }
    #[test]
    fn leading_and_trailing_commas_are_rejected() {
        let config = Config::default();
        assert!(parse_options(&args(&["--only=,rust"]), &config).is_err());
        assert!(parse_options(&args(&["--only=rust,"]), &config).is_err());
        assert!(parse_options(&args(&["--only=rust,,sdk"]), &config).is_err());
    }
    #[test]
    fn non_empty_only_and_skip_still_parse() {
        let config = Config::default();
        let options = parse_options(&args(&["--only=rust,sdk", "--skip=sdk"]), &config).unwrap();
        assert_eq!(options.only, vec!["rust".to_string(), "sdk".to_string()]);
        assert_eq!(options.skip, vec!["sdk".to_string()]);
        // --skip still wins over --only for a step present in both.
        assert!(!should_run("sdk", &options.only, &options.skip, false));
        assert!(should_run("rust", &options.only, &options.skip, false));
    }
    #[test]
    fn editor_argv_splits_command_with_args() {
        let path = Path::new("/home/user/.config/manul/config.toml");
        let argv = editor_argv("code --wait", path);
        assert_eq!(
            argv,
            vec![
                "code".to_string(),
                "--wait".to_string(),
                path.display().to_string(),
            ]
        );
    }
    #[test]
    fn editor_argv_handles_single_token_editor() {
        let path = Path::new("/tmp/config.toml");
        let argv = editor_argv("vim", path);
        assert_eq!(argv, vec!["vim".to_string(), path.display().to_string()]);
    }
    #[test]
    fn editor_argv_falls_back_to_vi_for_blank_editor() {
        let path = Path::new("/tmp/config.toml");
        let argv = editor_argv("   ", path);
        assert_eq!(argv, vec!["vi".to_string(), path.display().to_string()]);
    }
    #[test]
    fn resolve_editor_prefers_visual_over_editor() {
        let editor = resolve_editor(Some("code --wait".to_string()), Some("vim".to_string()));
        assert_eq!(editor, "code --wait");
    }
    #[test]
    fn resolve_editor_falls_back_to_editor_when_visual_unset() {
        let editor = resolve_editor(None, Some("code --wait".to_string()));
        assert_eq!(editor, "code --wait");
    }
    #[test]
    fn resolve_editor_falls_back_to_vi_when_neither_set() {
        let editor = resolve_editor(None, None);
        assert_eq!(editor, "vi");
    }
    #[test]
    fn sha_pins() {
        let hash = format!("{:x}", Sha256::digest(b"x"));
        assert!(verify_sha("x", b"x", &[format!("x|{hash}")]).is_ok());
        assert!(verify_sha("x", b"y", &[format!("x|{hash}")]).is_err());
    }
    // GitHub issue #117: an absent cask must never be classified as a
    // formula. `brew_info_kind` parses `brew info --json=v2`-shaped JSON
    // directly, so these cases run without invoking the real `brew` binary.
    #[test]
    fn brew_info_kind_recognizes_a_cask_only_package() {
        let json = r#"{
            "formulae": [],
            "casks": [{"token": "visual-studio-code", "name": ["Visual Studio Code"]}]
        }"#;
        assert_eq!(brew_info_kind(json), BrewKind::Cask);
    }
    #[test]
    fn brew_info_kind_recognizes_a_formula_only_package() {
        let json = r#"{
            "formulae": [{"name": "jq", "full_name": "jq"}],
            "casks": []
        }"#;
        assert_eq!(brew_info_kind(json), BrewKind::Formula);
    }
    #[test]
    fn brew_info_kind_is_unresolved_for_an_unknown_package() {
        let json = r#"{"formulae": [], "casks": []}"#;
        assert_eq!(brew_info_kind(json), BrewKind::Unresolved);
    }
    #[test]
    fn brew_info_kind_is_unresolved_when_formula_and_cask_both_match() {
        // A same-named formula+cask pair (e.g. some `brew tap` collisions):
        // ambiguous, so the caller must not guess.
        let json = r#"{
            "formulae": [{"name": "ambiguous"}],
            "casks": [{"token": "ambiguous"}]
        }"#;
        assert_eq!(brew_info_kind(json), BrewKind::Unresolved);
    }
    #[test]
    fn brew_info_kind_is_unresolved_for_malformed_or_unexpected_json() {
        assert_eq!(brew_info_kind("not json"), BrewKind::Unresolved);
        assert_eq!(brew_info_kind(""), BrewKind::Unresolved);
        assert_eq!(brew_info_kind("[]"), BrewKind::Unresolved);
        assert_eq!(
            brew_info_kind(r#"{"unrelated": true}"#),
            BrewKind::Unresolved
        );
    }
    #[test]
    fn migrate_legacy_brew_packages_sorts_by_classification() {
        // Reproduces GitHub issue #117 at the migration-logic level, with a
        // fake classifier standing in for a real `brew info` query so this
        // test is hermetic and needs no `brew` binary.
        let mut config = Config {
            brew_brews: Vec::new(),
            legacy_brew_packages: vec![
                "docker".to_string(),
                "jq".to_string(),
                "totally-unknown-package-xyz".to_string(),
            ],
            ..Config::default()
        };
        migrate_legacy_brew_packages(&mut config, |p| match p {
            "docker" => BrewKind::Cask,
            "jq" => BrewKind::Formula,
            _ => BrewKind::Unresolved,
        });
        assert_eq!(config.brew_casks, vec!["docker".to_string()]);
        assert_eq!(config.brew_brews, vec!["jq".to_string()]);
        // An absent cask must never end up in `brews` (the bug in #117), nor
        // must an unresolved entry be silently dropped.
        assert_eq!(
            config.legacy_brew_packages,
            vec!["totally-unknown-package-xyz".to_string()]
        );
    }
    #[test]
    fn migrate_legacy_brew_packages_does_not_duplicate_existing_entries() {
        let mut config = Config {
            brew_casks: vec!["docker".to_string()],
            legacy_brew_packages: vec!["docker".to_string()],
            ..Config::default()
        };
        migrate_legacy_brew_packages(&mut config, |_| BrewKind::Cask);
        assert_eq!(config.brew_casks, vec!["docker".to_string()]);
    }
    #[test]
    fn write_brew_config_retains_unresolved_packages_alongside_typed_entries() {
        // The rewritten file must round-trip an unresolved legacy entry
        // together with already-typed brews/casks — and, critically, a
        // reload must not let `unresolved_packages` clobber them (unlike
        // the legacy full-override `packages` key; see config.rs
        // apply_brew).
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            brew_brews: vec!["jq".to_string()],
            brew_casks: vec!["docker".to_string()],
            legacy_brew_packages: vec!["totally-unknown-package-xyz".to_string()],
            ..Config::default()
        };
        write_brew_config(&mut config).unwrap();

        let mut reloaded = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        reloaded.apply_file(&reloaded.user_config()).unwrap();
        assert_eq!(reloaded.brew_brews, vec!["jq".to_string()]);
        assert_eq!(reloaded.brew_casks, vec!["docker".to_string()]);
        assert_eq!(
            reloaded.legacy_brew_packages,
            vec!["totally-unknown-package-xyz".to_string()]
        );
    }
    #[test]
    fn flutter_platform_selects_macos_manifest_and_zip() {
        let platform = flutter_platform("macos").unwrap();
        assert_eq!(platform.manifest_os, "macos");
        assert_eq!(platform.archive_ext, "zip");
        assert_eq!(platform.archive_name(), "flutter.zip");
        assert_eq!(
            platform.extract_command("$tmp/flutter.zip", "$MANUL_PARENT"),
            "unzip -q \"$tmp/flutter.zip\" -d \"$MANUL_PARENT\""
        );
    }
    #[test]
    fn flutter_platform_selects_linux_manifest_and_tar_xz() {
        let platform = flutter_platform("linux").unwrap();
        assert_eq!(platform.manifest_os, "linux");
        assert_eq!(platform.archive_ext, "tar.xz");
        assert_eq!(platform.archive_name(), "flutter.tar.xz");
        assert_eq!(
            platform.extract_command("$tmp/flutter.tar.xz", "$MANUL_PARENT"),
            "tar -xJf \"$tmp/flutter.tar.xz\" -C \"$MANUL_PARENT\""
        );
    }
    const FLUTTER_MANIFEST: &str = r#"{
        "base_url": "https://storage.googleapis.com/flutter_infra_release/releases/",
        "current_release": {"beta": "b1", "stable": "s2"},
        "releases": [
            {"hash": "b1", "channel": "beta", "version": "3.27.0-0.1.pre", "dart_sdk_arch": "arm64",
             "archive": "beta/macos/flutter_macos_arm64_3.27.0-0.1.pre-beta.zip",
             "sha256": "1111111111111111111111111111111111111111111111111111111111111111"},
            {"hash": "s2", "channel": "stable", "version": "3.24.3", "dart_sdk_arch": "x64",
             "archive": "stable/macos/flutter_macos_3.24.3-stable.zip",
             "sha256": "2222222222222222222222222222222222222222222222222222222222222222"},
            {"hash": "s2", "channel": "stable", "version": "3.24.3", "dart_sdk_arch": "arm64",
             "archive": "stable/macos/flutter_macos_arm64_3.24.3-stable.zip",
             "sha256": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"},
            {"hash": "s1", "channel": "stable", "version": "3.22.0", "dart_sdk_arch": "arm64",
             "archive": "stable/macos/flutter_macos_arm64_3.22.0-stable.zip",
             "sha256": "3333333333333333333333333333333333333333333333333333333333333333"},
            {"hash": "s1", "channel": "stable", "version": "3.22.0", "dart_sdk_arch": "x64",
             "archive": "stable/macos/flutter_macos_3.22.0-stable.zip",
             "sha256": "not-a-checksum"},
            {"hash": "s0", "channel": "stable", "version": "v1.12.13+hotfix.9",
             "archive": "stable/macos/flutter_macos_v1.12.13+hotfix.9-stable.zip",
             "sha256": "4444444444444444444444444444444444444444444444444444444444444444"}
        ]
    }"#;
    const FLUTTER_BASE: &str = "https://storage.googleapis.com/flutter_infra_release/releases";
    #[test]
    fn flutter_release_empty_version_selects_latest_stable_for_arch() {
        let r = select_flutter_release(FLUTTER_MANIFEST, "", "x64", "zip").unwrap();
        assert_eq!(
            r.url,
            format!("{FLUTTER_BASE}/stable/macos/flutter_macos_3.24.3-stable.zip")
        );
        assert_eq!(r.sha256, "2".repeat(64));
        let r = select_flutter_release(FLUTTER_MANIFEST, "", "arm64", "zip").unwrap();
        assert!(r.url.ends_with("flutter_macos_arm64_3.24.3-stable.zip"));
        // Manifest checksums are normalized to shasum's lowercase output.
        assert_eq!(r.sha256, "a".repeat(64));
    }
    #[test]
    fn flutter_release_exact_version_selects_matching_archive() {
        let r = select_flutter_release(FLUTTER_MANIFEST, "3.22.0", "arm64", "zip").unwrap();
        assert!(r.url.ends_with("flutter_macos_arm64_3.22.0-stable.zip"));
        assert_eq!(r.sha256, "3".repeat(64));
        let r = select_flutter_release(FLUTTER_MANIFEST, "3.27.0-0.1.pre", "arm64", "zip").unwrap();
        assert!(r.url.ends_with("3.27.0-0.1.pre-beta.zip"));
        // Old manifest entries without dart_sdk_arch are x64-only.
        let r =
            select_flutter_release(FLUTTER_MANIFEST, "v1.12.13+hotfix.9", "x64", "zip").unwrap();
        assert_eq!(r.sha256, "4".repeat(64));
        assert!(
            select_flutter_release(FLUTTER_MANIFEST, "v1.12.13+hotfix.9", "arm64", "zip").is_err()
        );
    }
    #[test]
    fn release_tags_accept_only_stable_semver() {
        assert_eq!(parse_release_tag("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_release_tag("v0.10.120"), Some((0, 10, 120)));
        for tag in [
            "1.2.3",
            "V1.2.3",
            "v1.2",
            "v1.2.3.4",
            "v1.2.3-rc.1",
            "v1.2.3+build",
            "v01.2.3",
            "v1..3",
            "v1.2.x",
            "v+1.2.3",
            "v1.2.3 ",
            "",
        ] {
            assert_eq!(parse_release_tag(tag), None, "{tag:?}");
        }
        assert!(parse_stable_version(env!("CARGO_PKG_VERSION")).is_some());
    }
    #[test]
    fn stable_versions_compare_numerically() {
        let v = |s| parse_stable_version(s).unwrap();
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("0.3.10") > v("0.3.9"));
        assert!(v("10.0.0") > v("9.99.99"));
        assert!(v("1.0.0") == v("1.0.0"));
    }
    fn manul_release(tag: &str) -> ManulRelease {
        ManulRelease {
            tag: tag.into(),
            version: parse_release_tag(tag).unwrap(),
        }
    }
    #[test]
    fn newer_release_is_selected_only_when_strictly_newer() {
        let newer = |installed, tag| newer_manul_release(installed, manul_release(tag)).unwrap();
        assert_eq!(newer("0.3.9", "v0.3.10"), Some(manul_release("v0.3.10")));
        assert_eq!(newer("0.3.9", "v0.3.9"), None);
        assert_eq!(newer("0.10.0", "v0.9.0"), None);
        assert!(newer_manul_release("0.3.9-dev", manul_release("v1.0.0")).is_err());
    }
    #[test]
    fn manul_release_metadata_is_validated() {
        let meta = |tag: &str, draft: bool, pre: bool| {
            format!(r#"{{"tag_name":"{tag}","draft":{draft},"prerelease":{pre},"assets":[]}}"#)
        };
        assert_eq!(
            select_manul_release(&meta("v1.20.3", false, false)).unwrap(),
            manul_release("v1.20.3")
        );
        assert!(select_manul_release(&meta("v1.2.3", true, false)).is_err());
        assert!(select_manul_release(&meta("v1.2.3", false, true)).is_err());
        assert!(select_manul_release(&meta("v1.2.3-rc.1", false, false)).is_err());
        assert!(select_manul_release(&meta("latest", false, false)).is_err());
        for bad in [
            "",
            "not json",
            "[]",
            r#"{"message":"Not Found"}"#,
            r#"{"tag_name":"v1.2.3"}"#,
            r#"{"tag_name":1,"draft":false,"prerelease":false}"#,
        ] {
            assert!(select_manul_release(bad).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn flutter_release_unknown_version_is_rejected() {
        for version in ["9.9.9", "3.24", "3.24.3.1"] {
            assert_eq!(
                select_flutter_release(FLUTTER_MANIFEST, version, "x64", "zip").unwrap_err(),
                format!("Flutter version {version} not found in the release manifest")
            );
        }
    }
    #[test]
    fn flutter_release_platform_or_arch_mismatch_is_rejected() {
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "3.24.3", "x64", "tar.xz").unwrap_err(),
            "Flutter version 3.24.3 has no x64 tar.xz archive"
        );
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "3.27.0-0.1.pre", "x64", "zip").unwrap_err(),
            "Flutter version 3.27.0-0.1.pre has no x64 zip archive"
        );
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "", "riscv64", "zip").unwrap_err(),
            "latest stable Flutter release has no riscv64 zip archive"
        );
    }
    #[test]
    fn flutter_release_requires_valid_manifest_checksum() {
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "3.22.0", "x64", "zip").unwrap_err(),
            "Flutter version 3.22.0 has no valid SHA-256 in the manifest"
        );
        let missing = r#"{"base_url":"https://x","current_release":{"stable":"h"},
            "releases":[{"hash":"h","version":"1.0.0","archive":"a.zip"}]}"#;
        assert!(select_flutter_release(missing, "", "x64", "zip").is_err());
    }
    #[test]
    fn flutter_release_rejects_malformed_manifests() {
        for manifest in [
            "",
            "{}",
            r#"{"base_url":"http://insecure","current_release":{"stable":"h"},"releases":[]}"#,
            r#"{"base_url":"https://x","releases":[]}"#,
            r#"{"base_url":"https://x","current_release":{"stable":"h"},"releases":[
                {"hash":"h","version":"1","archive":"../evil.zip","sha256":"1111111111111111111111111111111111111111111111111111111111111111"}]}"#,
        ] {
            assert!(
                select_flutter_release(manifest, "", "x64", "zip").is_err(),
                "{manifest}"
            );
        }
    }
    #[test]
    fn flutter_platform_manifest_url() {
        assert_eq!(
            flutter_platform("linux").unwrap().manifest_url(),
            "https://storage.googleapis.com/flutter_infra_release/releases/releases_linux.json"
        );
    }
    #[test]
    fn flutter_platform_rejects_unsupported_os() {
        assert!(flutter_platform("windows").is_err());
        assert!(flutter_platform("freebsd").is_err());
        assert!(flutter_platform("").is_err());
    }
    #[cfg(unix)]
    fn write_script(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn dir_entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
    #[cfg(unix)]
    #[test]
    fn executable_replacement_uses_a_new_inode_and_preserves_permissions() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let source = src.path().join("manul");
        let destination = dir.path().join("manul");
        write_script(&source, "echo 'manul 9.9.9'");
        write_script(&destination, "echo 'manul 1.0.0'");
        let old = fs::read(&destination).unwrap();
        let old_inode = fs::metadata(&destination).unwrap().ino();

        install_executable(&source, &destination, |p| verify_manul_binary(p, "9.9.9")).unwrap();

        let metadata = fs::metadata(&destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), fs::read(&source).unwrap());
        assert_eq!(metadata.permissions().mode() & 0o777, 0o755);
        assert_ne!(metadata.ino(), old_inode);
        assert_eq!(fs::read(backup_path(&destination)).unwrap(), old);
        assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"]);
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
    #[test]
    fn handoff_rolls_back_only_without_the_startup_marker() {
        assert_eq!(handoff_outcome(false, Some(0)), HandoffOutcome::Rollback);
        assert_eq!(handoff_outcome(false, Some(2)), HandoffOutcome::Rollback);
        assert_eq!(handoff_outcome(false, None), HandoffOutcome::Rollback);
        assert_eq!(handoff_outcome(true, Some(0)), HandoffOutcome::Propagate(0));
        assert_eq!(handoff_outcome(true, Some(7)), HandoffOutcome::Propagate(7));
        assert_eq!(handoff_outcome(true, None), HandoffOutcome::Propagate(1));
        assert_eq!(combine_exit_code(false, 0), 0);
        assert_eq!(combine_exit_code(true, 0), 1);
        assert_eq!(combine_exit_code(true, 7), 7);
        assert_eq!(combine_exit_code(false, 7), 7);
    }
    #[test]
    fn restoring_the_backup_replaces_the_install_and_keeps_the_backup() {
        let dir = tempfile::tempdir().unwrap();
        let install = dir.path().join("manul");
        fs::write(&install, "new").unwrap();
        assert!(restore_backup(&install).is_err());
        assert_eq!(fs::read_to_string(&install).unwrap(), "new");
        fs::write(backup_path(&install), "old").unwrap();
        restore_backup(&install).unwrap();
        assert_eq!(fs::read_to_string(&install).unwrap(), "old");
        assert_eq!(fs::read_to_string(backup_path(&install)).unwrap(), "old");
        assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"]);
    }
    #[cfg(unix)]
    #[test]
    fn executable_replacement_keeps_exactly_one_backup_of_the_previous_version() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("manul");
        write_script(&destination, "echo 'manul 1.0.0'");
        for version in ["1.0.1", "1.0.2"] {
            let source = src.path().join(version);
            write_script(&source, &format!("echo 'manul {version}'"));
            install_executable(&source, &destination, |p| verify_manul_binary(p, version)).unwrap();
        }
        assert!(
            String::from_utf8(fs::read(&destination).unwrap())
                .unwrap()
                .contains("manul 1.0.2")
        );
        assert!(
            String::from_utf8(fs::read(backup_path(&destination)).unwrap())
                .unwrap()
                .contains("manul 1.0.1")
        );
        assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"]);
    }
    #[cfg(unix)]
    #[test]
    fn failed_verification_leaves_the_installed_executable_and_backup_untouched() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("manul");
        write_script(&destination, "echo 'manul 1.0.0'");
        fs::write(backup_path(&destination), b"previous backup").unwrap();
        let old = fs::read(&destination).unwrap();
        let old_inode = fs::metadata(&destination).unwrap().ino();
        let cases: [(&str, &[u8], u32); 5] = [
            ("empty", b"", 0o755),
            ("not-executable", b"#!/bin/sh\necho 'manul 2.0.0'\n", 0o644),
            ("failing", b"#!/bin/sh\nexit 1\n", 0o755),
            ("wrong-version", b"#!/bin/sh\necho 'manul 1.9.9'\n", 0o755),
            ("not-manul", b"#!/bin/sh\necho 'other 2.0.0'\n", 0o755),
        ];
        for (name, body, mode) in cases {
            let source = src.path().join(name);
            fs::write(&source, body).unwrap();
            fs::set_permissions(&source, fs::Permissions::from_mode(mode)).unwrap();
            let result =
                install_executable(&source, &destination, |p| verify_manul_binary(p, "2.0.0"));
            assert!(result.is_err(), "{name} was installed");
            assert_eq!(fs::read(&destination).unwrap(), old, "{name}");
            assert_eq!(fs::metadata(&destination).unwrap().ino(), old_inode);
            assert_eq!(
                fs::read(backup_path(&destination)).unwrap(),
                b"previous backup"
            );
            assert_eq!(dir_entries(dir.path()), ["manul", "manul.bak"], "{name}");
        }
    }
    #[cfg(unix)]
    #[test]
    fn failed_staging_leaves_the_installed_executable_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().join("manul");
        write_script(&destination, "echo 'manul 1.0.0'");
        let old = fs::read(&destination).unwrap();
        let missing = dir.path().join("missing");
        assert!(install_executable(&missing, &destination, |_| Ok(())).is_err());
        assert_eq!(fs::read(&destination).unwrap(), old);
        assert_eq!(dir_entries(dir.path()), ["manul"]);
    }
    #[cfg(unix)]
    #[test]
    fn failed_backup_or_activation_cleans_temporary_files_and_keeps_the_install() {
        let src = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        // A directory at the install path cannot be replaced by a rename.
        let destination = dir.path().join("manul");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("keep"), b"x").unwrap();
        let source = src.path().join("manul");
        write_script(&source, "echo 'manul 2.0.0'");
        assert!(install_executable(&source, &destination, |_| Ok(())).is_err());
        assert!(destination.join("keep").exists());
        assert!(
            dir_entries(dir.path())
                .iter()
                .all(|n| !n.starts_with(".manul-"))
        );
    }
    #[test]
    fn save_brew_preserves_root_settings_misplaced_after_brew_table() {
        // Reproduces GitHub issue #113: an older manul version wrote a root
        // key after [brew]; apply_file recovers it into memory, but save_brew
        // must not drop it from disk when it rewrites [brew].
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        let path = config.user_config();
        fs::write(
            &path,
            "[brew]\nbrews = [\"jq\"]\nsource_repo = \"other/repo\"\n",
        )
        .unwrap();
        config.apply_file(&path).unwrap();
        assert_eq!(config.source_repo, "other/repo");
        assert_eq!(config.brew_brews, vec!["jq".to_string()]);

        save_brew(&mut config).unwrap();

        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            !saved
                .lines()
                .skip_while(|l| l.trim() != "[brew]")
                .skip(1)
                .any(|l| l.trim_start().starts_with("source_repo")),
            "source_repo must not remain inside [brew]:\n{saved}"
        );
        assert!(
            saved.contains("source_repo"),
            "source_repo must be preserved at the root:\n{saved}"
        );

        // The rewritten file must itself load cleanly and keep both settings,
        // proving they round-trip through a second save without loss.
        let mut reloaded = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        reloaded.apply_file(&path).unwrap();
        assert_eq!(reloaded.source_repo, "other/repo");
        assert_eq!(reloaded.brew_brews, vec!["jq".to_string()]);

        save_brew(&mut reloaded).unwrap();
        let resaved = fs::read_to_string(&path).unwrap();
        assert!(resaved.contains("source_repo"));
    }

    // `PATH` (and any test-control env var read by a fake executable placed
    // on it) is process-global, so every test in this file that mutates it —
    // these brew-inventory tests (#123) and `installer_trust_boundary`'s
    // tests (#121) alike — must serialize against every other one through
    // this single shared lock, not a private per-module lock, or they can
    // clobber each other's PATH while running concurrently on other threads.
    #[cfg(unix)]
    static PATH_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
      if [ -z "$3" ]; then
        if [ "$FAKE_BREW_FAIL_FORMULA" = "1" ]; then exit 1; fi
        printf '%s\n' $FAKE_BREW_FORMULAE
        exit 0
      fi
      case " $FAKE_BREW_FORMULAE " in
        *" $3 "*) exit 0 ;;
        *) exit 1 ;;
      esac
    elif [ "$2" = "--cask" ]; then
      if [ -z "$3" ]; then
        if [ "$FAKE_BREW_FAIL_CASK" = "1" ]; then exit 1; fi
        printf '%s\n' $FAKE_BREW_CASKS
        exit 0
      fi
      case " $FAKE_BREW_CASKS " in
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

    /// Restores a process environment variable to its prior value (or
    /// removes it) when dropped, even if the test panics on an assertion.
    #[cfg(unix)]
    struct EnvVarGuard {
        key: &'static str,
        original: Option<OsString>,
    }
    #[cfg(unix)]
    impl EnvVarGuard {
        fn set(key: &'static str, value: OsString) -> Self {
            let original = env::var_os(key);
            unsafe { env::set_var(key, value) };
            Self { key, original }
        }
    }
    #[cfg(unix)]
    impl Drop for EnvVarGuard {
        fn drop(&mut self) {
            match self.original.take() {
                Some(v) => unsafe { env::set_var(self.key, v) },
                None => unsafe { env::remove_var(self.key) },
            }
        }
    }

    #[cfg(unix)]
    fn write_fake_brew(bin_dir: &Path) -> PathBuf {
        fs::create_dir_all(bin_dir).unwrap();
        let brew_path = bin_dir.join("brew");
        fs::write(&brew_path, FAKE_BREW_SCRIPT).unwrap();
        fs::set_permissions(&brew_path, fs::Permissions::from_mode(0o755)).unwrap();
        brew_path
    }

    #[cfg(unix)]
    fn prepend_to_path(bin_dir: &Path) -> OsString {
        let mut paths = vec![bin_dir.to_path_buf()];
        if let Some(current) = env::var_os("PATH") {
            paths.extend(env::split_paths(&current));
        }
        env::join_paths(paths).unwrap()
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

        let log = fs::read_to_string(&log_path).unwrap();
        let invocations = log.lines().count();
        assert_eq!(
            invocations, 3,
            "expected exactly 3 brew invocations (tap, list --formula, list --cask) \
             for the inventory load regardless of package count, got:\n{log}"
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

    // GitHub issue #121: end-to-end coverage for every gate in the remote
    // installer trust boundary (`install_script_args` / `install_flutter_for`
    // in this file), so a download or verification failure can never fall
    // through to script execution. Each test drives the real `App` methods
    // with fake `curl`/`shasum`/`unzip` executables shadowing `$PATH` — no real
    // network access, no dependency on any tool actually being installed.
    #[cfg(unix)]
    mod installer_trust_boundary {
        use super::*;
        // $PATH and the MANUL_TEST_* control variables the fakes below read
        // are process-wide, so tests here share `super::PATH_ENV_LOCK` with
        // every other PATH-mutating test in this file (not a private lock of
        // their own), or they could clobber each other's environment while
        // running concurrently on different threads.

        fn make_fake_executable(path: &Path, contents: &str) {
            fs::write(path, contents).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// Fake `curl`. Recognizes the two Flutter-manifest URL shapes used
        /// by [`super::super::install_flutter_for`]'s generated script (the
        /// release manifest, answered with a fixture listing 3.2.0 (current
        /// stable) and 3.1.0 for both arches with `MANUL_TEST_EXPECTED_SHA`
        /// as checksum, and archive downloads naming `fake-flutter-archive`) and answers those deterministically;
        /// every other invocation is a generic `install_script_args` download,
        /// controlled by `MANUL_TEST_CURL_MODE`/`MANUL_TEST_CURL_BODY`.
        const FAKE_CURL: &str = r#"#!/bin/sh
[ -n "$MANUL_TEST_CURL_LOG" ] && echo "$*" >> "$MANUL_TEST_CURL_LOG"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
case "$*" in
  *"releases_"*".json"*)
    sha="${MANUL_TEST_EXPECTED_SHA:-}"
    printf '{"base_url":"https://example.invalid","current_release":{"stable":"h2"},"releases":['
    printf '{"hash":"h2","version":"3.2.0","dart_sdk_arch":"x64","archive":"stable/macos/fake-flutter-archive_x64_3.2.0.zip","sha256":"%s"},' "$sha"
    printf '{"hash":"h2","version":"3.2.0","dart_sdk_arch":"arm64","archive":"stable/macos/fake-flutter-archive_arm64_3.2.0.zip","sha256":"%s"},' "$sha"
    printf '{"hash":"h1","version":"3.1.0","dart_sdk_arch":"x64","archive":"stable/macos/fake-flutter-archive_x64_3.1.0.zip","sha256":"%s"},' "$sha"
    printf '{"hash":"h1","version":"3.1.0","dart_sdk_arch":"arm64","archive":"stable/macos/fake-flutter-archive_arm64_3.1.0.zip","sha256":"%s"}' "$sha"
    printf ']}'
    exit 0
    ;;
  *"fake-flutter-archive"*)
    if [ -n "$out" ]; then
      printf 'archive-bytes' > "$out"
    fi
    exit 0
    ;;
  *)
    mode="${MANUL_TEST_CURL_MODE:-ok}"
    case "$mode" in
      fail)
        exit 7
        ;;
      delete-output)
        [ -n "$out" ] && rm -f "$out"
        exit 0
        ;;
      *)
        if [ -n "$out" ]; then
          printf '%s' "$MANUL_TEST_CURL_BODY" > "$out"
        else
          printf '%s' "$MANUL_TEST_CURL_BODY"
        fi
        exit 0
        ;;
    esac
    ;;
esac
"#;

        /// Fake `unzip`. Invoked as `unzip -q <archive> -d <dest>`; creates
        /// `<dest>/flutter/bin/flutter` so a successful install is observable.
        const FAKE_UNZIP: &str = r#"#!/bin/sh
mkdir -p "$4/flutter/bin" && touch "$4/flutter/bin/flutter"
"#;

        /// Fake `shasum`. Ignores the file it's pointed at and reports
        /// `MANUL_TEST_ACTUAL_SHA` in the same `<hash>  <file>` shape real
        /// `shasum`/`sha256sum` use, so the checksum-mismatch and pin-mismatch
        /// tests don't need a real archive whose digest is precomputed.
        const FAKE_SHASUM: &str = r#"#!/bin/sh
echo "${MANUL_TEST_ACTUAL_SHA:-0000000000000000000000000000000000000000000000000000000000000000}  fakefile"
"#;

        /// Prepends `bin` to `$PATH` and sets `envs`, runs `f`, then restores
        /// every touched variable to its exact previous value — all under
        /// [`super::PATH_ENV_LOCK`] so concurrent PATH-mutating tests
        /// anywhere in this file never observe each other's environment.
        fn with_installer_env<R>(bin: &Path, envs: &[(&str, &str)], f: impl FnOnce() -> R) -> R {
            let _guard = super::PATH_ENV_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let original_path = env::var_os("PATH");
            let mut paths = vec![bin.to_path_buf()];
            if let Some(p) = &original_path {
                paths.extend(env::split_paths(p));
            }
            let new_path = env::join_paths(paths).unwrap();
            let original_envs: Vec<(String, Option<OsString>)> = envs
                .iter()
                .map(|(k, _)| ((*k).to_owned(), env::var_os(k)))
                .collect();
            unsafe {
                env::set_var("PATH", &new_path);
                for (k, v) in envs {
                    env::set_var(k, v);
                }
            }
            let result = f();
            unsafe {
                match original_path {
                    Some(p) => env::set_var("PATH", p),
                    None => env::remove_var("PATH"),
                }
                for (k, v) in original_envs {
                    match v {
                        Some(v) => env::set_var(&k, v),
                        None => env::remove_var(&k),
                    }
                }
            }
            result
        }

        fn new_app(config: Config) -> App {
            App {
                config,
                runner: Runner::new(false),
                brew_checked: false,
                self_updated: false,
                xcode_done: false,
                chezmoi_done: false,
            }
        }

        #[test]
        fn download_failure_prevents_verification_and_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut app = new_app(Config::default());

            with_installer_env(&bin, &[("MANUL_TEST_CURL_MODE", "fail")], || {
                app.install_script_args(
                    "testpin",
                    "Test Tool",
                    "https://example.invalid/install.sh",
                    &[],
                );
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
        }

        #[test]
        fn file_read_failure_prevents_verification_and_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut app = new_app(Config::default());

            with_installer_env(&bin, &[("MANUL_TEST_CURL_MODE", "delete-output")], || {
                app.install_script_args(
                    "testpin",
                    "Test Tool",
                    "https://example.invalid/install.sh",
                    &[],
                );
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 2);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
            assert_eq!(app.runner.results[1].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[1].label, "install Test Tool");
            assert!(
                app.runner.results[1]
                    .detail
                    .to_lowercase()
                    .contains("no such file"),
                "expected an io read error, got: {}",
                app.runner.results[1].detail
            );
        }

        #[test]
        fn checksum_mismatch_prevents_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut config = Config::default();
            let wrong_hash = "0".repeat(64);
            config.pin_sha256 = vec![format!("testpin|{wrong_hash}")];
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", "#!/bin/sh\necho ran\n"),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 2);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[1].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[1].label, "install Test Tool");
            assert!(
                app.runner.results[1].detail.contains("checksum mismatch"),
                "expected a checksum mismatch error, got: {}",
                app.runner.results[1].detail
            );
        }

        #[test]
        fn syntax_check_failure_prevents_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut app = new_app(Config::default());

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    // Deliberately invalid syntax: an unterminated `if`.
                    ("MANUL_TEST_CURL_BODY", "#!/bin/sh\nif true\n"),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 2);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
            assert_eq!(app.runner.results[1].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[1].label, "validate Test Tool installer");
        }

        #[test]
        fn successful_validated_execution_runs_the_installer() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let sentinel = dir.path().join("ran.marker");
            let body = format!("#!/bin/sh\ntouch '{}'\n", sentinel.display());
            let hash = format!("{:x}", Sha256::digest(body.as_bytes()));
            let config = Config {
                pin_sha256: vec![format!("testpin|{hash}")],
                ..Config::default()
            };
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", &body),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(!app.runner.failed);
            assert_eq!(app.runner.results.len(), 3);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
            assert_eq!(app.runner.results[1].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[1].label, "validate Test Tool installer");
            assert_eq!(app.runner.results[2].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[2].label, "install Test Tool");
            assert!(
                sentinel.is_file(),
                "the validated installer must actually have run"
            );
        }

        fn flutter_config(dir: &Path) -> (Config, PathBuf) {
            let mut config = Config::default();
            let flutter_root = dir.join("flutter-root");
            config.flutter_dir = flutter_root.join("flutter");
            config.pin_sha256 = Vec::new();
            (config, flutter_root)
        }

        #[test]
        fn flutter_platform_selection_failure_prevents_any_download() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let (config, flutter_root) = flutter_config(dir.path());
            let mut app = new_app(config);

            with_installer_env(&bin, &[], || {
                app.install_flutter_for("windows");
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert!(
                app.runner.results[0]
                    .detail
                    .contains("unsupported platform"),
                "unexpected detail: {}",
                app.runner.results[0].detail
            );
            assert!(
                !flutter_root.exists(),
                "an unsupported platform must never create the install directory"
            );
        }

        #[test]
        fn flutter_malformed_checksum_pin_prevents_any_download() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.pin_sha256 = vec!["flutter|not-a-valid-pin".to_string()];
            let mut app = new_app(config);

            with_installer_env(&bin, &[], || {
                app.install_flutter_for("macos");
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert_eq!(
                app.runner.results[0].detail,
                "flutter pin must be a 64-character SHA-256"
            );
            assert!(
                !flutter_root.exists(),
                "a malformed pin must never create the install directory"
            );
        }

        #[test]
        fn flutter_manifest_checksum_mismatch_prevents_extraction() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            let (config, flutter_root) = flutter_config(dir.path());
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &"a".repeat(64)),
                    ("MANUL_TEST_ACTUAL_SHA", &"b".repeat(64)),
                ],
                || {
                    app.install_flutter_for("macos");
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert!(
                !flutter_root.exists(),
                "a manifest checksum mismatch must never extract the archive"
            );
        }

        #[test]
        fn flutter_user_pin_mismatch_prevents_extraction() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            let (mut config, flutter_root) = flutter_config(dir.path());
            let matching_sha = "c".repeat(64);
            let mismatched_pin = "d".repeat(64);
            config.pin_sha256 = vec![format!("flutter|{mismatched_pin}")];
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &matching_sha),
                    ("MANUL_TEST_ACTUAL_SHA", &matching_sha),
                ],
                || {
                    app.install_flutter_for("macos");
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert!(
                !flutter_root.exists(),
                "a pin mismatch must never extract the archive, even once the manifest checksum matches"
            );
        }

        fn curl_log(path: &Path) -> String {
            fs::read_to_string(path).unwrap_or_default()
        }

        #[test]
        fn flutter_unknown_version_fails_before_download() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            let log = dir.path().join("curl.log");
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.flutter_version = "9.9.9".into();
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &"a".repeat(64)),
                    ("MANUL_TEST_CURL_LOG", log.to_str().unwrap()),
                ],
                || app.install_flutter_for("macos"),
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert_eq!(
                app.runner.results[0].detail,
                "Flutter version 9.9.9 not found in the release manifest"
            );
            let log = curl_log(&log);
            assert!(log.contains("releases_macos.json"), "{log}");
            assert!(!log.contains("fake-flutter-archive"), "{log}");
            assert!(!flutter_root.exists());
        }

        #[test]
        fn flutter_platform_mismatch_fails_before_download() {
            // The fixture manifest only lists .zip archives, so a Linux
            // install (which needs .tar.xz) has no compatible archive.
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let log = dir.path().join("curl.log");
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.flutter_version = "3.1.0".into();
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &"a".repeat(64)),
                    ("MANUL_TEST_CURL_LOG", log.to_str().unwrap()),
                ],
                || app.install_flutter_for("linux"),
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert!(
                app.runner.results[0].detail.contains("has no"),
                "{}",
                app.runner.results[0].detail
            );
            assert!(!curl_log(&log).contains("fake-flutter-archive"));
            assert!(!flutter_root.exists());
        }

        #[test]
        fn flutter_exact_version_downloads_verifies_and_extracts_that_archive() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            make_fake_executable(&bin.join("unzip"), FAKE_UNZIP);
            let log = dir.path().join("curl.log");
            let sha = "e".repeat(64);
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.flutter_version = "3.1.0".into();
            config.pin_sha256 = vec![format!("flutter|{sha}")];
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &sha),
                    ("MANUL_TEST_ACTUAL_SHA", &sha),
                    ("MANUL_TEST_CURL_LOG", log.to_str().unwrap()),
                ],
                || app.install_flutter_for("macos"),
            );

            assert!(!app.runner.failed, "{:?}", app.runner.results);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK 3.1.0");
            let log = curl_log(&log);
            assert!(log.contains("_3.1.0.zip"), "{log}");
            assert!(!log.contains("_3.2.0.zip"), "{log}");
            assert!(flutter_root.join("flutter/bin/flutter").is_file());
        }
    }

    #[test]
    fn chezmoi_init_args_exclude_scripts_unless_enabled() {
        assert_eq!(
            chezmoi_init_args("user", true, false),
            ["init", "--apply", "--exclude=scripts", "--", "user"]
        );
        assert_eq!(
            chezmoi_init_args("user", true, true),
            ["init", "--apply", "--", "user"]
        );
        assert_eq!(
            chezmoi_init_args("user", false, false),
            ["init", "--", "user"]
        );
    }
    #[test]
    fn chezmoi_update_args_never_force() {
        assert_eq!(chezmoi_update_args(false), ["update", "--exclude=scripts"]);
        assert_eq!(chezmoi_update_args(true), ["update"]);
    }
    #[test]
    fn chezmoi_source_exists_only_for_non_empty_or_non_directory_paths() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("chezmoi");
        assert!(!chezmoi_source_exists(&source));
        fs::create_dir(&source).unwrap();
        assert!(!chezmoi_source_exists(&source));
        fs::write(source.join("dot_zshrc"), "").unwrap();
        assert!(chezmoi_source_exists(&source));
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(chezmoi_source_exists(&file));
    }
    #[test]
    fn parses_chezmoi_repo_override_only_with_init() {
        let config = Config::default();
        let args = |a: &[&str]| a.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
        let o = parse_options(
            &args(&["init", "--chezmoi-repo", "git@github.com:user/dotfiles.git"]),
            &config,
        )
        .unwrap();
        assert_eq!(
            o.chezmoi_repo.as_deref(),
            Some("git@github.com:user/dotfiles.git")
        );
        let o = parse_options(&args(&["--chezmoi-repo=user", "init"]), &config).unwrap();
        assert_eq!(o.chezmoi_repo.as_deref(), Some("user"));
        for bad in [
            &["--chezmoi-repo", "user"][..],
            &["init", "--chezmoi-repo"],
            &["init", "--chezmoi-repo", "--apply"],
            &["init", "--chezmoi-repo=-x"],
            &["init", "--chezmoi-repo", "a b"],
            &["init", "--chezmoi-repo", "ext::sh"],
            &["init", "--chezmoi-repo=user", "--chezmoi-repo=other"],
        ] {
            assert!(parse_options(&args(bad), &config).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    mod chezmoi {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        const REPO: &str = "git@github.com:user/dotfiles.git";

        struct Fixture {
            _dir: tempfile::TempDir,
            bin: PathBuf,
            config_dir: PathBuf,
            source: PathBuf,
            log: PathBuf,
        }
        fn executable(path: &Path, contents: &str) {
            fs::write(path, contents).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        /// Fake `chezmoi` (optionally installed up front) and `brew` whose
        /// `install chezmoi` installs it. `chezmoi source-path` prints the
        /// fixture source; `chezmoi init` populates it and writes a manul
        /// config.toml, as a dotfiles repository managing it would.
        fn fixture(with_chezmoi: bool) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            let config_dir = dir.path().join("config");
            let source = dir.path().join("source");
            let log = dir.path().join("commands.log");
            fs::create_dir_all(&bin).unwrap();
            fs::create_dir_all(&config_dir).unwrap();
            let managed = dir.path().join("managed.toml");
            fs::write(&managed, "[chezmoi]\nrepo = \"reloaded/dotfiles\"\n").unwrap();
            let template = dir.path().join("chezmoi.template");
            let chezmoi = format!(
                "#!/bin/sh\nprintf 'chezmoi %s\\n' \"$*\" >> '{log}'\n\
                 if [ \"$1\" = source-path ]; then printf '%s\\n' '{source}'; exit 0; fi\n\
                 if [ \"$1\" = init ]; then /bin/mkdir -p '{source}'; /bin/cp '{managed}' '{source}/dot_manul'; /bin/cp '{managed}' '{config}/config.toml'; fi\n",
                log = log.display(),
                source = source.display(),
                managed = managed.display(),
                config = config_dir.display(),
            );
            fs::write(&template, &chezmoi).unwrap();
            if with_chezmoi {
                executable(&bin.join("chezmoi"), &chezmoi);
            }
            executable(
                &bin.join("brew"),
                &format!(
                    "#!/bin/sh\nprintf 'brew %s\\n' \"$*\" >> '{log}'\n\
                     if [ \"$1 $2\" = 'install chezmoi' ]; then /bin/cp '{template}' '{target}'; /bin/chmod 755 '{target}'; fi\n",
                    log = log.display(),
                    template = template.display(),
                    target = bin.join("chezmoi").display(),
                ),
            );
            Fixture {
                _dir: dir,
                bin,
                config_dir,
                source,
                log,
            }
        }
        fn app(f: &Fixture, dry_run: bool, config: Config) -> App {
            App {
                config: Config {
                    config_dir: f.config_dir.clone(),
                    ..config
                },
                runner: Runner::new(dry_run),
                brew_checked: false,
                self_updated: false,
                xcode_done: false,
                chezmoi_done: false,
            }
        }
        fn log(f: &Fixture) -> String {
            fs::read_to_string(&f.log).unwrap_or_default()
        }

        #[test]
        fn init_installs_initializes_applies_and_reloads_config() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(false);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let mut app = app(&f, false, Config::default());
            app.chezmoi_init(Some(REPO));
            assert!(!app.runner.failed);
            assert_eq!(
                log(&f),
                format!(
                    "brew install chezmoi\nchezmoi source-path\n\
                     chezmoi init --apply --exclude=scripts -- {REPO}\n"
                )
            );
            assert!(app.chezmoi_done);
            // The chezmoi-managed config.toml is in effect for later steps.
            assert_eq!(app.config.chezmoi_repo, "reloaded/dotfiles");
            assert_eq!(app.config.config_dir, f.config_dir);
            // The explicit step in the same run does not update again.
            app.chezmoi_update();
            assert_eq!(log(&f).lines().count(), 3);
        }

        #[test]
        fn init_uses_configured_repo_and_runs_scripts_only_when_enabled() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let config = Config {
                chezmoi_repo: "user".into(),
                chezmoi_run_scripts: true,
                ..Config::default()
            };
            let mut app = app(&f, false, config);
            app.chezmoi_init(None);
            assert!(!app.runner.failed);
            assert_eq!(
                log(&f),
                "chezmoi source-path\nchezmoi init --apply -- user\n"
            );
        }

        #[test]
        fn init_without_apply_does_not_reload_config() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let config = Config {
                chezmoi_repo: "user".into(),
                chezmoi_apply_on_init: false,
                ..Config::default()
            };
            let mut app = app(&f, false, config);
            app.chezmoi_init(None);
            assert_eq!(log(&f), "chezmoi source-path\nchezmoi init -- user\n");
            assert_eq!(app.config.chezmoi_repo, "user");
            assert!(!app.chezmoi_done);
        }

        #[test]
        fn init_without_repo_does_nothing() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(false);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let mut app = app(&f, false, Config::default());
            app.chezmoi_init(None);
            assert!(log(&f).is_empty());
            assert!(app.runner.results.is_empty());
        }

        #[test]
        fn init_never_replaces_existing_source_and_update_runs_after() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            fs::create_dir_all(&f.source).unwrap();
            fs::write(f.source.join("dot_zshrc"), "").unwrap();
            let mut app = app(&f, false, Config::default());
            app.chezmoi_init(Some(REPO));
            assert!(!app.runner.failed);
            assert_eq!(log(&f), "chezmoi source-path\n");
            assert!(!f.config_dir.join("config.toml").exists());
            assert!(app.runner.results.iter().any(|r| {
                r.label == "chezmoi init"
                    && r.kind == ResultKind::Skipped
                    && r.detail.contains("already exists")
            }));
            app.chezmoi_update();
            assert_eq!(
                log(&f),
                "chezmoi source-path\nchezmoi source-path\nchezmoi update --exclude=scripts\n"
            );
        }

        #[test]
        fn invalid_reloaded_config_is_a_failure_and_keeps_previous_config() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let mut app = app(&f, false, Config::default());
            fs::write(f.config_dir.join("config.toml"), "wat = []\n").unwrap();
            app.reload_config();
            assert!(app.runner.failed);
            assert!(app.config.chezmoi_repo.is_empty());
        }

        #[test]
        fn dry_run_init_prints_commands_without_cloning() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(false);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let _xdg = EnvVarGuard::set("XDG_DATA_HOME", f.source.clone().into());
            let mut app = app(&f, true, Config::default());
            app.chezmoi_init(Some(REPO));
            assert!(!app.runner.failed);
            assert!(log(&f).is_empty(), "{}", log(&f));
            assert!(!f.source.exists());
            let dry: Vec<&str> = app
                .runner
                .results
                .iter()
                .filter(|r| r.kind == ResultKind::DryRun)
                .map(|r| r.label.as_str())
                .collect();
            assert_eq!(
                dry,
                ["brew install chezmoi", &format!("chezmoi init {REPO}")]
            );
        }
    }
}
