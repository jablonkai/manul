use crate::app::App;
use crate::config::home_dir;
use crate::projects::Registry;
use crate::runner::{ResultKind, RunResult, have};
use crate::{projects, skills};
use std::fs;
use std::path::Path;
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
    fn fetch_raw(&mut self, api: &str, dest: &Path, label: String) {
        if self.runner.dry_run {
            self.runner.command(
                label,
                "gh",
                ["api", api, "-H", "Accept: application/vnd.github.raw+json"],
            );
            return;
        }
        let output = Command::new("gh")
            .args(["api", api, "-H", "Accept: application/vnd.github.raw+json"])
            .output();
        match output {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => {
                if let Some(parent) = dest.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                match fs::write(dest, o.stdout) {
                    Ok(()) => self.runner.results.push(RunResult {
                        kind: ResultKind::Ok,
                        label,
                        detail: dest.display().to_string(),
                    }),
                    Err(e) => self.runner.fail(label, e.to_string()),
                }
            }
            Ok(o) => {
                self.runner
                    .fail(label, String::from_utf8_lossy(&o.stderr).trim().to_owned());
            }
            Err(e) => {
                self.runner.fail(label, e.to_string());
            }
        }
    }
}
