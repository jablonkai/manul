use crate::app::App;
use crate::runner::have;
use std::process::Command;

/// Runs the read-only `pipx list --short` query (also during dry-run) and
/// returns its combined stdout and stderr. pipx reports venv problems as
/// warnings on stderr and exits non-zero when any are found, so the exit
/// status is deliberately not treated as a failure here.
fn pipx_list() -> Result<String, String> {
    let output = Command::new("pipx")
        .args(["list", "--short"])
        .output()
        .map_err(|e| e.to_string())?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push('\n');
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(text)
}

/// Whether `pipx list` output reports a venv whose Python interpreter is
/// missing, which happens after the interpreter pipx venvs were built with
/// (typically a Homebrew Python) is upgraded or removed. pipx prints
/// `package <name> has invalid interpreter <path>` per venv and a closing
/// `One or more packages have a missing python interpreter.` hint; matching is
/// case-insensitive and tolerant of ANSI styling around the package name.
fn has_invalid_interpreter(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.to_ascii_lowercase();
        line.contains("invalid interpreter") || line.contains("missing python interpreter")
    })
}

impl App {
    /// Upgrades every pipx package with `pipx upgrade-all`. When `pipx list`
    /// reports venvs with an invalid interpreter (e.g. after a Homebrew
    /// Python upgrade), `pipx reinstall-all` runs first to rebuild them
    /// against the current interpreter. Failures stay rolled up per command.
    pub(crate) fn pipx(&mut self) {
        if !have("pipx") {
            self.runner.skip("pipx upgrade-all", "not installed");
            return;
        }
        match pipx_list() {
            Ok(text) if has_invalid_interpreter(&text) => {
                self.runner.warn(
                    "pipx venvs have an invalid interpreter (Python changed); reinstalling them",
                );
                self.runner
                    .command("pipx reinstall-all", "pipx", ["reinstall-all"]);
            }
            Ok(_) => {}
            Err(e) => self.runner.warn(format!(
                "pipx list failed ({e}); upgrading without a health check"
            )),
        }
        self.runner
            .command("pipx upgrade-all", "pipx", ["upgrade-all"]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn healthy_output_needs_no_reinstall() {
        let text = "black 24.8.0\nmarkitdown 0.1.2\npre-commit 3.8.0\n";
        assert!(!has_invalid_interpreter(text));
    }

    #[test]
    fn broken_output_needs_reinstall() {
        let text = "black 24.8.0\n   package \u{1b}[31m\u{1b}[1mmarkitdown\u{1b}[0m has invalid \
                    interpreter /opt/homebrew/opt/python@3.12/bin/python3.12\r⚠️\n\n\
                    One or more packages have a missing python interpreter.\n    \
                    To fix, execute: pipx reinstall-all\n";
        assert!(has_invalid_interpreter(text));
        assert!(has_invalid_interpreter(
            "   package ruff has Invalid Interpreter /x/python"
        ));
        assert!(has_invalid_interpreter(
            "One or more packages have a missing python interpreter."
        ));
    }

    #[test]
    fn empty_output_needs_no_reinstall() {
        assert!(!has_invalid_interpreter(""));
        assert!(!has_invalid_interpreter(
            "\nnothing has been installed with pipx 😴\n"
        ));
        assert!(!has_invalid_interpreter(
            "   package old has missing internal pipx metadata.\n"
        ));
    }
}
