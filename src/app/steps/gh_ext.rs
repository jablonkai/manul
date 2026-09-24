use crate::app::App;
use crate::runner::have;
use std::process::Command;

const LIST_LABEL: &str = "gh extension list";
const UPGRADE_LABEL: &str = "gh extension upgrade --all";

/// One row of `gh extension list` output.
#[derive(Debug, PartialEq, Eq)]
struct GhExtension {
    name: String,
    repo: String,
    version: String,
}

impl GhExtension {
    fn describe(&self) -> String {
        let details: Vec<&str> = [self.repo.as_str(), self.version.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        if details.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, details.join(", "))
        }
    }
}

/// Parses the non-TTY `gh extension list` output: tab-separated `name`,
/// `repo` and `version` columns (repo is empty for local extensions). Lines
/// without a tab or without a name, such as informational messages, are
/// ignored.
fn parse_gh_extension_list(text: &str) -> Vec<GhExtension> {
    text.lines()
        .filter(|line| line.contains('\t'))
        .filter_map(|line| {
            let mut cols = line.split('\t').map(str::trim);
            let name = cols.next().filter(|name| !name.is_empty())?;
            Some(GhExtension {
                name: name.to_string(),
                repo: cols.next().unwrap_or_default().to_string(),
                version: cols.next().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// Runs the read-only `gh extension list` query and parses its output.
fn gh_extension_list() -> Result<Vec<GhExtension>, String> {
    let output = Command::new("gh")
        .args(["extension", "list"])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("exited with {}", output.status));
    }
    Ok(parse_gh_extension_list(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

impl App {
    /// Lists installed GitHub CLI extensions and, when any are installed,
    /// upgrades them all with a single `gh extension upgrade --all`, then
    /// prints which extensions were checked. Dry-run prints both commands
    /// without running either.
    pub(crate) fn gh_extensions(&mut self) {
        if !have("gh") {
            self.runner.skip(UPGRADE_LABEL, "not installed");
            return;
        }
        if self.runner.dry_run {
            self.runner.command(LIST_LABEL, "gh", ["extension", "list"]);
            self.runner
                .command(UPGRADE_LABEL, "gh", ["extension", "upgrade", "--all"]);
            return;
        }
        let extensions = match gh_extension_list() {
            Ok(extensions) => extensions,
            Err(e) => {
                self.runner.fail(LIST_LABEL, e);
                return;
            }
        };
        if extensions.is_empty() {
            self.runner
                .skip(UPGRADE_LABEL, "no gh extensions installed");
            return;
        }
        self.runner
            .command(UPGRADE_LABEL, "gh", ["extension", "upgrade", "--all"]);
        println!("gh extensions checked ({}):", extensions.len());
        for extension in &extensions {
            println!("  - {}", extension.describe());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ext(name: &str, repo: &str, version: &str) -> GhExtension {
        GhExtension {
            name: name.into(),
            repo: repo.into(),
            version: version.into(),
        }
    }

    #[test]
    fn parses_tab_separated_extension_list() {
        let text = "gh dash\tdlvhdr/gh-dash\tv4.7.1\n\
                    gh copilot\tgithub/gh-copilot\tv1.0.5\n\
                    gh local\t\t\n\
                    \n\
                    no installed extensions found\n";
        assert_eq!(
            parse_gh_extension_list(text),
            [
                ext("gh dash", "dlvhdr/gh-dash", "v4.7.1"),
                ext("gh copilot", "github/gh-copilot", "v1.0.5"),
                ext("gh local", "", ""),
            ]
        );
    }

    #[test]
    fn parses_empty_extension_list() {
        assert!(parse_gh_extension_list("").is_empty());
        assert!(parse_gh_extension_list("\n\n").is_empty());
        assert!(parse_gh_extension_list("\tno-name\tv1\n").is_empty());
    }

    #[test]
    fn describes_extension_with_available_details() {
        assert_eq!(
            ext("gh dash", "dlvhdr/gh-dash", "v4.7.1").describe(),
            "gh dash (dlvhdr/gh-dash, v4.7.1)"
        );
        assert_eq!(ext("gh local", "", "").describe(), "gh local");
        assert_eq!(ext("gh x", "", "abc123").describe(), "gh x (abc123)");
    }
}
