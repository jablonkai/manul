use crate::app::App;
use crate::app::commands::parse_dry_run;
use crate::app::paths::create_new_file;
use crate::config::Config;
use crate::projects;
use crate::projects::{PROJECT_CONFIG_TEMPLATE, Registry};
use crate::runner::{Runner, have};
use std::path::{Component, Path, PathBuf};
use std::{env, fs};

pub(crate) fn project_command(config: &Config, args: &[String]) -> Result<i32, String> {
    match args.first().map(String::as_str) {
        Some("hooks") => return project_hooks_command(config, &args[1..]),
        Some("prune") => return project_prune_command(config, &args[1..]),
        Some("refresh") => return project_refresh_command(config, &args[1..]),
        _ => {}
    }
    let usage = || {
        [
            "usage: manul project add|remove|init [PATH]",
            "usage: manul project list",
            PROJECT_PRUNE_USAGE,
            PROJECT_REFRESH_USAGE,
            PROJECT_HOOKS_USAGE,
        ]
        .join("\n")
    };
    let (action, path) = match args {
        [action] => (action.as_str(), None),
        [action, path] => (action.as_str(), Some(path)),
        _ => return Err(usage()),
    };
    // Resolved lazily so `list` never depends on the working directory,
    // which may have been deleted.
    let supplied = || match path {
        Some(path) => Ok(PathBuf::from(path)),
        None => env::current_dir().map_err(|e| e.to_string()),
    };
    let registry = Registry::new(config);
    match action {
        "list" if path.is_some() => return Err(usage()),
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
        "add" | "init" => {
            let supplied = supplied()?;
            let root = supplied
                .canonicalize()
                .map_err(|_| format!("error: no such directory: {}", supplied.display()))?;
            let conf = root.join(".manul.conf");
            if action == "init" {
                // Exclusive create: anything already holding the name,
                // including a (dangling) symlink, is never written through.
                if create_new_file(&conf, PROJECT_CONFIG_TEMPLATE.as_bytes())
                    .map_err(|e| format!("error: {}: {e}", conf.display()))?
                {
                    println!("created: {}", conf.display());
                }
            }
            if !projects::is_project_conf(&conf) {
                return Err(if fs::symlink_metadata(&conf).is_ok() {
                    format!("error: {} exists but is not a regular file", conf.display())
                } else {
                    format!("error: {} has no .manul.conf", root.display())
                });
            }
            registry.add(&root)?;
            println!("registered: {}", root.display());
        }
        "remove" => {
            let supplied = supplied()?;
            let absolute = if supplied.is_absolute() {
                supplied
            } else {
                env::current_dir()
                    .map_err(|e| e.to_string())?
                    .join(supplied)
            };
            let root = canonicalize_existing(&absolute);
            if registry.remove(&root)? {
                println!("removed: {}", root.display());
                return Ok(0);
            }
            // An entry that is not canonical (edited by hand, or a parent
            // replaced by a symlink since) still matches as written.
            let written = normalize_lexically(&absolute);
            if registry.remove(&written)? {
                println!("removed: {}", written.display());
                return Ok(0);
            }
            eprintln!("not registered: {}", root.display());
            return Ok(1);
        }
        _ => return Err(usage()),
    }
    Ok(0)
}

const PROJECT_PRUNE_USAGE: &str = "usage: manul project prune [-n|--dry-run]";

/// `manul project prune`: drops registered projects whose directory is gone.
fn project_prune_command(config: &Config, args: &[String]) -> Result<i32, String> {
    let registry = Registry::new(config);
    let (prefix, paths) = if parse_dry_run(args, PROJECT_PRUNE_USAGE)? {
        ("[dry-run] would prune", registry.missing()?)
    } else {
        ("pruned", registry.prune()?)
    };
    if paths.is_empty() {
        println!("nothing to prune");
    }
    for path in paths {
        println!("{prefix}: {}", path.display());
    }
    Ok(0)
}

const PROJECT_REFRESH_USAGE: &str = "usage: manul project refresh [-n|--dry-run] [PATH]";

fn parse_refresh_args(args: &[String]) -> Result<(bool, Option<PathBuf>), String> {
    let mut dry_run = false;
    let mut path = None;
    for arg in args {
        match arg.as_str() {
            "-n" | "--dry-run" => dry_run = true,
            a if a.starts_with('-') => {
                return Err(format!(
                    "error: unknown option {a}\n{PROJECT_REFRESH_USAGE}"
                ));
            }
            _ if path.is_some() => {
                return Err(format!(
                    "error: only one PATH allowed\n{PROJECT_REFRESH_USAGE}"
                ));
            }
            _ => path = Some(PathBuf::from(arg)),
        }
    }
    Ok((dry_run, path))
}

/// `manul project refresh`: installs and updates the skills of one registered
/// project (PATH, default the current directory).
fn project_refresh_command(config: &Config, args: &[String]) -> Result<i32, String> {
    let (dry_run, path) = parse_refresh_args(args)?;
    let supplied = match path {
        Some(path) => path,
        None => env::current_dir().map_err(|e| e.to_string())?,
    };
    let start = supplied
        .canonicalize()
        .map_err(|_| format!("error: no such directory: {}", supplied.display()))?;
    // The registry is the trust boundary: an unregistered project's
    // .manul.conf must never get its skills installed.
    let registered = Registry::new(config).entries()?;
    let root = projects::registered_root(&start, &registered).ok_or_else(|| {
        format!(
            "error: {} is not a registered project (see 'manul project add')",
            supplied.display()
        )
    })?;
    let mut app = App {
        config: config.clone(),
        runner: Runner::new(dry_run),
        brew_checked: false,
        self_updated: false,
        xcode_done: false,
        chezmoi_done: false,
        global_skill_issues_reported: false,
        brew_outdated: None,
        brew_extras: Default::default(),
        remote_skill_trees: Default::default(),
    };
    let p = projects::load(&root)?;
    app.install_skills(false, Some((&root, &p)));
    app.runner.summary();
    Ok(i32::from(app.runner.failed))
}

/// Canonicalizes the deepest existing ancestor of the absolute `path` and
/// appends the remaining components lexically, so a deleted project reached
/// through a symlinked parent still matches its canonical registry entry.
fn canonicalize_existing(path: &Path) -> PathBuf {
    for ancestor in path.ancestors() {
        if let Ok(base) = ancestor.canonicalize() {
            let rest = path.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return normalize_lexically(&base.join(rest));
        }
    }
    normalize_lexically(path)
}

/// Resolves `.` and `..` components without touching the filesystem.
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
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
    runner.step("Project hooks: install pre-commit hooks", None);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::ResultKind;

    #[test]
    fn normalizes_paths_lexically() {
        assert_eq!(
            normalize_lexically(Path::new("/a/other/./../old/")),
            PathBuf::from("/a/old")
        );
        assert_eq!(normalize_lexically(Path::new("/../x")), PathBuf::from("/x"));
    }

    #[cfg(unix)]
    #[test]
    fn canonicalizes_the_deepest_existing_ancestor() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        fs::create_dir_all(base.join("real/sub")).unwrap();
        std::os::unix::fs::symlink(base.join("real/sub"), base.join("link")).unwrap();
        for (path, expected) in [
            ("link", "real/sub"),
            ("link/gone/deeper", "real/sub/gone/deeper"),
            // `..` after a symlink leaves the link's target.
            ("link/../gone", "real/gone"),
            ("link/./gone/../old", "real/sub/old"),
        ] {
            assert_eq!(
                canonicalize_existing(&base.join(path)),
                base.join(expected),
                "{path}"
            );
        }
    }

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
    fn parses_project_refresh_arguments() {
        let args = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_refresh_args(&[]).unwrap(), (false, None));
        for both in [["-n", "repo"], ["repo", "--dry-run"]] {
            assert_eq!(
                parse_refresh_args(&args(&both)).unwrap(),
                (true, Some(PathBuf::from("repo")))
            );
        }
        assert!(parse_refresh_args(&args(&["a", "b"])).is_err());
        assert!(parse_refresh_args(&args(&["--all"])).is_err());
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
}
