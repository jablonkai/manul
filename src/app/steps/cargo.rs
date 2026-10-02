use crate::app::App;
use crate::app::steps::reinstall_needed;
use crate::config::cargo_tool_spec;
use crate::runner::{have, query};
use std::collections::HashMap;

/// Runs the read-only `cargo install --list` query (also during dry-run) and
/// returns the installed crate names with their versions.
fn cargo_install_list() -> Result<HashMap<String, String>, String> {
    Ok(parse_cargo_install_list(&query(
        "cargo",
        &["install", "--list"],
    )?))
}

/// Parses `cargo install --list` output into installed crate names mapped to
/// their versions (without the `v` prefix and build metadata). Crate lines
/// look like `name v1.2.3:` or `name v1.2.3 (source):`; the indented lines
/// below them list binaries and are ignored.
fn parse_cargo_install_list(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter(|line| !line.starts_with(char::is_whitespace) && line.trim_end().ends_with(':'))
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next()?;
            let version = parts.next()?.trim_end_matches(':').strip_prefix('v')?;
            let version = version.split_once('+').map_or(version, |(v, _)| v);
            Some((name.to_owned(), version.to_owned()))
        })
        .collect()
}

impl App {
    /// Installs missing `[cargo].tools`, updates the installed ones one by one
    /// via cargo-update, and runs `cargo install-update --all` only when
    /// `[cargo].update_all` is set. A tool pinned as `name@version` is
    /// installed with `--version`, left alone while the installed version
    /// matches, and reinstalled with `--force` when the pin changes; pinned
    /// tools are never passed to cargo-update. Rustup components are never
    /// touched here.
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
            for spec in &tools {
                let Some((tool, pin)) = cargo_tool_spec(spec) else {
                    self.runner
                        .fail(format!("cargo {spec}"), "invalid Cargo tool spec");
                    continue;
                };
                let mut args = vec!["install"];
                let installed_version = installed.get(tool).map(String::as_str);
                match (installed_version, pin) {
                    (None, _) => {}
                    (Some(current), Some(pin)) => {
                        if !reinstall_needed(Some(pin), Some(current)) {
                            self.runner
                                .skip(format!("cargo install {spec}"), "already at pinned version");
                            continue;
                        }
                        args.push("--force");
                    }
                    (Some(_), None) => {
                        if has_updater {
                            self.runner.command(
                                format!("cargo install-update {tool}"),
                                "cargo",
                                ["install-update", tool],
                            );
                        } else {
                            self.runner
                                .skip(format!("cargo install-update {tool}"), no_updater);
                        }
                        continue;
                    }
                }
                args.push(tool);
                if let Some(pin) = pin {
                    args.extend(["--version", pin]);
                }
                let label = match installed_version {
                    Some(current) => format!("cargo install {spec} (pin changed from {current})"),
                    None => format!("cargo install {spec}"),
                };
                self.runner.command(label, "cargo", args);
            }
        }
        if update_all {
            let pinned: Vec<&str> = tools
                .iter()
                .filter_map(|spec| {
                    cargo_tool_spec(spec).and_then(|(_, pin)| pin.map(|_| spec.as_str()))
                })
                .collect();
            if has_updater && !pinned.is_empty() {
                self.runner.warn(format!(
                    "cargo install-update --all may move pinned tools off their pin ({}); the next run reinstalls them",
                    pinned.join(", ")
                ));
            }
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
        let mut entries: Vec<_> = installed
            .iter()
            .map(|(name, version)| (name.as_str(), version.as_str()))
            .collect();
        entries.sort_unstable();
        assert_eq!(
            entries,
            [
                ("cargo-edit", "0.13.0"),
                ("cargo-nextest", "0.9.72"),
                ("my-tool", "0.1.0")
            ]
        );
        assert_eq!(
            parse_cargo_install_list("x v1.0.0-rc.1+abc:\n")
                .get("x")
                .map(String::as_str),
            Some("1.0.0-rc.1")
        );
        assert!(parse_cargo_install_list("").is_empty());
    }
}
