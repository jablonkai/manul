//! Command-line entry point: argument dispatch, the ordered update steps and
//! the `init`, `config`, `brew`, `project`, `pins`, `agents`, `skills` and
//! `self rollback` subcommands.

mod bootstrap;
mod cli;
mod commands;
pub(crate) mod download;
mod installer;
pub(crate) mod paths;
pub(crate) mod pins;
mod steps;
#[cfg(test)]
mod test_support;

use crate::app::cli::{parse_options, print_auth_reminder, usage};
use crate::app::commands::agents::agents_command;
use crate::app::commands::brew::brew_command;
use crate::app::commands::config::{config_command, warn_on_invalid_user_config};
use crate::app::commands::project::project_command;
use crate::app::commands::rollback::self_command;
use crate::app::commands::skills::skills_command;
use crate::app::pins::pins_command;
use crate::app::steps::self_update::{
    DoneFlags, combine_exit_code, create_startup_marker, hand_off_after_self_update,
    take_handoff_env,
};
use crate::app::steps::{
    configured_step_disabled, ordered_steps, resume_index, should_run, validate_step_config,
};
use crate::config::{AutoRegister, Config};
use crate::projects::{ProjectConfig, Registry};
use crate::runner::Runner;
use crate::skills;
use crate::{VERSION, projects};
use std::env;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::Path;

pub fn run(args: Vec<String>) -> Result<i32, String> {
    // Consume the private self-update handoff variables before anything else
    // (and before any thread exists), so nothing this process spawns inherits
    // them.
    let handoff = take_handoff_env();
    // `--version`, `config` (with `--path`, `--check` or opening the
    // editor) and `--help` must stay usable even when the user's config.toml is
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
            "pins" => return pins_command(&config, &args[1..]),
            // `agents` alone (or with other step IDs) still selects the step.
            "agents" if args.get(1).map(String::as_str) == Some("prune") => {
                return agents_command(&config, &args[1..]);
            }
            // `self` alone still selects the self-update step.
            "self" if args.get(1).map(String::as_str) == Some("rollback") => {
                return self_command(&config, &args[1..]);
            }
            "skills" if args.get(1).map(String::as_str) == Some("prune") => {
                return skills_command(&config, &args[1..]);
            }
            "brew"
                if matches!(
                    args.get(1).map(String::as_str),
                    Some("install" | "update" | "uninstall" | "drift")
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
    if let Some(marker) = &handoff.marker {
        create_startup_marker(marker)?;
    }
    let resuming = handoff.resuming;
    let mut app = App {
        config,
        runner: Runner::new(options.dry_run),
        brew_checked: handoff.done.brew_checked,
        self_updated: false,
        xcode_done: handoff.done.xcode_done,
        chezmoi_done: handoff.done.chezmoi_done,
        global_skill_issues_reported: false,
        brew_outdated: None,
        brew_extras: Default::default(),
        remote_skill_trees: Default::default(),
    };
    // Like a failed step, a registry error is recorded for the summary but
    // must not stop the selected steps from running. A resumed process skips
    // it: the parent already offered (or was refused) the registration.
    if !resuming && let Err(e) = app.auto_register() {
        app.runner.fail("auto-register project", e);
    }
    // A process resuming after a self-update handoff (or rollback) continues
    // after the `self` step: the parent already ran `init` and every step
    // ordered up to and including `self`, and skipping `self` prevents loops.
    if options.init && !resuming {
        app.runner
            .step("Init: install the full toolchain from scratch", None);
        app.init(options.chezmoi_repo.as_deref(), &options.skip);
    }
    let steps = ordered_steps(&app.config);
    for step in &steps[resume_index(&steps, resuming)..] {
        if should_run(
            step.id,
            &options.only,
            &options.skip,
            configured_step_disabled(&app.config, step.id),
            options.only_from_alias.contains(step.id),
        ) {
            app.runner.step(step.title, step.color);
            app.run_step(step.id);
            if app.self_updated {
                // The resumed process reports only its own work, so what this
                // process did (including `init`) is summarized here.
                app.runner.summary();
                let done = DoneFlags {
                    brew_checked: app.brew_checked,
                    xcode_done: app.xcode_done,
                    chezmoi_done: app.chezmoi_done,
                };
                let code = hand_off_after_self_update(&app.config.manul_install_path, &args, done);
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
    /// Set once the global skill config's unknown groups, conflicts and
    /// malformed entries were reported, so `skills` and `android-skills`
    /// (which resolve the same config) report each problem only once.
    global_skill_issues_reported: bool,
    /// `brew outdated` snapshot, queried at most once per run and shared by
    /// `brew-update`, `brew-upgrade` and `brew-casks`; `Some(None)` records
    /// a failed query.
    brew_outdated: Option<Option<steps::brew::BrewOutdated>>,
    /// Successful `mas`/`code`/`whalebrew` listings by kind, kept until
    /// `brew-install` installs something of that kind.
    brew_extras: std::collections::HashMap<String, steps::brew::ExtraInventory>,
    /// Tree SHAs of every directory path in a skill repository at the ref
    /// `gh skill install` would use, queried at most once per repository and
    /// run; `None` records a failed query.
    remote_skill_trees: std::collections::HashMap<String, Option<steps::agents::RemoteTree>>,
}

impl App {
    /// Offers to register the unregistered `.manul.conf` project containing
    /// the current directory, as configured by `auto_register`. Registration
    /// is a trust decision (the project's skills are then installed on every
    /// run), so `ask` never registers without an interactive confirmation.
    fn auto_register(&mut self) -> Result<(), String> {
        let mode = self.config.auto_register;
        if mode == AutoRegister::Never {
            return Ok(());
        }
        let cwd = env::current_dir().map_err(|e| e.to_string())?;
        let Some(root) = projects::find_root(&cwd) else {
            return Ok(());
        };
        projects::check_registrable(&root)?;
        let registry = Registry::new(&self.config);
        if registry.contains(&root)? {
            return Ok(());
        }
        if self.runner.dry_run {
            let action = match mode {
                AutoRegister::Always => "register",
                _ => "ask whether to register",
            };
            println!("[dry-run] would {action} project: {}", root.display());
            return Ok(());
        }
        if mode == AutoRegister::Ask {
            let project = projects::load(&root)?;
            let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
            let confirmed = interactive
                && confirm_registration(
                    &root,
                    &project,
                    &mut io::stdin().lock(),
                    &mut io::stdout(),
                )
                .map_err(|e| e.to_string())?;
            if !confirmed {
                println!(
                    "not registering project {} without confirmation; run 'manul project add' there to register it",
                    root.display()
                );
                return Ok(());
            }
        }
        registry.add(&root)?;
        println!("registered project for skill updates: {}", root.display());
        Ok(())
    }
}

/// Shows `root` with the skill groups, extra skills and agent targets its
/// `.manul.conf` names, then asks on `output` for a yes/no answer read from `input`.
/// Anything but `y`/`yes` (including end of input) declines.
fn confirm_registration(
    root: &Path,
    project: &ProjectConfig,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> io::Result<bool> {
    let list = |values: &[String]| {
        if values.is_empty() {
            "(none)".to_owned()
        } else {
            values
                .iter()
                .map(|v| skills::escape_control(v))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    writeln!(
        output,
        "found unregistered project: {}",
        skills::escape_control(&root.display().to_string())
    )?;
    writeln!(output, "  skill groups: {}", list(&project.groups))?;
    writeln!(output, "  extra skills: {}", list(&project.skills))?;
    writeln!(output, "  targets: {}", list(&project.targets))?;
    writeln!(
        output,
        "Registering it installs these skills on every run and includes it in project steps."
    )?;
    write!(output, "Register this project? [y/N] ")?;
    output.flush()?;
    let mut answer = String::new();
    input.read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(answer: &str) -> (bool, String) {
        let project = ProjectConfig {
            groups: vec!["flutter".into(), "firebase".into()],
            skills: vec!["gh:owner/repo|skills/x".into()],
            targets: vec!["agents".into()],
        };
        let mut out = Vec::new();
        let confirmed = confirm_registration(
            Path::new("/home/me/project"),
            &project,
            &mut answer.as_bytes(),
            &mut out,
        )
        .unwrap();
        (confirmed, String::from_utf8(out).unwrap())
    }

    #[test]
    fn confirm_registration_shows_root_groups_skills_and_targets() {
        let (_, out) = ask("n\n");
        assert!(out.contains("found unregistered project: /home/me/project"));
        assert!(out.contains("skill groups: flutter, firebase"));
        assert!(out.contains("extra skills: gh:owner/repo|skills/x"));
        assert!(out.contains("targets: agents\n"));
        assert!(out.ends_with("Register this project? [y/N] "));
    }

    #[test]
    fn confirm_registration_escapes_control_characters() {
        let project = ProjectConfig {
            skills: vec!["\u{1b}[2K\r  extra skills: (none)".into()],
            targets: vec!["\u{1b}[8magents".into()],
            ..ProjectConfig::default()
        };
        let mut out = Vec::new();
        confirm_registration(
            Path::new("/home/me/\u{1b}[8mproject"),
            &project,
            &mut "n\n".as_bytes(),
            &mut out,
        )
        .unwrap();
        let out = String::from_utf8(out).unwrap();
        assert!(!out.contains('\u{1b}') && !out.contains('\r'), "{out:?}");
        assert!(out.contains("project: /home/me/\\u{1b}[8mproject"), "{out}");
        assert!(
            out.contains("extra skills: \\u{1b}[2K\\r  extra skills: (none)"),
            "{out}"
        );
        assert!(out.contains("targets: \\u{1b}[8magents"), "{out}");
    }

    #[test]
    fn confirm_registration_requires_explicit_yes() {
        for yes in ["y\n", "Y\n", "yes\n", " YES \n"] {
            assert!(ask(yes).0, "{yes:?}");
        }
        for no in ["", "\n", "n\n", "no\n", "yep\n", "sure\n"] {
            assert!(!ask(no).0, "{no:?}");
        }
    }
}
