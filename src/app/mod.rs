//! Command-line entry point: argument dispatch, the ordered update steps and
//! the `init`, `config`, `brew` and `project` subcommands.

mod bootstrap;
mod cli;
mod commands;
pub(crate) mod download;
mod installer;
mod paths;
mod steps;
#[cfg(test)]
mod test_support;

use crate::app::cli::{parse_options, print_auth_reminder, usage};
use crate::app::commands::brew::brew_command;
use crate::app::commands::config::{config_command, warn_on_invalid_user_config};
use crate::app::commands::project::project_command;
use crate::app::steps::self_update::{
    SELF_UPDATE_GUARD_ENV, SELF_UPDATE_MARKER_ENV, combine_exit_code, hand_off_after_self_update,
};
use crate::app::steps::{
    configured_step_disabled, ordered_steps, resume_index, should_run, validate_step_config,
};
use crate::config::Config;
use crate::projects::Registry;
use crate::runner::Runner;
use crate::{VERSION, projects};
use std::{env, fs};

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
    // Like a failed step, a registry error is recorded for the summary but
    // must not stop the selected steps from running.
    if let Err(e) = app.auto_register() {
        app.runner.fail("auto-register project", e);
    }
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
}
