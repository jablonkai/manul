use crate::app::App;
use crate::app::paths::{find_in_path, resolves_into};
use crate::app::steps::reinstall_needed;
use crate::config::{normalize_python_name, uv_tool_name};
use crate::runner::{have, query};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::{env, fs};

/// Installed uv tools keyed by normalized name, with the version specifiers
/// recorded at install time (empty when installed unpinned). `specifiers` is
/// false when uv could not report them (an older uv without
/// `--show-version-specifiers`); pins are then never compared.
struct UvToolList {
    installed: HashMap<String, Vec<String>>,
    specifiers: bool,
}

/// Runs the read-only `uv tool list --show-version-specifiers` query (also
/// during dry-run), falling back to a plain `uv tool list` when that fails.
fn uv_tool_list() -> Result<UvToolList, String> {
    match query("uv", &["tool", "list", "--show-version-specifiers"]) {
        Ok(text) => Ok(UvToolList {
            installed: parse_uv_tool_list(&text),
            specifiers: true,
        }),
        Err(_) => Ok(UvToolList {
            installed: parse_uv_tool_list(&query("uv", &["tool", "list"])?),
            specifiers: false,
        }),
    }
}

/// Parses `uv tool list` output into normalized tool names and their
/// normalized recorded specifiers. Tool lines look like `name v1.2.3`,
/// optionally followed by annotations such as `[required: >=1, <2]` or a
/// path; the `- executable` lines below them and any other text are ignored.
fn parse_uv_tool_list(text: &str) -> HashMap<String, Vec<String>> {
    text.lines()
        .filter(|line| !line.starts_with(char::is_whitespace) && !line.starts_with('-'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let version = parts.next()?.strip_prefix('v')?;
            if !(version.starts_with(|c: char| c.is_ascii_digit())
                && uv_tool_name(name) == Some(name))
            {
                return None;
            }
            let required = line
                .split_once("[required: ")
                .and_then(|(_, rest)| rest.split_once(']'))
                .map_or("", |(required, _)| required);
            let specifiers = required
                .split(',')
                .map(|clause| normalize_uv_clause(clause).unwrap_or_else(|| clause_key(clause)))
                .filter(|clause| !clause.is_empty())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            Some((normalize_python_name(name), specifiers))
        })
        .collect()
}

/// A version clause with whitespace removed and lowercased.
fn clause_key(clause: &str) -> String {
    clause
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Normalizes a simple version clause such as `>=01.2` to `>=1.2`: only an
/// operator followed by dot-separated numbers (optionally ending in `.*`)
/// qualifies; anything else (pre/post/local releases, `===`) is `None`
/// because comparing it with uv's normalized form would not be reliable.
fn normalize_uv_clause(clause: &str) -> Option<String> {
    let clause = clause_key(clause);
    let (op, version) = ["===", "==", "!=", "<=", ">=", "~=", "<", ">"]
        .iter()
        .find_map(|op| clause.strip_prefix(op).map(|v| (*op, v)))?;
    if op == "===" {
        return None;
    }
    let (release, wildcard) = match version.strip_suffix(".*") {
        Some(release) => (release, ".*"),
        None => (version, ""),
    };
    let segments = release
        .split('.')
        .map(|segment| {
            (!segment.is_empty() && segment.chars().all(|c| c.is_ascii_digit()))
                .then(|| segment.trim_start_matches('0'))
                .map(|trimmed| if trimmed.is_empty() { "0" } else { trimmed })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(format!("{op}{}{wildcard}", segments.join(".")))
}

/// The configured version pin of a validated `[uv].tools` spec as sorted,
/// normalized clauses, or `None` when the spec has no version clause or any
/// clause cannot be compared reliably.
fn uv_spec_pin(spec: &str, name: &str) -> Option<Vec<String>> {
    let rest = &spec[name.len()..];
    let rest = match rest.strip_prefix('[') {
        Some(extras) => extras.split_once(']').map_or("", |(_, tail)| tail),
        None => rest,
    };
    if rest.is_empty() {
        return None;
    }
    let clauses = rest
        .split(',')
        .map(normalize_uv_clause)
        .collect::<Option<BTreeSet<_>>>()?;
    Some(clauses.into_iter().collect())
}

/// Whether the executable at `path` resolves into a pipx virtual environment
/// (`.../pipx/venvs/...`, or below `$PIPX_HOME`).
fn pipx_owned(path: &Path) -> bool {
    let pipx_home: Vec<PathBuf> = env::var_os("PIPX_HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| fs::canonicalize(&home).unwrap_or(home))
        .into_iter()
        .collect();
    resolves_into(path, &pipx_home, &[&["pipx", "venvs"]])
}

impl App {
    /// Installs missing `[uv].tools` with `uv tool install <spec>` (keeping
    /// extras and version constraints as written) and upgrades installed ones
    /// one by one with `uv tool upgrade <name>`, which respects the
    /// constraints recorded at install time. An installed tool whose
    /// configured version constraint differs from the recorded one is
    /// reinstalled with `uv tool install --force <spec>` instead. `uv tool
    /// upgrade --all` is never run, so unrelated uv tools stay untouched. A missing tool whose
    /// executable is already provided by pipx is skipped with a warning so
    /// pipx and uv keep separate ownership.
    pub(crate) fn uv_tools(&mut self) {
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
            if let Some(recorded) = installed.installed.get(&normalize_python_name(name)) {
                let pin = uv_spec_pin(spec, name);
                if installed.specifiers && reinstall_needed(pin.as_ref(), Some(recorded)) {
                    self.runner.command(
                        format!("uv tool install --force {name} ({spec})"),
                        "uv",
                        ["tool", "install", "--force", spec.as_str()],
                    );
                    continue;
                }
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uv_tool_list() {
        let text = "black v24.8.0\n- black\n- blackd\n\
                    Pre_Commit v3.8.0 [required: >=3]\n- pre-commit\n\
                    cowsay v6.1 [required: >=5, <7]\n- cowsay\n\
                    mkdocs v1.6.1 (/Users/demo/.local/share/uv/tools/mkdocs)\n- mkdocs\n\
                    \n\
                    No tools installed\n\
                    warning: something odd\n\
                    notversion x\n";
        let installed = parse_uv_tool_list(text);
        let mut names: Vec<_> = installed.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(names, ["black", "cowsay", "mkdocs", "pre-commit"]);
        assert!(installed["black"].is_empty());
        assert_eq!(installed["pre-commit"], [">=3"]);
        assert_eq!(installed["cowsay"], ["<7", ">=5"]);
        assert!(parse_uv_tool_list("").is_empty());
    }

    #[test]
    fn uv_spec_pin_normalizes_comparable_constraints() {
        let pin = |spec: &str| uv_spec_pin(spec, uv_tool_name(spec).unwrap());
        assert_eq!(pin("ruff"), None);
        assert_eq!(pin("mkdocs[i18n]"), None);
        assert_eq!(pin("ruff==0.6.0").unwrap(), ["==0.6.0"]);
        assert_eq!(pin("mkdocs[i18n]>=01.6,<2").unwrap(), ["<2", ">=1.6"]);
        assert_eq!(pin("black==24.*").unwrap(), ["==24.*"]);
        assert_eq!(pin("black==24.1b1"), None);
        assert_eq!(pin("black===24.1"), None);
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
}
