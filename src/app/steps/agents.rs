use crate::app::App;
use crate::config::home_dir;
use crate::projects::Registry;
use crate::runner::{ResultKind, RunResult, have};
use crate::{projects, skills};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

impl App {
    pub(crate) fn install_skills(
        &mut self,
        android_only: bool,
        project: Option<(&Path, &projects::ProjectConfig)>,
    ) {
        if !have("gh") {
            self.runner.skip("skills", "gh CLI not installed");
            return;
        }
        let (selected, extras, targets) = match project {
            Some((_, p)) => (&p.groups, &p.skills, &p.targets),
            None => (
                &self.config.enabled_groups,
                &self.config.extra_skills,
                &self.config.skill_targets,
            ),
        };
        let resolved = skills::resolve(&self.config.groups, selected, extras);
        // An unknown group fails only itself: record it for the summary and
        // keep syncing every skill the known groups and extras resolved to.
        let step = match (project, android_only) {
            (Some((root, _)), _) => format!("project {}", root.display()),
            (None, true) => "android skills".to_owned(),
            (None, false) => "skills".to_owned(),
        };
        for group in &resolved.unknown_groups {
            eprintln!(
                "warning: unknown skill group '{group}' skipped; syncing the remaining groups"
            );
            self.runner.fail(
                format!("{step}: skill group {group}"),
                format!("unknown skill group: {group}"),
            );
        }
        for warning in &resolved.warnings {
            eprintln!("warning: {warning}");
        }
        let base = match project {
            Some((root, _)) => root.to_path_buf(),
            None => match home_dir() {
                Ok(h) => h,
                Err(e) => {
                    self.runner.skip("skills", e);
                    return;
                }
            },
        };
        let cwd = project.map(|(root, _)| root);
        let (targets, warnings) = skills::skill_targets(targets, &base);
        for warning in &warnings {
            eprintln!("warning: {warning}");
        }
        if android_only {
            if resolved.android.is_empty() {
                self.runner
                    .skip("android skills", "no android skills in enabled groups");
                return;
            }
            for name in &resolved.android {
                self.gh_skill(cwd, "android/skills", name, None, &targets);
            }
            return;
        }
        if project.is_some() && !resolved.android.is_empty() {
            eprintln!(
                "warning: ignoring android skill entries in project config (android skills are global-only): {}",
                resolved.android.join(", ")
            );
        }
        for skill in &resolved.github {
            self.gh_skill(
                cwd,
                &skill.repo,
                &skill.path,
                skill.version.as_deref(),
                &targets,
            );
        }
    }
    fn gh_skill(
        &mut self,
        root: Option<&Path>,
        repo: &str,
        skill_arg: &str,
        version: Option<&str>,
        targets: &[skills::SkillTarget],
    ) {
        let name = skills::skill_name(skill_arg);
        let mut installed_known = false;
        let mut installed_common: Option<&skills::SkillTarget> = None;
        for target in targets {
            if target.dir.join(name).join("SKILL.md").is_file() {
                if target.custom_dir {
                    installed_common = Some(target);
                } else {
                    installed_known = true;
                }
                self.runner.skip_without_summary(
                    format!("gh skill install {name} → {}", target.name),
                    "already installed, will update",
                );
                continue;
            }
            let mut args: Vec<String> = vec![
                "skill".into(),
                "install".into(),
                repo.into(),
                match version {
                    Some(v) => format!("{skill_arg}@{v}"),
                    None => skill_arg.into(),
                },
                "--agent".into(),
                target.agent.clone(),
            ];
            if target.custom_dir {
                args.push("--dir".into());
                args.push(target.dir.display().to_string());
            } else {
                args.push("--scope".into());
                args.push(if root.is_some() { "project" } else { "user" }.into());
            }
            args.push("--force".into());
            let label = format!("gh skill install {name} → {}", target.name);
            match root {
                Some(dir) => {
                    self.runner.command_at(label, dir, "gh", args);
                }
                None => {
                    self.runner.command(label, "gh", args);
                }
            }
        }
        if !installed_known && installed_common.is_none() {
            return;
        }
        if version.is_some() {
            self.runner
                .skip_without_summary(format!("gh skill update {name}"), "pinned version");
            return;
        }
        let mut run_update = |label: String, args: Vec<String>| match root {
            Some(root) => self.runner.command_at(label, root, "gh", args),
            None => self.runner.command(label, "gh", args),
        };
        if installed_known {
            run_update(
                format!("gh skill update {name}"),
                vec!["skill".into(), "update".into(), name.into(), "--all".into()],
            );
        }
        if let Some(common) = installed_common {
            run_update(
                format!("gh skill update {name} → {}", common.name),
                vec![
                    "skill".into(),
                    "update".into(),
                    name.into(),
                    "--dir".into(),
                    common.dir.display().to_string(),
                    "--all".into(),
                ],
            );
        }
    }
    pub(crate) fn refresh_projects(&mut self) {
        let entries = match Registry::new(&self.config).entries() {
            Ok(entries) => entries,
            Err(e) => {
                self.runner.skip("project skills", e);
                return;
            }
        };
        let entries: Vec<_> = entries.into_iter().filter(|p| p.is_dir()).collect();
        if entries.is_empty() {
            self.runner.skip(
                "project skills",
                "no registered projects (see 'project add')",
            );
            return;
        }
        for root in entries {
            match projects::load(&root) {
                Ok(p) => self.install_skills(false, Some((&root, &p))),
                Err(e) => self.runner.fail(format!("project {}", root.display()), e),
            }
        }
    }
    pub(crate) fn sync_agents(&mut self) {
        if !have("gh") {
            self.runner.skip("custom agents", "gh not installed");
            return;
        }
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("custom agents", e);
                return;
            }
        };
        for name in self.config.agents.clone() {
            let api = format!(
                "repos/{}/contents/{}/{}.agent.md",
                self.config.source_repo, self.config.agents_path, name
            );
            self.fetch_raw(
                &api,
                &home.join(".claude/agents").join(format!("{name}.md")),
                format!("agent {name}"),
            );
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
                self.runner.skip("global CLAUDE.md", e);
                return;
            }
        };
        let api = format!(
            "repos/{}/contents/{}",
            self.config.source_repo, self.config.claude_md_path
        );
        self.fetch_raw(
            &api,
            &home.join(".claude/CLAUDE.md"),
            "global CLAUDE.md".into(),
        );
    }
    /// Fetches `api` completely before touching `dest`; a failed fetch leaves
    /// the destination untouched. Existing files that differ are backed up to
    /// `<dest>.bak` and replaced atomically. Sync is additive: nothing is
    /// ever deleted. Dry-run fetches (read-only) to report what would change.
    fn fetch_raw(&mut self, api: &str, dest: &Path, label: String) {
        let output = Command::new("gh")
            .args(["api", api, "-H", "Accept: application/vnd.github.raw+json"])
            .output();
        let content = match output {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => o.stdout,
            Ok(o) if o.status.success() => {
                self.runner.fail(label, "empty response");
                return;
            }
            Ok(o) => {
                self.runner
                    .fail(label, String::from_utf8_lossy(&o.stderr).trim().to_owned());
                return;
            }
            Err(e) => {
                self.runner.fail(label, e.to_string());
                return;
            }
        };
        let result = if self.runner.dry_run {
            plan_sync(dest, &content).map(|plan| (ResultKind::DryRun, plan.dry_run_detail(dest)))
        } else {
            sync_file(dest, &content).map(|outcome| (ResultKind::Ok, outcome.detail(dest)))
        };
        match result {
            Ok((kind, detail)) => {
                let mark = if kind == ResultKind::DryRun {
                    "[dry-run]"
                } else {
                    "✓"
                };
                println!("{mark} {label} — {detail}");
                self.runner.results.push(RunResult {
                    kind,
                    label,
                    detail,
                });
            }
            Err(e) => self.runner.fail(label, format!("{}: {e}", dest.display())),
        }
    }
}

/// What syncing `content` into a destination would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncPlan {
    New,
    Changed,
    Unchanged,
}

impl SyncPlan {
    fn dry_run_detail(self, dest: &Path) -> String {
        match self {
            SyncPlan::New => format!("would create {}", dest.display()),
            SyncPlan::Changed => format!(
                "would update {} (backup to {})",
                dest.display(),
                backup_path(dest).display()
            ),
            SyncPlan::Unchanged => format!("unchanged {}", dest.display()),
        }
    }
}

/// What syncing actually did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SyncOutcome {
    Created,
    Updated { backup: PathBuf },
    Unchanged,
}

impl SyncOutcome {
    fn detail(&self, dest: &Path) -> String {
        match self {
            SyncOutcome::Created => format!("created {}", dest.display()),
            SyncOutcome::Updated { backup } => format!(
                "updated {}, backed up to {}",
                dest.display(),
                backup.display()
            ),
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

/// Compares `content` with the current destination without writing.
pub(crate) fn plan_sync(dest: &Path, content: &[u8]) -> io::Result<SyncPlan> {
    match fs::read(dest) {
        Ok(existing) if existing == content => Ok(SyncPlan::Unchanged),
        Ok(_) => Ok(SyncPlan::Changed),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(SyncPlan::New),
        Err(e) => Err(e),
    }
}

/// Writes `content` to `dest` atomically (temp file in the same directory,
/// then rename). An identical destination is left alone; a differing one is
/// first copied to `<dest>.bak`, replacing any previous backup. A symlinked
/// destination is followed so the link itself is preserved.
pub(crate) fn sync_file(dest: &Path, content: &[u8]) -> io::Result<SyncOutcome> {
    let target = match fs::symlink_metadata(dest) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(dest)?,
        _ => dest.to_path_buf(),
    };
    let plan = plan_sync(&target, content)?;
    if plan == SyncPlan::Unchanged {
        return Ok(SyncOutcome::Unchanged);
    }
    let parent = match target.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&parent)?;
    let backup = if plan == SyncPlan::Changed {
        let backup = backup_path(&target);
        fs::copy(&target, &backup)?;
        Some(backup)
    } else {
        None
    };
    let mut temp = tempfile::Builder::new()
        .prefix(".manul-sync-")
        .tempfile_in(&parent)?;
    temp.write_all(content)?;
    temp.as_file().sync_all()?;
    let permissions = match plan {
        SyncPlan::Changed => fs::metadata(&target)?.permissions(),
        _ => default_permissions(temp.as_file())?,
    };
    temp.as_file().set_permissions(permissions)?;
    temp.persist(&target).map_err(|e| e.error)?;
    Ok(match backup {
        Some(backup) => SyncOutcome::Updated { backup },
        None => SyncOutcome::Created,
    })
}

#[cfg(unix)]
fn default_permissions(_file: &fs::File) -> io::Result<fs::Permissions> {
    use std::os::unix::fs::PermissionsExt;
    Ok(fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn default_permissions(file: &fs::File) -> io::Result<fs::Permissions> {
    Ok(file.metadata()?.permissions())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_missing_file_and_parent_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("agents/reviewer.md");
        assert_eq!(plan_sync(&dest, b"new").unwrap(), SyncPlan::New);
        assert_eq!(sync_file(&dest, b"new").unwrap(), SyncOutcome::Created);
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        assert!(!backup_path(&dest).exists());
    }

    #[test]
    fn identical_content_is_not_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("CLAUDE.md");
        fs::write(&dest, b"same").unwrap();
        let before = fs::metadata(&dest).unwrap().modified().unwrap();
        assert_eq!(plan_sync(&dest, b"same").unwrap(), SyncPlan::Unchanged);
        assert_eq!(sync_file(&dest, b"same").unwrap(), SyncOutcome::Unchanged);
        assert_eq!(fs::metadata(&dest).unwrap().modified().unwrap(), before);
        assert!(!backup_path(&dest).exists());
    }

    #[test]
    fn changed_content_backs_up_previous_file_replacing_old_backup() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("CLAUDE.md");
        let bak = dir.path().join("CLAUDE.md.bak");
        fs::write(&dest, b"local edit").unwrap();
        fs::write(&bak, b"stale backup").unwrap();
        assert_eq!(plan_sync(&dest, b"upstream").unwrap(), SyncPlan::Changed);
        assert_eq!(
            sync_file(&dest, b"upstream").unwrap(),
            SyncOutcome::Updated {
                backup: bak.clone()
            }
        );
        assert_eq!(fs::read(&dest).unwrap(), b"upstream");
        assert_eq!(fs::read(&bak).unwrap(), b"local edit");
    }

    #[test]
    fn write_leaves_no_temp_files_behind() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.md");
        fs::write(&dest, b"old").unwrap();
        sync_file(&dest, b"new").unwrap();
        let mut names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["a.md", "a.md.bak"]);
    }

    #[test]
    fn plan_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.md");
        fs::write(&dest, b"old").unwrap();
        assert_eq!(plan_sync(&dest, b"new").unwrap(), SyncPlan::Changed);
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert!(!backup_path(&dest).exists());
    }

    #[test]
    fn unreadable_destination_is_an_error_and_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("a.md");
        fs::create_dir(&dest).unwrap();
        assert!(sync_file(&dest, b"new").is_err());
        assert!(dest.is_dir());
        assert!(!backup_path(&dest).exists());
    }

    #[cfg(unix)]
    #[test]
    fn preserves_permissions_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.md");
        let link = dir.path().join("link.md");
        fs::write(&real, b"old").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        sync_file(&link, b"new").unwrap();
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
        sync_file(&fresh, b"x").unwrap();
        assert_eq!(
            fs::metadata(&fresh).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }
}
