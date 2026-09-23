use crate::app::App;
use crate::app::paths::find_in_path;
use crate::config::{normalize_python_name, uv_tool_name};
use crate::runner::have;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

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

impl App {
    /// Installs missing `[uv].tools` with `uv tool install <spec>` (keeping
    /// extras and version constraints as written) and upgrades installed ones
    /// one by one with `uv tool upgrade <name>`, which respects the
    /// constraints recorded at install time. `uv tool upgrade --all` is never
    /// run, so unrelated uv tools stay untouched. A missing tool whose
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
