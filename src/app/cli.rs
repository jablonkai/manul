use crate::VERSION;
use crate::app::steps::{BREW_ALIAS, STEPS, configured_step_disabled, ordered_steps};
use crate::config::{Config, validate_chezmoi_repo};
use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub(crate) struct Options {
    pub(crate) dry_run: bool,
    pub(crate) init: bool,
    pub(crate) only: Vec<String>,
    pub(crate) skip: Vec<String>,
    /// Ids in `only` that came only from alias expansion (never named
    /// individually); these still honor configured disables.
    pub(crate) only_from_alias: BTreeSet<String>,
    /// `init --chezmoi-repo <repo>`: overrides `[chezmoi].repo` for the
    /// bootstrap on a fresh machine (validated like the config value).
    pub(crate) chezmoi_repo: Option<String>,
}

pub(crate) fn parse_options(args: &[String], config: &Config) -> Result<Options, String> {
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
    let named: BTreeSet<String> = o.only.iter().filter(|x| *x != "brew").cloned().collect();
    o.only = expand_alias(o.only);
    o.skip = expand_alias(o.skip);
    o.only_from_alias = o
        .only
        .iter()
        .filter(|id| !named.contains(*id))
        .cloned()
        .collect();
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

pub(crate) fn usage(config: &Config) {
    println!(
        "Usage: manul [options] [step-id ...]\n\nOptions:\n  -h, --help\n  -V, --version\n  -n, --dry-run\n  -l, --list\n  -o, --only IDS\n  -s, --skip IDS\n\nSubcommands:\n  init [--chezmoi-repo REPO]\n  project add|remove|init [PATH]\n  project list\n  project prune [-n|--dry-run]\n  project refresh [-n|--dry-run] [PATH]\n  project hooks [-n|--dry-run] [--all | PATH]\n  brew install|update|uninstall [--]TYPE PACKAGE\n    TYPE: brew|formula|cask|tap|mas|vscode|whalebrew\n  brew drift\n  config [--path | --check]\n  pins\n  agents prune [-n|--dry-run]\n  skills prune [-n|--dry-run]\n  self rollback [-n|--dry-run]\n\nAvailable steps:"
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

pub(crate) fn print_auth_reminder() {
    println!(
        "\n⚠ Manual authentication still required\n  gh             gh auth login\n  Claude Code    claude → /login\n  Codex          sign in on first run\n  Antigravity    sign in on first run\n  Cursor         cursor-agent login\n  Kiro           sign in on first run\n  Copilot        GitHub sign-in on first run\n  OpenCode       opencode auth login\n  Kilo           sign in on first run\n  Picsart        gen-ai login"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::steps::should_run;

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
        assert!(options.only_from_alias.is_empty());
        // --skip still wins over --only for a step present in both.
        assert!(!should_run(
            "sdk",
            &options.only,
            &options.skip,
            false,
            false
        ));
        assert!(should_run(
            "rust",
            &options.only,
            &options.skip,
            false,
            false
        ));
    }

    #[test]
    fn brew_alias_expands_to_every_brew_step_and_tracks_origin() {
        let config = Config::default();
        let options = parse_options(&args(&["--skip", "brew"]), &config).unwrap();
        assert_eq!(options.skip, BREW_ALIAS);
        assert_eq!(options.skip.len(), 10);
        assert!(options.skip.iter().all(|id| id.starts_with("brew-")));

        let options = parse_options(&args(&["--only", "brew,brew-cleanup"]), &config).unwrap();
        assert!(!options.only_from_alias.contains("brew-cleanup"));
        assert!(options.only_from_alias.contains("brew-doctor"));
        assert!(options.only_from_alias.contains("brew-autoremove"));
        assert!(options.only_from_alias.contains("brew-upgrade"));

        // Positional ids count as individually named too.
        let options = parse_options(&args(&["brew", "brew-doctor"]), &config).unwrap();
        assert!(!options.only_from_alias.contains("brew-doctor"));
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
}
