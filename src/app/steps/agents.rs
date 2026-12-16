//! Custom agents and the global `CLAUDE.md`: synced as raw files from the
//! configured source repository.

use crate::app::App;
use crate::app::download::{fetch_all, sha256_hex};
use crate::app::paths::{resolve_write_target, write_atomic};
use crate::app::steps::prune::{PruneCandidate, prune};
use crate::config::home_dir;
use crate::runner::{ResultKind, Runner, have};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where synced agents live, relative to `$HOME`.
pub(crate) const AGENTS_DIR: &str = ".claude/agents";

/// Directory (inside the manul config dir) holding the hashes of synced files.
pub(crate) const SYNC_STATE_DIR: &str = "synced";

impl App {
    pub(crate) fn sync_agents(&mut self) {
        if !have("gh") {
            self.runner.skip("custom agents", "gh not installed");
            return;
        }
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.fail("custom agents", e);
                return;
            }
        };
        let agents_dir = home.join(AGENTS_DIR);
        let names = self.config.agents.clone();
        let fetched = fetch_all(&names, |name| {
            gh_raw(&format!(
                "repos/{}/contents/{}/{}.agent.md",
                self.config.source_repo, self.config.agents_path, name
            ))
        });
        for (name, content) in names.iter().zip(fetched) {
            self.sync_raw(
                content,
                &agents_dir.join(format!("{name}.md")),
                format!("agent {name}"),
            );
        }
        let state_dir = self.config.config_dir.join(SYNC_STATE_DIR);
        match orphaned_agents(&agents_dir, &self.config.agents, &state_dir) {
            Ok(orphans) => {
                for orphan in orphans {
                    self.runner.skip(
                        format!("agent {}", orphan.name),
                        format!(
                            "no longer configured; {} left in place (run 'manul agents prune')",
                            orphan.path.display()
                        ),
                    );
                }
            }
            Err(e) => self.runner.fail(
                "custom agents: orphan check",
                format!("{}: {e}", agents_dir.display()),
            ),
        }
    }
    pub(crate) fn sync_claude_md(&mut self) {
        if !have("gh") {
            self.runner.skip("global CLAUDE.md", "gh not installed");
            return;
        }
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.fail("global CLAUDE.md", e);
                return;
            }
        };
        let api = format!(
            "repos/{}/contents/{}",
            self.config.source_repo, self.config.claude_md_path
        );
        self.sync_raw(
            gh_raw(&api),
            &home.join(".claude/CLAUDE.md"),
            "global CLAUDE.md".into(),
        );
    }
    /// Syncs completely fetched `content` (see [`gh_raw`]) to `dest`; a failed
    /// fetch leaves the destination untouched. Existing files that differ are
    /// replaced atomically, after a backup to `<dest>.bak` when locally
    /// edited. Sync is additive: nothing is ever deleted. Dry-run only reports
    /// what would change.
    fn sync_raw(&mut self, content: Result<Vec<u8>, String>, dest: &Path, label: String) {
        let content = match content {
            Ok(content) => content,
            Err(e) => {
                self.runner.fail(label, e);
                return;
            }
        };
        let state_dir = self.config.config_dir.join(SYNC_STATE_DIR);
        let result = if self.runner.dry_run {
            plan_sync(dest, &content, &state_dir)
                .map(|plan| (ResultKind::DryRun, plan.dry_run_detail(dest)))
        } else {
            sync_file(dest, &content, &state_dir).map(|(outcome, record_error)| {
                if let Some(e) = record_error {
                    self.runner.warn(format!(
                        "{label}: could not record the synced content in {} ({e}); \
                         the next upstream change will be backed up again",
                        state_dir.display()
                    ));
                }
                (ResultKind::Ok, outcome.detail(dest))
            })
        };
        match result {
            Ok((ResultKind::DryRun, detail)) => self.runner.dry_run_result(label, detail),
            Ok((_, detail)) => self.runner.ok(label, detail),
            Err(e) => self.runner.fail(label, format!("{}: {e}", dest.display())),
        }
    }
}

/// Fetches the raw file at the API path `api` (read-only, prints nothing).
fn gh_raw(api: &str) -> Result<Vec<u8>, String> {
    let output = Command::new("gh")
        .args(["api", api, "-H", "Accept: application/vnd.github.raw+json"])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("gh api exited with {}", output.status)
        } else {
            stderr
        });
    }
    if output.stdout.is_empty() {
        return Err("empty response".to_owned());
    }
    Ok(output.stdout)
}

/// What syncing `content` into a destination would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SyncPlan {
    New,
    /// `backup` is where the current content is preserved; `None` when the
    /// destination still holds exactly what the last sync wrote, i.e. there
    /// is no local edit to preserve.
    Changed {
        backup: Option<PathBuf>,
    },
    Unchanged,
}

impl SyncPlan {
    fn dry_run_detail(&self, dest: &Path) -> String {
        match self {
            SyncPlan::New => format!("would create {}", dest.display()),
            SyncPlan::Changed {
                backup: Some(backup),
            } => format!(
                "would update {} (backup to {})",
                dest.display(),
                backup.display()
            ),
            SyncPlan::Changed { backup: None } => format!("would update {}", dest.display()),
            SyncPlan::Unchanged => format!("unchanged {}", dest.display()),
        }
    }
}

/// What syncing actually did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SyncOutcome {
    Created,
    Updated { backup: Option<PathBuf> },
    Unchanged,
}

impl SyncOutcome {
    fn detail(&self, dest: &Path) -> String {
        match self {
            SyncOutcome::Created => format!("created {}", dest.display()),
            SyncOutcome::Updated {
                backup: Some(backup),
            } => format!(
                "updated {}, backed up to {}",
                dest.display(),
                backup.display()
            ),
            SyncOutcome::Updated { backup: None } => format!("updated {}", dest.display()),
            SyncOutcome::Unchanged => format!("unchanged {}", dest.display()),
        }
    }
}

/// `<file>.bak` next to `dest`.
pub(crate) fn backup_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    dest.with_file_name(name)
}

/// Where the hash of the content last synced to `target` is recorded.
fn sync_record(target: &Path, state_dir: &Path) -> PathBuf {
    state_dir.join(sha256_hex(target.as_os_str().as_encoded_bytes()))
}

/// Whether `existing` is exactly what the last sync wrote to `target`.
fn matches_last_sync(target: &Path, existing: &[u8], state_dir: &Path) -> bool {
    fs::read_to_string(sync_record(target, state_dir))
        .is_ok_and(|recorded| recorded.trim() == sha256_hex(existing))
}

/// Whether `path` is a regular file (not a symlink) holding exactly `bytes`.
fn holds(path: &Path, bytes: &[u8]) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        && fs::read(path).is_ok_and(|held| held == bytes)
}

/// Where the current, unrecognised content of `target` is backed up.
/// Normally `<file>.bak`, replacing an older backup. Without a sync record
/// (never synced, or the record was lost) manul cannot tell whether that
/// older backup holds a local edit, so it is kept and the first free
/// `<file>.bak.N` is used instead, unless `.bak` already holds `existing`.
fn backup_destination(target: &Path, existing: &[u8], state_dir: &Path) -> PathBuf {
    let backup = backup_path(target);
    if sync_record(target, state_dir).is_file()
        || fs::symlink_metadata(&backup).is_err()
        || holds(&backup, existing)
    {
        return backup;
    }
    let mut prefix = backup.file_name().unwrap_or_default().to_os_string();
    prefix.push(".");
    (1u32..)
        .map(|n| {
            let mut name = prefix.clone();
            name.push(n.to_string());
            backup.with_file_name(name)
        })
        .find(|candidate| fs::symlink_metadata(candidate).is_err() || holds(candidate, existing))
        .expect("a free numbered backup name")
}

/// Compares `content` with the current destination without writing.
/// `state_dir` holds the hashes of previously synced content.
pub(crate) fn plan_sync(dest: &Path, content: &[u8], state_dir: &Path) -> io::Result<SyncPlan> {
    let target = resolve_write_target(dest)?;
    match fs::read(&target) {
        Ok(existing) if existing == content => Ok(SyncPlan::Unchanged),
        Ok(existing) => Ok(SyncPlan::Changed {
            backup: (!matches_last_sync(&target, &existing, state_dir))
                .then(|| backup_destination(&target, &existing, state_dir)),
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(SyncPlan::New),
        Err(e) => Err(e),
    }
}

/// Writes `content` to `dest` atomically (see `write_atomic`); a symlinked
/// destination is followed so the link itself is preserved. An identical
/// destination is left alone. A differing one is first backed up (see
/// `backup_destination`) unless it still matches what the last sync wrote,
/// so a local edit stays in the backup across later upstream changes.
///
/// The file is synced even when recording its hash fails; that error is
/// returned alongside the outcome so the caller can warn about it.
pub(crate) fn sync_file(
    dest: &Path,
    content: &[u8],
    state_dir: &Path,
) -> io::Result<(SyncOutcome, Option<io::Error>)> {
    let target = resolve_write_target(dest)?;
    let outcome = match plan_sync(&target, content, state_dir)? {
        SyncPlan::Unchanged => SyncOutcome::Unchanged,
        SyncPlan::New => {
            write_atomic(&target, content)?;
            SyncOutcome::Created
        }
        SyncPlan::Changed { backup: None } => {
            write_atomic(&target, content)?;
            SyncOutcome::Updated { backup: None }
        }
        SyncPlan::Changed {
            backup: Some(backup),
        } => {
            if !holds(&backup, &fs::read(&target)?) {
                // Replace, never write through, a previous backup (which
                // could be a symlink pointing elsewhere).
                match fs::remove_file(&backup) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
                fs::copy(&target, &backup)?;
            }
            write_atomic(&target, content)?;
            SyncOutcome::Updated {
                backup: Some(backup),
            }
        }
    };
    let record_error = fs::create_dir_all(state_dir)
        .and_then(|()| fs::write(sync_record(&target, state_dir), sha256_hex(content)))
        .err();
    Ok((outcome, record_error))
}

/// A synced agent file whose name is no longer configured.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct OrphanedAgent {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    /// False while the file still holds exactly what manul last synced.
    pub(crate) edited: bool,
}

/// `<name>.md` files in `agents_dir` that manul synced (their hash is
/// recorded in `state_dir`) but whose name is not in `configured`, sorted by
/// name. Files manul never wrote are not reported.
pub(crate) fn orphaned_agents(
    agents_dir: &Path,
    configured: &[String],
    state_dir: &Path,
) -> io::Result<Vec<OrphanedAgent>> {
    let entries = match fs::read_dir(agents_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".md"))
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        if configured.iter().any(|c| c == name) {
            continue;
        }
        let Ok(target) = resolve_write_target(&path) else {
            continue;
        };
        if !target.is_file() || !sync_record(&target, state_dir).is_file() {
            continue;
        }
        let existing = fs::read(&target)?;
        out.push(OrphanedAgent {
            name: name.to_owned(),
            edited: !matches_last_sync(&target, &existing, state_dir),
            path,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// `manul agents prune`: deletes orphaned agent files manul created that are
/// unmodified since the last sync. Edited files and symlinks are left in
/// place and reported, so no local change is ever lost.
pub(crate) fn prune_agents(
    runner: &mut Runner,
    agents_dir: &Path,
    configured: &[String],
    state_dir: &Path,
) {
    let candidates = orphaned_agents(agents_dir, configured, state_dir)
        .map(|orphans| {
            orphans
                .into_iter()
                .map(|orphan| {
                    let path = &orphan.path;
                    let keep =
                        if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
                            Some(format!("{} is a symlink; left in place", path.display()))
                        } else if orphan.edited {
                            Some(format!(
                                "{} edited since the last sync; left in place",
                                path.display()
                            ))
                        } else {
                            None
                        };
                    PruneCandidate {
                        label: format!("agent {}", orphan.name),
                        record: sync_record(path, state_dir),
                        keep,
                        path: orphan.path,
                    }
                })
                .collect()
        })
        .map_err(|e| format!("{}: {e}", agents_dir.display()));
    prune(runner, "agents", candidates, |path| fs::remove_file(path));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        (dir, state)
    }

    #[test]
    fn creates_missing_file_and_parent_dirs() {
        let (dir, state) = fixture();
        let dest = dir.path().join("agents/reviewer.md");
        assert_eq!(plan_sync(&dest, b"new", &state).unwrap(), SyncPlan::New);
        assert_eq!(
            sync_file(&dest, b"new", &state).unwrap().0,
            SyncOutcome::Created
        );
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        assert!(!backup_path(&dest).exists());
    }

    #[test]
    fn identical_content_is_not_rewritten() {
        let (dir, state) = fixture();
        let dest = dir.path().join("CLAUDE.md");
        fs::write(&dest, b"same").unwrap();
        let before = fs::metadata(&dest).unwrap().modified().unwrap();
        assert_eq!(
            plan_sync(&dest, b"same", &state).unwrap(),
            SyncPlan::Unchanged
        );
        assert_eq!(
            sync_file(&dest, b"same", &state).unwrap().0,
            SyncOutcome::Unchanged
        );
        assert_eq!(fs::metadata(&dest).unwrap().modified().unwrap(), before);
        assert!(!backup_path(&dest).exists());
    }

    #[test]
    fn unknown_content_is_backed_up_replacing_old_backup() {
        let (dir, state) = fixture();
        let dest = dir.path().join("CLAUDE.md");
        let bak = dir.path().join("CLAUDE.md.bak");
        sync_file(&dest, b"u0", &state).unwrap();
        fs::write(&dest, b"local edit").unwrap();
        fs::write(&bak, b"stale backup").unwrap();
        assert_eq!(
            plan_sync(&dest, b"upstream", &state).unwrap(),
            SyncPlan::Changed {
                backup: Some(bak.clone())
            }
        );
        assert_eq!(
            sync_file(&dest, b"upstream", &state).unwrap().0,
            SyncOutcome::Updated {
                backup: Some(bak.clone())
            }
        );
        assert_eq!(fs::read(&dest).unwrap(), b"upstream");
        assert_eq!(fs::read(&bak).unwrap(), b"local edit");
    }

    #[test]
    fn missing_record_keeps_existing_backup() {
        // GitHub issue #264: with the record lost, the previous upstream
        // version replaced the backup holding the real local edit.
        let (dir, state) = fixture();
        let dest = dir.path().join("CLAUDE.md");
        let bak = backup_path(&dest);
        let bak1 = dir.path().join("CLAUDE.md.bak.1");
        sync_file(&dest, b"u0", &state).unwrap();
        fs::write(&dest, b"local edit").unwrap();
        sync_file(&dest, b"u1", &state).unwrap();
        fs::remove_dir_all(&state).unwrap();
        assert_eq!(
            plan_sync(&dest, b"u2", &state).unwrap(),
            SyncPlan::Changed {
                backup: Some(bak1.clone())
            }
        );
        assert_eq!(
            sync_file(&dest, b"u2", &state).unwrap().0,
            SyncOutcome::Updated {
                backup: Some(bak1.clone())
            }
        );
        assert_eq!(fs::read(&bak).unwrap(), b"local edit");
        assert_eq!(fs::read(&bak1).unwrap(), b"u1");
        assert_eq!(fs::read(&dest).unwrap(), b"u2");

        // Content already held by a backup is not copied again.
        fs::remove_dir_all(&state).unwrap();
        fs::write(&dest, b"u1").unwrap();
        assert_eq!(
            sync_file(&dest, b"u3", &state).unwrap().0,
            SyncOutcome::Updated {
                backup: Some(bak1.clone())
            }
        );
        assert!(!dir.path().join("CLAUDE.md.bak.2").exists());
    }

    #[test]
    fn failed_record_write_is_reported() {
        let (dir, _) = fixture();
        let dest = dir.path().join("a.md");
        let state = dir.path().join("not-a-dir");
        fs::write(&state, b"file").unwrap();
        let (outcome, record_error) = sync_file(&dest, b"new", &state).unwrap();
        assert_eq!(outcome, SyncOutcome::Created);
        assert!(record_error.is_some());
        assert_eq!(fs::read(&dest).unwrap(), b"new");
    }

    #[test]
    fn local_edit_survives_repeated_upstream_changes() {
        // GitHub issue #175: the second upstream change used to overwrite
        // the backup of the local edit with the first upstream version.
        let (dir, state) = fixture();
        let dest = dir.path().join("CLAUDE.md");
        let bak = backup_path(&dest);
        sync_file(&dest, b"u0", &state).unwrap();
        fs::write(&dest, b"local edit").unwrap();
        assert!(matches!(
            sync_file(&dest, b"u1", &state).unwrap().0,
            SyncOutcome::Updated { backup: Some(_) }
        ));
        assert_eq!(
            plan_sync(&dest, b"u2", &state).unwrap(),
            SyncPlan::Changed { backup: None }
        );
        assert_eq!(
            sync_file(&dest, b"u2", &state).unwrap().0,
            SyncOutcome::Updated { backup: None }
        );
        assert_eq!(fs::read(&dest).unwrap(), b"u2");
        assert_eq!(fs::read(&bak).unwrap(), b"local edit");
    }

    #[cfg(unix)]
    #[test]
    fn backup_symlink_is_replaced_not_followed() {
        let (dir, state) = fixture();
        let dest = dir.path().join("CLAUDE.md");
        let elsewhere = dir.path().join("elsewhere");
        sync_file(&dest, b"u0", &state).unwrap();
        fs::write(&dest, b"local edit").unwrap();
        fs::write(&elsewhere, b"untouched").unwrap();
        std::os::unix::fs::symlink(&elsewhere, backup_path(&dest)).unwrap();
        sync_file(&dest, b"upstream", &state).unwrap();
        assert_eq!(fs::read(&elsewhere).unwrap(), b"untouched");
        assert!(
            !fs::symlink_metadata(backup_path(&dest))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(backup_path(&dest)).unwrap(), b"local edit");
    }

    #[test]
    fn write_leaves_no_temp_files_behind() {
        let (dir, state) = fixture();
        let dest = dir.path().join("a.md");
        fs::write(&dest, b"old").unwrap();
        sync_file(&dest, b"new", &state).unwrap();
        let mut names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["a.md", "a.md.bak", "state"]);
    }

    #[test]
    fn plan_does_not_write() {
        let (dir, state) = fixture();
        let dest = dir.path().join("a.md");
        fs::write(&dest, b"old").unwrap();
        assert_eq!(
            plan_sync(&dest, b"new", &state).unwrap(),
            SyncPlan::Changed {
                backup: Some(backup_path(&dest))
            }
        );
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert!(!backup_path(&dest).exists());
        assert!(!state.exists());
    }

    #[test]
    fn unreadable_destination_is_an_error_and_untouched() {
        let (dir, state) = fixture();
        let dest = dir.path().join("a.md");
        fs::create_dir(&dest).unwrap();
        assert!(sync_file(&dest, b"new", &state).is_err());
        assert!(dest.is_dir());
        assert!(!backup_path(&dest).exists());
    }

    #[cfg(unix)]
    #[test]
    fn preserves_permissions_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, state) = fixture();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, b"old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        sync_file(&link, b"new", &state).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&real).unwrap(), b"new");
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let fresh = dir.path().join("fresh.md");
        sync_file(&fresh, b"x", &state).unwrap();
        assert_eq!(
            fs::metadata(&fresh).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    /// Syncs one agent file per name into `agents`.
    fn synced_agents(agents: &Path, state: &Path, names: &[&str]) {
        for name in names {
            sync_file(
                &agents.join(format!("{name}.md")),
                format!("agent {name}").as_bytes(),
                state,
            )
            .unwrap();
        }
    }

    #[test]
    fn reports_only_synced_agents_missing_from_config() {
        let (dir, state) = fixture();
        let agents = dir.path().join("agents");
        synced_agents(&agents, &state, &["kept", "dropped", "edited"]);
        fs::write(agents.join("edited.md"), b"local edit").unwrap();
        fs::write(agents.join("mine.md"), b"never synced").unwrap();
        fs::write(agents.join("dropped.md.bak"), b"backup").unwrap();
        let orphans = orphaned_agents(&agents, &["kept".into()], &state).unwrap();
        assert_eq!(
            orphans,
            vec![
                OrphanedAgent {
                    name: "dropped".into(),
                    path: agents.join("dropped.md"),
                    edited: false,
                },
                OrphanedAgent {
                    name: "edited".into(),
                    path: agents.join("edited.md"),
                    edited: true,
                },
            ]
        );
        assert!(
            orphaned_agents(&dir.path().join("none"), &[], &state)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn prune_removes_only_unmodified_orphans_and_respects_dry_run() {
        let (dir, state) = fixture();
        let agents = dir.path().join("agents");
        synced_agents(&agents, &state, &["kept", "dropped", "edited"]);
        fs::write(agents.join("edited.md"), b"local edit").unwrap();
        fs::write(agents.join("mine.md"), b"never synced").unwrap();
        let configured = ["kept".to_owned()];

        let mut runner = Runner::new(true);
        prune_agents(&mut runner, &agents, &configured, &state);
        assert!(!runner.failed);
        assert!(agents.join("dropped.md").is_file());
        assert_eq!(
            runner.results.iter().map(|r| r.kind).collect::<Vec<_>>(),
            [ResultKind::DryRun, ResultKind::Skipped]
        );

        let mut runner = Runner::new(false);
        prune_agents(&mut runner, &agents, &configured, &state);
        assert!(!runner.failed);
        assert!(!agents.join("dropped.md").exists());
        assert!(!sync_record(&agents.join("dropped.md"), &state).exists());
        assert_eq!(fs::read(agents.join("edited.md")).unwrap(), b"local edit");
        assert!(agents.join("kept.md").is_file());
        assert!(agents.join("mine.md").is_file());
        assert!(
            runner.results[1]
                .detail
                .contains("edited since the last sync")
        );

        let mut runner = Runner::new(false);
        prune_agents(
            &mut runner,
            &agents,
            &["kept".into(), "edited".into()],
            &state,
        );
        assert_eq!(runner.results[0].detail, "no orphaned agents");
    }

    #[cfg(unix)]
    #[test]
    fn prune_leaves_symlinked_orphans_and_their_targets_in_place() {
        let (dir, state) = fixture();
        let agents = dir.path().join("agents");
        let dotfiles = dir.path().join("dotfiles");
        fs::create_dir_all(&agents).unwrap();
        fs::create_dir_all(&dotfiles).unwrap();
        // The record is keyed by the canonical target the symlink resolves to.
        let target = fs::canonicalize(&dotfiles).unwrap().join("linked.md");
        sync_file(&target, b"agent linked", &state).unwrap();
        let link = agents.join("linked.md");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        std::os::unix::fs::symlink(dotfiles.join("missing.md"), agents.join("dangling.md"))
            .unwrap();

        let orphans = orphaned_agents(&agents, &[], &state).unwrap();
        assert_eq!(orphans.len(), 1);
        assert_eq!(orphans[0].name, "linked");
        assert!(!orphans[0].edited);

        let mut runner = Runner::new(false);
        prune_agents(&mut runner, &agents, &[], &state);
        assert!(!runner.failed);
        assert_eq!(runner.results.len(), 1);
        assert_eq!(runner.results[0].kind, ResultKind::Skipped);
        assert!(runner.results[0].detail.contains("is a symlink"));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read(dotfiles.join("linked.md")).unwrap(),
            b"agent linked"
        );
        assert!(
            fs::symlink_metadata(agents.join("dangling.md"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn prune_records_a_failure_when_an_orphan_cannot_be_removed() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, state) = fixture();
        let agents = dir.path().join("agents");
        synced_agents(&agents, &state, &["a", "b"]);
        fs::set_permissions(&agents, fs::Permissions::from_mode(0o555)).unwrap();
        // Privileged users (e.g. root in a container) bypass directory
        // permissions; the failure branch is unreachable there.
        if fs::write(agents.join("probe"), b"").is_ok() {
            fs::set_permissions(&agents, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }

        let mut runner = Runner::new(false);
        prune_agents(&mut runner, &agents, &[], &state);
        fs::set_permissions(&agents, fs::Permissions::from_mode(0o755)).unwrap();

        // Each failure is recorded and later orphans are still attempted.
        assert!(runner.failed);
        assert_eq!(runner.results.len(), 2);
        assert!(runner.results.iter().all(|r| r.kind == ResultKind::Failed));
        assert!(agents.join("a.md").is_file() && agents.join("b.md").is_file());
        assert!(sync_record(&agents.join("a.md"), &state).is_file());
    }
}
