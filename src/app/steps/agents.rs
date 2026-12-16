use crate::app::App;
use crate::app::download::{fetch_all, sha256_hex};
use crate::app::paths::{resolve_write_target, write_atomic};
use crate::app::steps::prune::{PruneCandidate, prune};
use crate::app::steps::skill_records;
use crate::config::home_dir;
use crate::projects::Registry;
use crate::runner::{ResultKind, Runner, have};
use crate::{projects, skills};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Written next to a skill's `SKILL.md` after a successful install; holds the
/// installed source (`repo|path`, plus `@ref` when pinned) so a changed
/// repository, path or pin triggers a reinstall.
const PINNED_VERSION_MARKER: &str = ".manul-version";

/// The value recorded in [`PINNED_VERSION_MARKER`] for an install of
/// `skill_arg` from `repo`, pinned to `version` if given.
fn source_marker(repo: &str, skill_arg: &str, version: Option<&str>) -> String {
    match version {
        Some(v) => format!("{repo}|{skill_arg}@{v}"),
        None => format!("{repo}|{skill_arg}"),
    }
}

/// Records `version` in `marker` without ever following a symlink: the
/// skill directory may come from an untrusted project, so an existing marker
/// (possibly a link to some other file) is removed and a fresh file created
/// exclusively in its place.
fn write_pin_marker(marker: &Path, version: &str) -> io::Result<()> {
    match fs::remove_file(marker) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker)?
        .write_all(version.as_bytes())
}

/// Where synced agents live, relative to `$HOME`.
pub(crate) const AGENTS_DIR: &str = ".claude/agents";

/// Directory (inside the manul config dir) holding the hashes of synced files.
pub(crate) const SYNC_STATE_DIR: &str = "synced";

/// Largest pin marker that is read back; a real one holds a short git ref.
const PIN_MARKER_MAX_BYTES: u64 = 1024;

/// The pinned ref recorded for an installed skill, if any. The marker may
/// come from an untrusted project, so a symlink, non-file or oversized marker
/// counts as no recorded pin (and is replaced on reinstall).
fn installed_pin(marker: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(marker).ok()?;
    if !meta.file_type().is_file() || meta.len() > PIN_MARKER_MAX_BYTES {
        return None;
    }
    fs::read_to_string(marker).ok().map(|s| s.trim().to_owned())
}

/// Checks that `path` resolves beneath `root` once every existing component
/// (symlinks included) is resolved. Missing trailing components are fine: gh
/// creates them, and they are fixed names that cannot contain `..`. An error
/// means the path could not be resolved (e.g. a dangling symlink).
fn stays_within(root: &Path, path: &Path) -> io::Result<bool> {
    let root = fs::canonicalize(root)?;
    let mut existing = path;
    loop {
        match fs::symlink_metadata(existing) {
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => match existing.parent() {
                Some(parent) => existing = parent,
                None => return Ok(false),
            },
            Err(e) => return Err(e),
        }
    }
    Ok(fs::canonicalize(existing)?.starts_with(&root))
}

/// Why a project skill path must not be written to, or `None` when it stays
/// inside the project root.
fn escapes_project(root: &Path, path: &Path) -> Option<String> {
    let shown = skills::escape_control(&path.display().to_string());
    match stays_within(root, path) {
        Ok(true) => None,
        Ok(false) => Some(format!("refusing {shown}: it resolves outside the project")),
        Err(e) => Some(format!(
            "refusing {shown}: cannot resolve it inside the project: {e}"
        )),
    }
}

/// The skill argument for `gh skill install`. A path is passed with a
/// `/SKILL.md` suffix: gh then installs exactly that directory instead of
/// discovering skills by name, which only finds the `skills/*/SKILL.md`
/// layout (android/skills, for one, nests skills under category paths).
fn install_arg(skill_arg: &str) -> String {
    if skill_arg.contains('/') {
        format!("{skill_arg}/SKILL.md")
    } else {
        skill_arg.to_owned()
    }
}

/// Whether `gh skill update` can find `skill_arg` again. Unlike install, it
/// gets only the skill's name and rediscovers it in the repository, which
/// matches just `skills/*`, `skills/{scope}/*`, `{prefix}/skills/*`,
/// `{prefix}/skills/{scope}/*`, `*` and `plugins/*/skills/*`. A skill at any
/// other path (android/skills nests them under categories such as
/// `jetpack-compose/adaptive`) is skipped by gh and would never update.
fn gh_update_finds(skill_arg: &str) -> bool {
    let parts: Vec<&str> = skill_arg.split('/').collect();
    matches!(
        parts.as_slice(),
        [_] | ["skills", _]
            | [_, "skills", _]
            | ["skills", _, _]
            | [_, "skills", _, _]
            | ["plugins", _, "skills", _]
    )
}

/// Tree SHA of every directory path in a skill repository.
pub(crate) type RemoteTree = std::collections::HashMap<String, String>;

/// Largest `SKILL.md` read back for its recorded tree SHA.
const SKILL_MD_MAX_BYTES: u64 = 1024 * 1024;

/// Where an installed skill came from, as gh recorded it in the `metadata`
/// map of the `SKILL.md` frontmatter. `gh skill update` downloads from this
/// repository, so it must match the configured one before gh is run.
#[derive(Debug, Default, PartialEq)]
struct SkillOrigin {
    repo: Option<String>,
    path: Option<String>,
    tree_sha: Option<String>,
}

impl SkillOrigin {
    /// The recorded tree SHA, provided the skill was installed from
    /// `skill_arg` of `repo`.
    fn tree_sha_of(self, repo: &str, skill_arg: &str) -> Option<String> {
        self.is_from(repo, skill_arg)
            .then_some(self.tree_sha)?
            .filter(|sha| !sha.is_empty())
    }
    /// Whether the skill was installed from `skill_arg` of `repo` on
    /// github.com. A bare skill name matches the path gh resolved it to.
    fn is_from(&self, repo: &str, skill_arg: &str) -> bool {
        let same_repo = self
            .repo
            .as_deref()
            .and_then(|url| url.strip_prefix("https://github.com/"))
            .is_some_and(|recorded| recorded.eq_ignore_ascii_case(repo));
        let same_path = self.path.as_deref().is_some_and(|path| {
            path == skill_arg || (!skill_arg.contains('/') && skills::skill_name(path) == skill_arg)
        });
        same_repo && same_path
    }
}

/// The origin recorded in an installed `SKILL.md`. The file may come from an
/// untrusted project, so a symlink, non-file or oversized one counts as no
/// record (and the skill is reinstalled).
fn installed_origin(skill_md: &Path) -> Option<SkillOrigin> {
    let meta = fs::symlink_metadata(skill_md).ok()?;
    if !meta.file_type().is_file() || meta.len() > SKILL_MD_MAX_BYTES {
        return None;
    }
    origin_in(&fs::read_to_string(skill_md).ok()?)
}

/// The literal mapping key a frontmatter line starts with, and its value, or
/// `None` when the line is not a key manul can read without a YAML parser
/// (an escaped, explicit, tagged or flow-style key).
fn yaml_key(line: &str) -> Option<(&str, &str)> {
    let first = line.chars().next()?;
    if !(first.is_alphanumeric() || "_\"'".contains(first)) {
        return None;
    }
    let (key, value) = line.split_once(':')?;
    let key = key.trim_end().trim_matches(['"', '\'']);
    (!key.contains('\\')).then_some((key, value.trim()))
}

/// `value` without the matching quotes around it, if any.
fn unquote(value: &str) -> &str {
    ['"', '\'']
        .iter()
        .find_map(|&quote| value.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(value)
}

/// Reads the `github-*` fields from the block gh writes. This is not a YAML
/// parser: whatever could make gh's parser see another value than this one
/// (a repeated key, a key hidden by quoting or flow style, or text that only
/// looks like the `metadata` map) yields `None`, i.e. an unknown origin. So
/// does frontmatter without a closing `---`, which gh ignores too.
fn origin_in(skill_md: &str) -> Option<SkillOrigin> {
    let mut lines = skill_md.lines();
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut origin = SkillOrigin::default();
    let (mut seen_metadata, mut in_metadata) = (false, false);
    let mut key_indent = None;
    let mut closed = false;
    for line in lines {
        if line.trim_end() == "---" {
            closed = true;
            break;
        }
        // Line breaks to YAML, but not to `lines`.
        if line.contains(['\r', '\u{85}', '\u{2028}', '\u{2029}']) {
            return None;
        }
        let content = line.trim_start_matches(' ');
        let indent = line.len() - content.len();
        if content.is_empty() {
            continue;
        }
        let not_a_key = content.starts_with('#') || content == "-" || content.starts_with("- ");
        if indent == 0 {
            if not_a_key {
                continue;
            }
            let (key, value) = yaml_key(content)?;
            in_metadata = key == "metadata";
            if in_metadata && (std::mem::replace(&mut seen_metadata, true) || !value.is_empty()) {
                return None;
            }
            continue;
        }
        if !in_metadata {
            continue;
        }
        let key_indent = *key_indent.get_or_insert(indent);
        if indent > key_indent || (indent == key_indent && not_a_key) {
            continue;
        }
        if indent < key_indent {
            return None;
        }
        let (key, value) = yaml_key(content)?;
        let field = match key {
            "github-repo" => &mut origin.repo,
            "github-path" => &mut origin.path,
            "github-tree-sha" => &mut origin.tree_sha,
            _ => continue,
        };
        if field.replace(unquote(value).to_owned()).is_some() {
            return None;
        }
    }
    closed.then_some(origin)
}

/// Parses `gh api repos/{repo}/git/trees/{ref}?recursive=1` output into the
/// tree SHA of each directory. A truncated listing is incomplete: `None`.
fn parse_remote_tree(json: &[u8]) -> Option<RemoteTree> {
    let value: serde_json::Value = serde_json::from_slice(json).ok()?;
    if value.get("truncated").and_then(|t| t.as_bool()) == Some(true) {
        return None;
    }
    Some(
        value
            .get("tree")?
            .as_array()?
            .iter()
            .filter(|e| e.get("type").and_then(|t| t.as_str()) == Some("tree"))
            .filter_map(|e| {
                Some((
                    e.get("path")?.as_str()?.to_owned(),
                    e.get("sha")?.as_str()?.to_owned(),
                ))
            })
            .collect(),
    )
}

/// Runs a read-only `gh api` query; `None` when it fails.
fn gh_api(path: &str, jq: Option<&str>) -> Option<Vec<u8>> {
    let mut cmd = Command::new("gh");
    cmd.args(["api", path]);
    if let Some(jq) = jq {
        cmd.args(["--jq", jq]);
    }
    let out = cmd.output().ok()?;
    out.status.success().then_some(out.stdout)
}

/// Whether a release tag can be put into an API path as is. The tag is chosen
/// by the skill repository: it must not start a query or fragment, hold an
/// escape or a `gh api` placeholder (`{owner}`), or walk up the path.
fn valid_tag(tag: &str) -> bool {
    !tag.contains(|c: char| "?#%{}".contains(c) || c.is_whitespace() || c.is_control())
        && tag.split('/').all(|segment| !matches!(segment, "." | ".."))
}

/// The directory tree of `repo` at the ref `gh skill install` picks: the
/// latest release, or the default branch when the repository has none. `None`
/// (unknown) when the query fails or the release tag is not a [`valid_tag`].
fn fetch_remote_tree(repo: &str) -> Option<RemoteTree> {
    let tag = gh_api(&format!("repos/{repo}/releases/latest"), Some(".tag_name"))
        .map(|t| String::from_utf8_lossy(&t).trim().to_owned())
        .filter(|t| !t.is_empty());
    if tag.as_deref().is_some_and(|tag| !valid_tag(tag)) {
        return None;
    }
    let reference = match &tag {
        Some(tag) => format!("refs/tags/{tag}"),
        None => "HEAD".to_owned(),
    };
    parse_remote_tree(&gh_api(
        &format!("repos/{repo}/git/trees/{reference}?recursive=1"),
        None,
    )?)
}

/// The unpinned skills already installed in one target's skills directory,
/// due for one `gh skill update --dir <dir>`.
#[derive(Debug, PartialEq)]
struct UpdateBatch {
    agent: String,
    dir: PathBuf,
    names: Vec<String>,
}

/// Queues `name`, installed in the skills directory `dir` of `agent`, in the
/// batch of that directory.
fn queue_update(updates: &mut Vec<UpdateBatch>, agent: &str, dir: &Path, name: &str) {
    match updates.iter_mut().find(|u| u.dir == dir) {
        Some(batch) if batch.names.iter().any(|n| n == name) => {}
        Some(batch) => batch.names.push(name.to_owned()),
        None => updates.push(UpdateBatch {
            agent: agent.to_owned(),
            dir: dir.to_owned(),
            names: vec![name.to_owned()],
        }),
    }
}

/// Content hash of each named skill in `dir` (`None` when one cannot be read,
/// e.g. it does not exist).
type Snapshot = Vec<Option<String>>;

fn snapshot(dir: &Path, names: &[String]) -> Snapshot {
    names
        .iter()
        .map(|name| skill_records::tree_hash(&dir.join(name)).ok())
        .collect()
}

/// The `names` whose content differs between two snapshots of them.
fn changed_names<'a>(names: &'a [String], before: &Snapshot, after: &Snapshot) -> Vec<&'a str> {
    names
        .iter()
        .zip(after)
        .zip(before)
        .filter(|((_, after), before)| after != before)
        .map(|((name, _), _)| name.as_str())
        .collect()
}

/// Why `gh skill update` cannot update the skill directory `skill_dir`: gh
/// skips symlinked ones, and fails when no other requested skill is left.
/// The flag tells whether another target holds the directory it links to, so
/// that the skill is kept current there.
fn linked_skill_dir(
    skill_dir: &Path,
    name: &str,
    targets: &[skills::SkillTarget],
) -> Option<(String, bool)> {
    let is_link = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
    if !is_link(skill_dir) {
        return None;
    }
    let real = fs::canonicalize(skill_dir).ok()?;
    let covered = targets
        .iter()
        .filter_map(|t| t.dir.as_ref())
        .map(|dir| dir.join(name))
        .any(|other| !is_link(&other) && fs::canonicalize(&other).is_ok_and(|o| o == real));
    Some((
        format!(
            "{} is a symlink; gh does not update through it",
            skills::escape_control(&skill_dir.display().to_string())
        ),
        covered,
    ))
}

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
        let mut resolved = if project.is_some() {
            skills::resolve_project(&self.config.groups, selected, extras)
        } else {
            skills::resolve(&self.config.groups, selected, extras)
        };
        // `skills` and `android-skills` resolve the same global config:
        // report its problems with whichever of them runs first, only once.
        if project.is_none() && std::mem::replace(&mut self.global_skill_issues_reported, true) {
            resolved.unknown_groups.clear();
            resolved.conflicts.clear();
            resolved.warnings.clear();
        }
        // An unknown group fails only itself: record it for the summary and
        // keep syncing every skill the known groups and extras resolved to.
        let step = match (project, android_only) {
            (Some((root, _)), _) => format!(
                "project {}",
                skills::escape_control(&root.display().to_string())
            ),
            (None, true) => "android skills".to_owned(),
            (None, false) => "skills".to_owned(),
        };
        for group in &resolved.unknown_groups {
            let group = skills::escape_control(group);
            eprintln!(
                "warning: unknown skill group '{group}' skipped; syncing the remaining groups"
            );
            self.runner.fail(
                format!("{step}: skill group {group}"),
                format!("unknown skill group: {group}"),
            );
        }
        for conflict in &resolved.conflicts {
            self.runner
                .fail(format!("{step}: skill entries"), conflict.clone());
        }
        // Malformed entries (only reachable from an untrusted `.manul.conf`;
        // config.toml rejects them at load) are skipped but fail the step.
        for warning in &resolved.warnings {
            self.runner
                .fail(format!("{step}: skill entries"), warning.clone());
        }
        let base = match project {
            Some((root, _)) => root.to_path_buf(),
            None => match home_dir() {
                Ok(h) => h,
                Err(e) => {
                    self.runner.fail(step, e);
                    return;
                }
            },
        };
        let cwd = project.map(|(root, _)| root);
        let (mut targets, warnings) = skills::skill_targets(targets, &base, project.is_some());
        for warning in &warnings {
            self.runner
                .fail(format!("{step}: skill targets"), warning.clone());
        }
        // A project may commit its skills directory as a symlink leaving the
        // project (e.g. to the user's global skills); never install through it.
        if let Some(root) = cwd {
            targets.retain(|target| {
                match target
                    .dir
                    .as_ref()
                    .and_then(|dir| escapes_project(root, dir))
                {
                    None => true,
                    Some(reason) => {
                        self.runner
                            .fail(format!("{step}: skills → {}", target.agent), reason);
                        false
                    }
                }
            });
        }
        if android_only {
            if resolved.android.is_empty() {
                self.runner
                    .skip("android skills", "no android skills in enabled groups");
                return;
            }
            let mut updates = Vec::new();
            for name in &resolved.android {
                self.gh_skill(
                    cwd,
                    skills::ANDROID_REPO,
                    name,
                    None,
                    &targets,
                    &mut updates,
                );
            }
            self.update_skills(&base, cwd.is_none(), updates);
            return;
        }
        if project.is_some() && !resolved.android.is_empty() {
            eprintln!(
                "warning: ignoring android skill entries in project config (android skills are global-only): {}",
                resolved.android.join(", ")
            );
        }
        let mut updates = Vec::new();
        for skill in &resolved.github {
            self.gh_skill(
                cwd,
                &skill.repo,
                &skill.path,
                skill.version.as_deref(),
                &targets,
                &mut updates,
            );
        }
        self.update_skills(&base, cwd.is_none(), updates);
        if project.is_none() {
            self.report_orphaned_skills(&base);
        }
    }
    /// Installs one skill for every target that lacks it (or holds another
    /// source or pin). Unpinned copies already installed are queued in
    /// `updates`, which the caller runs once per skills directory.
    fn gh_skill(
        &mut self,
        root: Option<&Path>,
        repo: &str,
        skill_arg: &str,
        version: Option<&str>,
        targets: &[skills::SkillTarget],
        updates: &mut Vec<UpdateBatch>,
    ) {
        let name = skills::skill_name(skill_arg);
        let source = source_marker(repo, skill_arg, version);
        for target in targets {
            let label = format!("gh skill install {name} → {}", target.agent);
            let skill_dir = target.dir.as_ref().map(|dir| dir.join(name));
            if let Some(skill_dir) = &skill_dir {
                if let Some(reason) = root.and_then(|root| escapes_project(root, skill_dir)) {
                    self.runner.fail(label, reason);
                    continue;
                }
                let skill_md = skill_dir.join("SKILL.md");
                let md_type = fs::symlink_metadata(&skill_md).map(|m| m.file_type());
                // gh writes through a symlinked SKILL.md, wherever it leads.
                if md_type.as_ref().is_ok_and(|t| t.is_symlink()) {
                    let shown = skills::escape_control(&skill_md.display().to_string());
                    if root.is_some() {
                        self.runner
                            .fail(label, format!("refusing {shown}: it is a symlink"));
                    } else {
                        self.runner
                            .skip(label, format!("{shown} is a symlink; left in place"));
                    }
                    continue;
                }
                if md_type.is_ok_and(|t| t.is_file()) {
                    let recorded = installed_pin(&skill_dir.join(PINNED_VERSION_MARKER));
                    match version {
                        Some(wanted) if recorded.as_deref() == Some(source.as_str()) => {
                            self.runner.skip_without_summary(
                                label,
                                format!("pinned version {wanted} already installed"),
                            );
                            continue;
                        }
                        // A different or unrecorded pinned source: reinstall below.
                        Some(_) => {}
                        // Installed from another repository or path (or pinned
                        // before): reinstall below from the configured source.
                        None if recorded.as_ref().is_some_and(|r| *r != source) => {}
                        // gh cannot rediscover this path to update it: reinstall
                        // only when the upstream directory changed.
                        None if !gh_update_finds(skill_arg) => {
                            if self.nested_skill_current(repo, skill_arg, skill_dir) {
                                self.runner
                                    .skip_without_summary(label, "already up to date");
                                continue;
                            }
                        }
                        // Same source as far as the marker tells: unpinned
                        // skills are kept current by `gh skill update`, which
                        // downloads from the repository named in SKILL.md.
                        // gh drops the marker when it updates a skill, and a
                        // project may ship a forged one, so in both cases
                        // SKILL.md itself must name the configured source;
                        // otherwise reinstall below.
                        None => {
                            let verified = (root.is_none() && recorded.is_some())
                                || installed_origin(&skill_md)
                                    .is_some_and(|origin| origin.is_from(repo, skill_arg));
                            match (linked_skill_dir(skill_dir, name, targets), &target.dir) {
                                (Some((reason, true)), _) => {
                                    self.runner.skip_without_summary(label, reason);
                                    continue;
                                }
                                (Some((reason, false)), _) => {
                                    self.runner.skip(label, reason);
                                    continue;
                                }
                                (None, Some(dir)) if verified => {
                                    queue_update(updates, &target.agent, dir, name);
                                    self.runner.skip_without_summary(
                                        label,
                                        "already installed, will update",
                                    );
                                    continue;
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
            let args: Vec<String> = vec![
                "skill".into(),
                "install".into(),
                repo.into(),
                match version {
                    Some(v) => format!("{}@{v}", install_arg(skill_arg)),
                    None => install_arg(skill_arg),
                },
                "--agent".into(),
                target.agent.clone(),
                "--scope".into(),
                if root.is_some() { "project" } else { "user" }.into(),
                "--force".into(),
            ];
            let ok = match root {
                Some(dir) => self.runner.command_at(label.clone(), dir, "gh", args),
                None => self.runner.command(label.clone(), "gh", args),
            };
            let Some(skill_dir) = skill_dir.filter(|_| ok) else {
                continue;
            };
            // A pinned install must be recorded or it is redone every run;
            // for an unpinned one the record only detects a source change,
            // so a skill directory gh did not create is not an error.
            let marker = skill_dir.join(PINNED_VERSION_MARKER);
            if !self.runner.dry_run
                && (version.is_some() || skill_dir.is_dir())
                && let Err(e) = write_pin_marker(&marker, &source)
            {
                self.runner.fail(
                    label,
                    format!(
                        "could not record installed source in {}: {e}",
                        marker.display()
                    ),
                );
            }
            if root.is_none() && skill_dir.is_dir() {
                self.record_skill(&skill_dir, None);
            }
        }
    }
    /// Whether the nested-path skill installed in `skill_dir` still matches
    /// its upstream directory (same tree SHA). Any unknown answer (no
    /// recorded SHA, failed query) means it is reinstalled.
    fn nested_skill_current(&mut self, repo: &str, skill_arg: &str, skill_dir: &Path) -> bool {
        let Some(installed) = installed_origin(&skill_dir.join("SKILL.md"))
            .and_then(|origin| origin.tree_sha_of(repo, skill_arg))
        else {
            return false;
        };
        self.remote_skill_trees
            .entry(repo.to_owned())
            .or_insert_with(|| fetch_remote_tree(repo))
            .as_ref()
            .and_then(|tree| tree.get(skill_arg))
            == Some(&installed)
    }
    /// Updates the installed unpinned skills with one `gh skill update --dir`
    /// per skills directory. Without `--dir` gh scans every agent directory it
    /// knows, in the home directory and in the repository around the current
    /// directory, so it would also modify skills manul never checked. gh also
    /// runs in `base` (the project root, or the home directory for a global
    /// run), never in the directory manul was started from.
    ///
    /// gh fails the whole call when any skill fails, so a failed batch is
    /// retracted and retried one skill at a time to report failures per skill.
    fn update_skills(&mut self, base: &Path, global: bool, updates: Vec<UpdateBatch>) {
        for batch in &updates {
            // A dry run changes nothing, so there is nothing to compare.
            let before = if self.runner.dry_run {
                Snapshot::new()
            } else {
                snapshot(&batch.dir, &batch.names)
            };
            let failed_before = self.runner.failed;
            if self.gh_update(base, batch, &batch.names) {
                self.finish_update(global, batch, &batch.names, &before);
                continue;
            }
            if batch.names.len() == 1 {
                continue;
            }
            self.runner.retract_last_result(failed_before);
            self.runner
                .warn("batched gh skill update failed; retrying each skill on its own");
            for (name, before) in batch.names.iter().zip(before) {
                let name = std::slice::from_ref(name);
                if self.gh_update(base, batch, name) {
                    self.finish_update(global, batch, name, &vec![before]);
                }
            }
        }
    }
    /// Lists only the skills whose content `gh skill update` changed in the
    /// summary, and leaves the update out of it when none changed. A dry run
    /// changes nothing, so it keeps every name it would update. Global skills
    /// are recorded, see [`Self::record_skill`].
    fn finish_update(
        &mut self,
        global: bool,
        batch: &UpdateBatch,
        names: &[String],
        before: &Snapshot,
    ) {
        if self.runner.dry_run {
            return;
        }
        let after = snapshot(&batch.dir, names);
        let changed = changed_names(names, before, &after);
        if changed.is_empty() {
            self.runner.hide_last_result_from_summary();
        } else {
            self.runner.relabel_last_result(format!(
                "gh skill update {} → {}",
                changed.join(", "),
                batch.agent
            ));
        }
        if global {
            for (name, hash) in names.iter().zip(after) {
                self.record_skill(&batch.dir.join(name), hash);
            }
        }
    }
    fn gh_update(&mut self, base: &Path, batch: &UpdateBatch, names: &[String]) -> bool {
        let label = format!("gh skill update {} → {}", names.join(", "), batch.agent);
        let args = ["skill", "update"]
            .into_iter()
            .chain(names.iter().map(String::as_str))
            .chain(["--all", "--dir"])
            .map(OsStr::new)
            .chain([batch.dir.as_os_str()]);
        self.runner.command_at(label, base, "gh", args)
    }
    /// Records a global skill directory manul just installed or updated, so
    /// it can be reported (and pruned) once dropped from the config. `hash`
    /// is its tree hash when already known.
    fn record_skill(&mut self, skill_dir: &Path, hash: Option<String>) {
        if self.runner.dry_run {
            return;
        }
        let state_dir = self.config.config_dir.join(skill_records::SKILL_STATE_DIR);
        if let Err(e) = skill_records::record_skill(skill_dir, hash, &state_dir) {
            self.runner.warn(format!(
                "could not record installed skill {} in {} ({e}); it will not be \
                 reported once removed from the config",
                skill_dir.display(),
                state_dir.display()
            ));
        }
    }
    /// Reports recorded global skills that are no longer configured.
    fn report_orphaned_skills(&mut self, home: &Path) {
        let configured = match skill_records::configured_skill_dirs(&self.config, home) {
            Ok(dirs) => dirs,
            Err(_) => return,
        };
        let state_dir = self.config.config_dir.join(skill_records::SKILL_STATE_DIR);
        match skill_records::orphaned_skills(&configured, &state_dir) {
            Ok(orphans) => {
                for orphan in orphans {
                    self.runner.skip(
                        format!("skill {}", orphan.name()),
                        format!(
                            "no longer configured; {} left in place (run 'manul skills prune')",
                            orphan.dir.display()
                        ),
                    );
                }
            }
            Err(e) => self.runner.fail(
                "skills: orphan check",
                format!("{}: {e}", state_dir.display()),
            ),
        }
    }
    pub(crate) fn refresh_projects(&mut self) {
        let entries = match Registry::new(&self.config).entries() {
            Ok(entries) => entries,
            Err(e) => {
                self.runner.fail("project skills", e);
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

    #[test]
    fn only_skills_whose_content_changed_count_as_updated() {
        let tmp = tempfile::tempdir().unwrap();
        let names = ["same".to_owned(), "edited".to_owned()];
        for name in &names {
            fs::create_dir_all(tmp.path().join(name)).unwrap();
            fs::write(tmp.path().join(name).join("SKILL.md"), name).unwrap();
        }
        let before = snapshot(tmp.path(), &names);
        let same = snapshot(tmp.path(), &names);
        assert!(changed_names(&names, &before, &same).is_empty());
        fs::write(tmp.path().join("edited/SKILL.md"), "new").unwrap();
        let after = snapshot(tmp.path(), &names);
        assert_eq!(changed_names(&names, &before, &after), ["edited"]);
    }

    #[test]
    fn queued_updates_are_grouped_by_skills_directory() {
        let mut updates = Vec::new();
        for (agent, dir, name) in [
            ("one", "x", "a"),
            ("two", "y", "a"),
            ("one", "x", "b"),
            ("one", "x", "a"),
        ] {
            queue_update(&mut updates, agent, Path::new(dir), name);
        }
        let batch = |agent: &str, dir: &str, names: &[&str]| UpdateBatch {
            agent: agent.into(),
            dir: dir.into(),
            names: names.iter().map(|n| (*n).to_owned()).collect(),
        };
        assert_eq!(
            updates,
            [batch("one", "x", &["a", "b"]), batch("two", "y", &["a"])]
        );
    }

    #[test]
    fn skill_paths_are_installed_by_their_skill_md() {
        assert_eq!(
            install_arg("jetpack-compose/adaptive"),
            "jetpack-compose/adaptive/SKILL.md"
        );
        assert_eq!(install_arg("skills/a"), "skills/a/SKILL.md");
        assert_eq!(install_arg("adaptive"), "adaptive");
    }

    #[test]
    fn gh_update_finds_only_discoverable_layouts() {
        for found in [
            "adaptive",
            "skills/a",
            "skills/scope/a",
            "pkg/skills/a",
            "pkg/skills/scope/a",
            "plugins/p/skills/a",
        ] {
            assert!(gh_update_finds(found), "{found}");
        }
        for missed in [
            "jetpack-compose/adaptive",
            "camera/camerax",
            "device-ai/litert/litert-lm",
            "a/b/skills/c/d",
        ] {
            assert!(!gh_update_finds(missed), "{missed}");
        }
    }

    #[test]
    fn tree_sha_is_read_for_the_same_repository_and_path_only() {
        let md = "---\ndescription: x\nmetadata:\n    github-path: jetpack-compose/adaptive\n    github-repo: https://github.com/android/skills\n    github-tree-sha: fe06\n---\nbody\ngithub-tree-sha: later\n";
        let sha = |md: &str, repo: &str, path: &str| origin_in(md)?.tree_sha_of(repo, path);
        assert_eq!(
            sha(md, "android/skills", "jetpack-compose/adaptive").as_deref(),
            Some("fe06")
        );
        assert_eq!(sha(md, "android/skills", "camera/camerax"), None);
        assert_eq!(sha(md, "evil/skills", "jetpack-compose/adaptive"), None);
        assert_eq!(
            sha(&md[4..], "android/skills", "jetpack-compose/adaptive"),
            None
        );
    }

    #[test]
    fn skill_origin_must_name_the_configured_source() {
        let origin = |repo: &str, path: &str| SkillOrigin {
            repo: Some(repo.into()),
            path: Some(path.into()),
            tree_sha: None,
        };
        let installed = origin("https://github.com/O/r", "skills/a");
        assert!(installed.is_from("o/r", "skills/a"));
        assert!(installed.is_from("o/r", "a"), "gh resolved a bare name");
        assert!(!installed.is_from("o/r", "other/a"));
        assert!(!installed.is_from("o/r", "b"));
        assert!(!installed.is_from("o/r2", "skills/a"));
        for url in [
            "https://evil.com/o/r",
            "https://github.com.evil.com/o/r",
            "https://github.com/evil/o/r",
            "o/r",
            "",
        ] {
            assert!(!origin(url, "skills/a").is_from("o/r", "skills/a"), "{url}");
        }
        assert!(!SkillOrigin::default().is_from("o/r", "skills/a"));
    }

    #[test]
    fn origin_accepts_quoted_values_and_needs_closed_frontmatter() {
        let fields = |quote: &str| {
            format!(
                "---\nmetadata:\n    github-path: {quote}skills/a{quote}\n    github-repo: {quote}https://github.com/o/r{quote}\n    github-tree-sha: {quote}12e4{quote}\n"
            )
        };
        for quote in ["", "\"", "'"] {
            let md = fields(quote);
            let sha = origin_in(&format!("{md}---\nbody\n"))
                .and_then(|origin| origin.tree_sha_of("o/r", "skills/a"));
            assert_eq!(sha.as_deref(), Some("12e4"), "{quote}");
            assert_eq!(origin_in(&md), None, "unclosed frontmatter");
        }
        assert_eq!(unquote("'a\""), "'a\"");
        assert_eq!(unquote("'"), "'");
    }

    #[test]
    fn ambiguous_frontmatter_has_no_trusted_origin() {
        // Each of these shows the trusted repository to a line-based reader
        // while YAML (and so gh) could see another one.
        let good = "    github-path: skills/a\n    github-repo: https://github.com/o/r\n";
        let trusted = |frontmatter: &str| {
            origin_in(&format!("---\n{frontmatter}---\n"))
                .is_some_and(|origin| origin.is_from("o/r", "skills/a"))
        };
        assert!(trusted(&format!(
            "allowed-tools:\n- Bash\ndescription: |\n  metadata:\n    github-repo: x\n\n  x\nmetadata:\n    author: me\n{good}    nested:\n        github-repo: x\nname: a\n"
        )));
        let evil = "https://github.com/evil/r";
        for bad in [
            format!("metadata:\n{good}    github-repo: {evil}\n"),
            format!("metadata:\n{good}    \"github-repo\": {evil}\n"),
            format!("metadata:\n{good}    \"github\\x2drepo\": {evil}\n"),
            format!("metadata:\n{good}    ? github-repo\n    : {evil}\n"),
            format!("metadata:\n{good}metadata:\n    github-repo: {evil}\n"),
            format!("metadata: {{github-repo: {evil}}}\nother:\n{good}"),
            format!("x: \"\nmetadata:\n{good}    \"\n\"metad\\x61ta\": {{github-repo: {evil}}}\n"),
            format!("{{metadata: {{github-repo: {evil}}}, x: \"\nmetadata:\n{good}    \"}}\n"),
            format!("metadata:\n{good}x: y\r\"metad\\x61ta\": {{github-repo: {evil}}}\n"),
            format!("other:\n{good}"),
        ] {
            assert!(!trusted(&bad), "{bad}");
        }
    }

    #[test]
    fn release_tags_cannot_alter_the_api_path() {
        for good in ["v1.2.3", "@scope/pkg@0.2.0", "release/2026-12"] {
            assert!(valid_tag(good), "{good}");
        }
        for bad in [
            "v1?recursive=0",
            "v1#x",
            "%2e%2e/x",
            "../../x",
            "a/..",
            "a/./b",
            "v 1",
            "v1\n2",
            "v1\u{1b}",
            "{owner}",
        ] {
            assert!(!valid_tag(bad), "{bad}");
        }
    }

    #[test]
    fn parse_remote_tree_keeps_directories_and_rejects_truncation() {
        let json = br#"{"truncated":false,"tree":[
            {"path":"camera/camerax","type":"tree","sha":"d5ca"},
            {"path":"camera/camerax/SKILL.md","type":"blob","sha":"ffff"}]}"#;
        let tree = parse_remote_tree(json).unwrap();
        assert_eq!(tree.get("camera/camerax").map(String::as_str), Some("d5ca"));
        assert_eq!(tree.len(), 1);
        assert_eq!(parse_remote_tree(br#"{"truncated":true,"tree":[]}"#), None);
        assert_eq!(parse_remote_tree(b"not json"), None);
    }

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

    #[cfg(unix)]
    #[test]
    fn pin_marker_symlink_is_replaced_not_followed() {
        // GitHub issue #203: an untrusted project may commit the marker as a
        // symlink to some other file.
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        let marker = dir.path().join(PINNED_VERSION_MARKER);
        fs::write(&victim, b"precious").unwrap();
        std::os::unix::fs::symlink(&victim, &marker).unwrap();
        write_pin_marker(&marker, "v1").unwrap();
        assert_eq!(fs::read(&victim).unwrap(), b"precious");
        assert!(
            !fs::symlink_metadata(&marker)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(installed_pin(&marker).as_deref(), Some("v1"));
        write_pin_marker(&marker, "v2").unwrap();
        assert_eq!(installed_pin(&marker).as_deref(), Some("v2"));
    }

    #[test]
    fn pin_marker_write_failure_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("missing-skill").join(PINNED_VERSION_MARKER);
        assert!(write_pin_marker(&marker, "v1").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn pin_marker_symlink_or_oversized_file_is_not_read() {
        // GitHub issue #250: the marker is untrusted project data.
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        fs::write(&victim, b"v1").unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        assert_eq!(installed_pin(&link), None);
        let big = dir.path().join("big");
        fs::write(&big, vec![b'a'; PIN_MARKER_MAX_BYTES as usize + 1]).unwrap();
        assert_eq!(installed_pin(&big), None);
        assert_eq!(installed_pin(&victim).as_deref(), Some("v1"));
    }

    #[cfg(unix)]
    #[test]
    fn project_paths_must_resolve_inside_the_project() {
        // GitHub issue #250: a project's skills directory may be a symlink.
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let outside = dir.path().join("outside");
        fs::create_dir_all(root.join(".claude")).unwrap();
        fs::create_dir_all(root.join("inner")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        // Missing components are created by gh and stay inside.
        assert!(stays_within(&root, &root.join(".agents/skills/x")).unwrap());
        assert!(stays_within(&root, &root.join(".claude/skills")).unwrap());
        // A symlink staying within the project is allowed.
        std::os::unix::fs::symlink(root.join("inner"), root.join(".claude/skills")).unwrap();
        assert!(stays_within(&root, &root.join(".claude/skills/x")).unwrap());
        // Any component leaving the project is refused.
        std::os::unix::fs::symlink(&outside, root.join(".agents")).unwrap();
        assert!(!stays_within(&root, &root.join(".agents/skills")).unwrap());
        assert!(escapes_project(&root, &root.join(".agents/skills")).is_some());
        // A dangling symlink cannot be resolved and is refused too.
        fs::create_dir_all(root.join("d")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("gone"), root.join("d/skills")).unwrap();
        assert!(stays_within(&root, &root.join("d/skills")).is_err());
        assert!(escapes_project(&root, &root.join("d/skills/x")).is_some());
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
