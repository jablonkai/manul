use crate::app::paths::create_new_file;
use crate::app::steps::validate_step_config;
use crate::config::{Config, USER_CONFIG_TEMPLATE};
use crate::projects::{self, Registry};
use crate::skills::{self, ResolvedSkills};
use std::path::Path;
use std::process::Command;
use std::{env, fs};

/// Prints a non-fatal warning when the user's config.toml fails strict
/// validation, without letting that failure block the caller (`--help`,
/// which must render from embedded defaults regardless of user config
/// validity — see `run`).
pub(crate) fn warn_on_invalid_user_config() {
    if let Err(e) = Config::load().and_then(|config| validate_step_config(&config)) {
        warn_invalid(&e);
    }
}

/// Prints a validation error as a warning, without its own `error: ` prefix.
fn warn_invalid(error: &str) {
    eprintln!(
        "warning: {}",
        error.strip_prefix("error: ").unwrap_or(error)
    );
}

/// Handles the `config` subcommand: `manul config --path` prints the config
/// file path, and `manul config` opens it in an editor (creating it from the
/// template first if missing). Both resolve the config directory directly
/// (via `resolve_config_dir`) instead of going through `Config::load`'s
/// strict validation, and `manul config` only warns — never fails — when an
/// existing file has invalid TOML, an unknown key or bad `steps`, so a broken
/// config remains editable. `manul config --check` only validates (see
/// [`check_config`]). Any other argument is a usage error.
pub(crate) fn config_command(args: &[String]) -> Result<i32, String> {
    let print_path = match args {
        [] => false,
        [flag] if flag == "--path" => true,
        [flag] if flag == "--check" => return Ok(check_config()),
        _ => return Err("usage: manul config [--path | --check]".to_owned()),
    };
    let config_dir = Config::resolve_config_dir()?;
    let path = config_dir.join("config.toml");
    if print_path {
        println!("{}", path.display());
        return Ok(0);
    }
    // Exclusive create: a dangling symlink is never written through. A
    // symlink to an existing regular file (e.g. a dotfiles checkout) is
    // still opened for editing.
    fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
    if create_new_file(&path, USER_CONFIG_TEMPLATE.as_bytes())
        .map_err(|e| format!("error: {}: {e}", path.display()))?
    {
        println!("created: {}", path.display());
    } else if !path.is_file() {
        return Err(format!(
            "error: {} exists but is not a regular file",
            path.display()
        ));
    } else {
        let mut config = Config::default();
        if let Err(e) = config
            .apply_file(&path)
            .and_then(|()| validate_step_config(&config))
        {
            warn_invalid(&e);
            eprintln!(
                "warning: opening it anyway — fix the error above, or delete the file to regenerate the template"
            );
        }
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

/// `manul config --check`: validates the user config, its step ids, the global
/// skill selection and every registered project's `.manul.conf`, printing each
/// problem. Strictly read-only: creates, locks and writes nothing, and only
/// parses `.manul.conf` files. Returns 1 when anything is invalid.
fn check_config() -> i32 {
    let mut errors = Vec::new();
    let mut checked = 0;
    match Config::load() {
        Ok(config) => {
            errors.extend(validate_step_config(&config).err());
            errors.extend(skill_problems(skills::resolve(
                &config.groups,
                &config.enabled_groups,
                &config.extra_skills,
            )));
            match Registry::new(&config).entries() {
                Ok(roots) => {
                    for root in roots {
                        // Normal runs ignore missing projects, so they are
                        // not an error here either.
                        if !root.is_dir() {
                            eprintln!(
                                "warning: {}: missing directory (run 'manul project prune')",
                                skills::escape_control(&root.display().to_string())
                            );
                            continue;
                        }
                        checked += 1;
                        errors.extend(check_project(&config, &root));
                    }
                }
                Err(e) => errors.push(e),
            }
            if errors.is_empty() {
                println!("config ok ({checked} registered projects checked)");
            }
        }
        Err(e) => errors.push(format!("{e} (skills and projects not checked)")),
    }
    for error in &errors {
        eprintln!("error: {}", error.strip_prefix("error: ").unwrap_or(error));
    }
    i32::from(!errors.is_empty())
}

/// Problems the `projects` step would record for the `.manul.conf` in `root`.
/// The file is untrusted, so its text is escaped before it is printed.
fn check_project(config: &Config, root: &Path) -> Vec<String> {
    let project = match projects::load(root) {
        Ok(project) => project,
        Err(e) => return vec![skills::escape_control(&e)],
    };
    let mut problems = skill_problems(skills::resolve_project(
        &config.groups,
        &project.groups,
        &project.skills,
    ));
    problems.extend(skills::skill_targets(&project.targets, root, true).1);
    let conf = skills::escape_control(&root.join(".manul.conf").display().to_string());
    problems.iter().map(|p| format!("{conf}: {p}")).collect()
}

fn skill_problems(resolved: ResolvedSkills) -> Vec<String> {
    resolved
        .unknown_groups
        .iter()
        .map(|group| format!("unknown skill group: {}", skills::escape_control(group)))
        .chain(resolved.conflicts)
        .chain(resolved.warnings)
        .collect()
}

/// Picks the editor command to use: `VISUAL`, then `EDITOR`, then `vi`. A
/// blank value counts as unset.
fn resolve_editor(visual: Option<String>, editor: Option<String>) -> String {
    let set = |value: &String| !value.trim().is_empty();
    visual
        .filter(set)
        .or(editor.filter(set))
        .unwrap_or_else(|| "vi".to_owned())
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn resolve_editor_ignores_blank_values() {
        for blank in ["", "  \t"] {
            let blank = || Some(blank.to_string());
            assert_eq!(
                resolve_editor(blank(), Some("code --wait".to_string())),
                "code --wait"
            );
            assert_eq!(resolve_editor(blank(), blank()), "vi");
        }
    }

    #[test]
    fn resolve_editor_falls_back_to_vi_when_neither_set() {
        let editor = resolve_editor(None, None);
        assert_eq!(editor, "vi");
    }
}
