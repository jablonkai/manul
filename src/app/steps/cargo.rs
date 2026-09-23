use crate::app::App;
use crate::runner::have;
use std::collections::HashSet;
use std::process::Command;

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

impl App {
    /// Installs missing `[cargo].tools`, updates the installed ones one by one
    /// via cargo-update, and runs `cargo install-update --all` only when
    /// `[cargo].update_all` is set. Rustup components are never touched here.
    pub(crate) fn cargo_tools(&mut self) {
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
