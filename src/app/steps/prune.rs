//! The removal flow shared by `manul agents prune` and `manul skills prune`:
//! report each orphan manul created, leave the ones it must not touch in
//! place, and delete the rest together with their sync records.

use crate::runner::Runner;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// One orphan found by a prune.
pub(crate) struct PruneCandidate {
    pub(crate) label: String,
    pub(crate) path: PathBuf,
    /// Why it is left in place (edited, a symlink, ...); `None` removes it.
    pub(crate) keep: Option<String>,
    /// Sync record removed, best effort, once `path` is gone. A leftover
    /// record only ever matches the exact content manul wrote, so it is
    /// harmless.
    pub(crate) record: PathBuf,
}

/// Removes every candidate not marked `keep` with `remove`, recording one
/// result each. `candidates` is the orphan lookup (its error is the failure
/// detail); `noun` names what is pruned in the overall label
/// (`prune <noun>`).
pub(crate) fn prune(
    runner: &mut Runner,
    noun: &str,
    candidates: Result<Vec<PruneCandidate>, String>,
    remove: fn(&Path) -> io::Result<()>,
) {
    let candidates = match candidates {
        Ok(candidates) => candidates,
        Err(detail) => {
            runner.fail(format!("prune {noun}"), detail);
            return;
        }
    };
    if candidates.is_empty() {
        runner.skip(format!("prune {noun}"), format!("no orphaned {noun}"));
        return;
    }
    for candidate in candidates {
        let PruneCandidate {
            label,
            path,
            keep,
            record,
        } = candidate;
        if let Some(reason) = keep {
            runner.skip(label, reason);
        } else if runner.dry_run {
            runner.dry_run_result(label, format!("would remove {}", path.display()));
        } else {
            match remove(&path) {
                Ok(()) => {
                    let _ = fs::remove_file(&record);
                    runner.ok(label, format!("removed {}", path.display()));
                }
                Err(e) => runner.fail(label, format!("{}: {e}", path.display())),
            }
        }
    }
}
