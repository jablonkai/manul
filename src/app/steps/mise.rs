//! `mise-projects`: installs the tool versions registered projects pin with
//! mise. The project registry is the trust boundary; manul only runs the
//! fixed `mise install` inside each eligible project and never upgrades or
//! edits version declarations.

use crate::app::App;
use crate::projects::{self, MISE_INSTALL_ARGS, Registry};
use crate::runner::{Runner, have};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

impl App {
    pub(crate) fn mise_projects(&mut self) {
        if !have("mise") {
            self.runner.skip("mise projects", "not installed");
            return;
        }
        let entries = match Registry::new(&self.config).entries() {
            Ok(entries) => entries,
            Err(e) => {
                self.runner.fail("mise projects", e);
                return;
            }
        };
        let snapshot = |root: &Path| have("git").then(|| git_tracked_status(root)).flatten();
        install_mise_projects(&mut self.runner, &entries, snapshot);
    }
}

/// Runs `mise install` in each eligible project, one result per project.
/// `snapshot` returns a project's `git status --porcelain` output, or `None`
/// when it is not a Git work tree; it is only consulted for real runs.
fn install_mise_projects(
    runner: &mut Runner,
    entries: &[PathBuf],
    snapshot: impl Fn(&Path) -> Option<String>,
) {
    if entries.is_empty() {
        runner.skip(
            "mise projects",
            "no registered projects (see 'project add')",
        );
        return;
    }
    for root in entries {
        let label = format!("mise install {}", root.display());
        if let Some(reason) = projects::mise_skip_reason(root) {
            runner.skip(label, reason);
            continue;
        }
        let before = (!runner.dry_run).then(|| snapshot(root)).flatten();
        let ok = runner.command_at(label, root, "mise", MISE_INSTALL_ARGS);
        if !ok || runner.dry_run {
            continue;
        }
        if let (Some(before), Some(after)) = (before, snapshot(root)) {
            let changed = projects::unexpected_tracked_changes(&before, &after);
            if !changed.is_empty() {
                runner.warn(format!(
                    "mise install changed tracked files in {} (review them):\n  {}",
                    root.display(),
                    changed.join("\n  ")
                ));
            }
        }
    }
}

/// `git status --porcelain` for tracked files only, or `None` when `root` is
/// not inside a Git work tree (or Git fails).
fn git_tracked_status(root: &Path) -> Option<String> {
    let output = Command::new("git")
        .args(["status", "--porcelain=v1", "--untracked-files=no"])
        .current_dir(root)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runner::ResultKind;
    use std::cell::Cell;
    use std::fs;

    #[test]
    fn no_registered_projects_is_a_single_skip() {
        let mut runner = Runner::new(true);
        install_mise_projects(&mut runner, &[], |_| None);
        assert_eq!(runner.results.len(), 1);
        assert_eq!(runner.results[0].kind, ResultKind::Skipped);
        assert!(!runner.failed);
    }

    #[test]
    fn dry_run_reports_each_project_and_never_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let with = dir.path().join("with");
        let without = dir.path().join("without");
        fs::create_dir_all(&with).unwrap();
        fs::create_dir_all(&without).unwrap();
        fs::write(with.join(".tool-versions"), "node 20\n").unwrap();
        let entries = [with.clone(), without, dir.path().join("gone")];
        let calls = Cell::new(0);
        let mut runner = Runner::new(true);
        install_mise_projects(&mut runner, &entries, |_| {
            calls.set(calls.get() + 1);
            None
        });
        let kinds: Vec<_> = runner.results.iter().map(|r| r.kind).collect();
        assert_eq!(
            kinds,
            [ResultKind::DryRun, ResultKind::Skipped, ResultKind::Skipped]
        );
        assert_eq!(
            runner.results[0].label,
            format!("mise install {}", with.display())
        );
        assert_eq!(calls.get(), 0);
        assert!(!runner.failed);
    }
}
