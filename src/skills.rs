use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub struct GithubSkill {
    pub repo: String,
    pub path: String,
    pub version: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct ResolvedSkills {
    pub github: Vec<GithubSkill>,
    pub android: Vec<String>,
    pub warnings: Vec<String>,
    /// Selected groups missing from the group table. They are skipped so the
    /// remaining groups still resolve; callers record one failure per entry.
    pub unknown_groups: Vec<String>,
    /// Entries that install into the same skill directory (same basename) as
    /// an earlier entry but with a different repository, path or pin. The
    /// earlier entry wins; callers record one failure per conflict.
    pub conflicts: Vec<String>,
}

/// Repository `android:` entries are installed from.
pub const ANDROID_REPO: &str = "android/skills";

/// Escapes control characters (ESC, CR, BEL, C1 controls, ...) so untrusted
/// text printed to a terminal shows exactly what it contains instead of
/// moving the cursor or erasing earlier output.
pub fn escape_control(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// Resolves the selected groups plus extras into installable skills.
/// Entries are deduplicated by their target directory, the skill basename:
/// the same skill repeated is installed once, while the same basename with a
/// different repository, path or pin is reported in `conflicts`.
pub fn resolve(
    groups: &BTreeMap<String, Vec<String>>,
    selected: &[String],
    extras: &[String],
) -> ResolvedSkills {
    resolve_entries(groups, selected, extras, true)
}

/// Like `resolve`, for project scope: `android:` entries are global-only and
/// never installed into a project, so they are still collected in `android`
/// (for the caller's warning) but do not claim a skill name and cannot push
/// out a same-named `gh:` skill.
pub fn resolve_project(
    groups: &BTreeMap<String, Vec<String>>,
    selected: &[String],
    extras: &[String],
) -> ResolvedSkills {
    resolve_entries(groups, selected, extras, false)
}

fn resolve_entries(
    groups: &BTreeMap<String, Vec<String>>,
    selected: &[String],
    extras: &[String],
    claim_android: bool,
) -> ResolvedSkills {
    let mut out = ResolvedSkills::default();
    let mut entries = Vec::new();
    for group in selected {
        match groups.get(group) {
            Some(members) => entries.extend(members.iter().cloned()),
            None if !out.unknown_groups.contains(group) => out.unknown_groups.push(group.clone()),
            None => {}
        }
    }
    entries.extend_from_slice(extras);
    let mut seen = HashSet::new();
    // Skill directory name → (canonical `repo|path@pin`, original entry).
    let mut by_name: HashMap<String, (String, String)> = HashMap::new();
    let mut claim =
        |out: &mut ResolvedSkills, name: &str, canonical: String, entry: &str| match by_name
            .get(name)
        {
            Some((existing, _)) if *existing == canonical => false,
            Some((_, first)) => {
                out.conflicts.push(format!(
                    "conflicting skill entries for '{}': {} and {}; keeping {}",
                    escape_control(name),
                    escape_control(first),
                    escape_control(entry),
                    escape_control(first)
                ));
                false
            }
            None => {
                by_name.insert(name.to_owned(), (canonical, entry.to_owned()));
                true
            }
        };
    for entry in entries {
        if !seen.insert(entry.clone()) {
            continue;
        }
        if let Some(spec) = entry.strip_prefix("gh:") {
            let Some((repo, rest)) = spec.split_once('|') else {
                out.warnings.push(format!(
                    "skipping malformed gh: skill entry: {}",
                    escape_control(&entry)
                ));
                continue;
            };
            let (path, version) = match rest.rsplit_once('@') {
                Some((path, version)) => (path, Some(version)),
                None => (rest, None),
            };
            if !valid_repo(repo) || !valid_skill_path(path) || !version.is_none_or(valid_version) {
                out.warnings.push(format!(
                    "skipping malformed gh: skill entry: {}",
                    escape_control(&entry)
                ));
            } else if claim(&mut out, skill_name(path), format!("{repo}|{rest}"), &entry) {
                out.github.push(GithubSkill {
                    repo: repo.into(),
                    path: path.into(),
                    version: version.map(str::to_owned),
                });
            }
        } else if let Some(name) = entry.strip_prefix("android:") {
            if !valid_android_name(name) {
                out.warnings.push(format!(
                    "skipping malformed android: skill entry: {}",
                    escape_control(&entry)
                ));
            } else if !claim_android
                || claim(&mut out, name, format!("{ANDROID_REPO}|{name}"), &entry)
            {
                out.android.push(name.into());
            }
        } else {
            out.warnings.push(format!(
                "skipping skill entry with unknown prefix: {}",
                escape_control(&entry)
            ));
        }
    }
    out
}

/// Whether `entry` is a well-formed `gh:owner/repo|path[@pin]` or
/// `android:name` skill entry, exactly as [`resolve`] accepts it.
pub fn valid_skill_entry(entry: &str) -> bool {
    if let Some(spec) = entry.strip_prefix("gh:") {
        let Some((repo, rest)) = spec.split_once('|') else {
            return false;
        };
        let (path, version) = match rest.rsplit_once('@') {
            Some((path, version)) => (path, Some(version)),
            None => (rest, None),
        };
        valid_repo(repo) && valid_skill_path(path) && version.is_none_or(valid_version)
    } else if let Some(name) = entry.strip_prefix("android:") {
        valid_android_name(name)
    } else {
        false
    }
}

/// Skill target names [`skill_targets`] knows how to place.
pub const SKILL_TARGETS: [&str; 7] = [
    "claude-code",
    "antigravity",
    "antigravity-cli",
    "antigravity2.0",
    "opencode",
    "common",
    "agents",
];

pub fn valid_skill_target(target: &str) -> bool {
    SKILL_TARGETS.contains(&target)
}

fn valid_version(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
}

/// One path segment or name that is used as (part of) a positional argument
/// and a directory name: non-empty, not flag-shaped, not `.`/`..`, and
/// limited to `[A-Za-z0-9._-]`.
fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with('-')
        && segment != "."
        && segment != ".."
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

/// A `gh:` skill path is forwarded to `gh skill install` as a single
/// argument, but its basename — see `skill_name` — is later forwarded on its
/// own to `gh skill update` and joined into an on-disk path. Every
/// `/`-separated segment must therefore be a `valid_segment`.
fn valid_skill_path(path: &str) -> bool {
    path.split('/').all(valid_segment)
}

/// An `android:` entry is a bare skill name (never a path) that is used
/// directly as a positional argument to `gh skill install`/`gh skill
/// update`.
fn valid_android_name(name: &str) -> bool {
    valid_segment(name)
}

/// `owner/repo`, where neither part may be flag-shaped or dot-only.
pub fn valid_repo(s: &str) -> bool {
    let Some((owner, repo)) = s.split_once('/') else {
        return false;
    };
    valid_segment(owner) && valid_segment(repo)
}

pub fn skill_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Install placement for one skill target: the `gh skill` agent name, the
/// on-disk skills directory (used for the already-installed check) and whether
/// the directory is custom (`--dir`) instead of a `--scope` managed by gh.
#[derive(Debug, PartialEq)]
pub struct SkillTarget {
    pub name: String,
    pub agent: String,
    pub dir: PathBuf,
    pub custom_dir: bool,
}

/// Maps configured targets to placements under `base` (the home directory, or
/// a project root when `project` is set). Targets that share a directory are
/// installed once, by the first of them.
pub fn skill_targets(
    targets: &[String],
    base: &Path,
    project: bool,
) -> (Vec<SkillTarget>, Vec<String>) {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut warnings = Vec::new();
    for target in targets {
        let mapped = match target.as_str() {
            "common" | "agents" => Some(("universal", ".agents/skills", true)),
            "claude-code" => Some(("claude-code", ".claude/skills", false)),
            // Every Antigravity surface (2.0 app, IDE and `agy` CLI) reads the
            // workspace `.agents/skills` and the global `~/.gemini/config/skills`;
            // gh's antigravity scope still targets the IDE-only legacy
            // `~/.gemini/antigravity/skills`, which the CLI ignores.
            // `antigravity-cli` and `antigravity2.0` (gh's names for the agy
            // CLI and the 2.0 app) are aliases of `antigravity`: they share
            // its directory, so a skill is installed there only once.
            "antigravity" | "antigravity-cli" | "antigravity2.0" if project => {
                Some(("antigravity", ".agents/skills", true))
            }
            "antigravity" | "antigravity-cli" | "antigravity2.0" => {
                Some(("antigravity", ".gemini/config/skills", true))
            }
            // OpenCode reads `~/.config/opencode/skills` globally and the
            // shared workspace `.agents/skills` in a project, the same places
            // `gh skill install --agent opencode` uses.
            "opencode" if project => Some(("opencode", ".agents/skills", true)),
            "opencode" => Some(("opencode", ".config/opencode/skills", true)),
            _ => None,
        };
        match mapped {
            Some((agent, sub, custom_dir)) => {
                if !seen.insert(sub) {
                    continue;
                }
                out.push(SkillTarget {
                    name: target.clone(),
                    agent: agent.into(),
                    dir: base.join(sub),
                    custom_dir,
                })
            }
            None => warnings.push(format!(
                "unsupported skill target: {}",
                escape_control(target)
            )),
        }
    }
    (out, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_flag_shaped_owners_and_dot_segments() {
        // GitHub issue #176.
        for bad in [
            "gh:-dfoo/x|skills/a",
            "gh:o/-r|skills/a",
            "gh:../r|skills/a",
            "gh:o/.|skills/a",
            "gh:o/r|skills/..",
            "gh:o/r|./a",
            "gh:o/r|skills/a b",
            "android:..",
            "android:.",
            "android:a;b",
        ] {
            let r = resolve(&BTreeMap::new(), &[], &[bad.into()]);
            assert!(r.github.is_empty() && r.android.is_empty(), "{bad}");
            assert_eq!(r.warnings.len(), 1, "{bad}");
        }
        assert!(valid_repo("my-org/repo.name_2"));
        assert!(valid_skill_path("skills/.hidden-ok/a_b.c"));
    }
    #[test]
    fn resolves_and_deduplicates() {
        let groups = BTreeMap::from([(
            "x".into(),
            vec!["gh:o/r|skills/a".into(), "android:b".into()],
        )]);
        let r = resolve(
            &groups,
            &["x".into()],
            &["android:b".into(), "gh:-x|--bad".into()],
        );
        assert_eq!(
            r.github,
            vec![GithubSkill {
                repo: "o/r".into(),
                path: "skills/a".into(),
                version: None
            }]
        );
        assert_eq!(r.android, vec!["b"]);
    }
    #[test]
    fn resolves_version_pins() {
        let r = resolve(
            &BTreeMap::new(),
            &[],
            &[
                "gh:o/r|skills/a@v1.2.0".into(),
                "gh:o/r|skills/b@v1.2.0+3".into(),
            ],
        );
        assert_eq!(
            r.github,
            vec![
                GithubSkill {
                    repo: "o/r".into(),
                    path: "skills/a".into(),
                    version: Some("v1.2.0".into())
                },
                GithubSkill {
                    repo: "o/r".into(),
                    path: "skills/b".into(),
                    version: Some("v1.2.0+3".into())
                },
            ]
        );
    }
    #[test]
    fn reports_unknown_groups() {
        let r = resolve(&BTreeMap::new(), &["missing".into()], &[]);
        assert_eq!(r.unknown_groups, vec!["missing"]);
        assert!(r.github.is_empty() && r.android.is_empty());
    }
    #[test]
    fn unknown_groups_do_not_block_known_groups_or_extras() {
        let groups = BTreeMap::from([
            ("a".into(), vec!["gh:o/r|skills/a".into()]),
            ("b".into(), vec!["android:b".into()]),
        ]);
        let r = resolve(
            &groups,
            &[
                "bogus".into(),
                "a".into(),
                "other".into(),
                "b".into(),
                "bogus".into(),
            ],
            &["gh:o/r|skills/extra".into()],
        );
        assert_eq!(r.unknown_groups, vec!["bogus", "other"]);
        assert_eq!(
            r.github.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(),
            vec!["skills/a", "skills/extra"]
        );
        assert_eq!(r.android, vec!["b"]);
        assert!(r.warnings.is_empty());
    }
    #[test]
    fn skips_injection_shaped_entries_but_keeps_valid_ones() {
        let r = resolve(
            &BTreeMap::new(),
            &[],
            &[
                "gh:owner/repo|skills/ok".into(),
                "gh:owner/repo|skills/pinned@v1.0".into(),
                "gh:-x/repo|--dir".into(),
                "gh:owner/repo|skills/bad@-x".into(),
                "gh:owner/repo|skills/bad@v 1".into(),
                "android:-rf".into(),
                "other:value".into(),
            ],
        );
        assert_eq!(r.github.len(), 2);
        assert!(r.android.is_empty());
        assert_eq!(r.warnings.len(), 5);
    }
    #[test]
    fn rejects_gh_paths_with_flag_shaped_basename() {
        // `path` itself doesn't start with `-`, but its basename (the part
        // reduced via `skill_name` and later forwarded on its own to
        // `gh skill update`) does — issue #114.
        let r = resolve(
            &BTreeMap::new(),
            &[],
            &[
                "gh:owner/repo|skills/--help".into(),
                "gh:owner/repo|nested/deep/--global".into(),
                "gh:owner/repo|skills/ok".into(),
            ],
        );
        assert_eq!(
            r.github,
            vec![GithubSkill {
                repo: "owner/repo".into(),
                path: "skills/ok".into(),
                version: None
            }]
        );
        assert_eq!(r.warnings.len(), 2);
        for warning in &r.warnings {
            assert!(warning.contains("skipping malformed gh: skill entry"));
        }
    }
    #[test]
    fn rejects_android_names_shaped_as_options_or_paths() {
        let r = resolve(
            &BTreeMap::new(),
            &[],
            &[
                "android:--help".into(),
                "android:-x".into(),
                "android:foo/--bad".into(),
                "android:good-name".into(),
            ],
        );
        assert_eq!(r.android, vec!["good-name"]);
        assert_eq!(r.warnings.len(), 3);
    }
    #[test]
    fn deduplicates_by_target_directory_and_reports_conflicts() {
        // GitHub issue #206: entries are installed per basename, so two
        // entries sharing one must not reinstall over each other.
        let groups = BTreeMap::from([
            ("x".into(), vec!["gh:o/r|skills/a@v1".into()]),
            ("y".into(), vec!["gh:o/r|skills/a@v2".into()]),
        ]);
        let r = resolve(
            &groups,
            &["x".into(), "y".into()],
            &[
                "gh:o/r|skills/a".into(),
                "gh:x/y|tools/a@v1".into(),
                "gh:o/r|skills/b".into(),
                "gh:o/r|skills/b".into(),
                "android:b".into(),
                "android:c".into(),
                "android:c".into(),
            ],
        );
        assert_eq!(
            r.github,
            vec![
                GithubSkill {
                    repo: "o/r".into(),
                    path: "skills/a".into(),
                    version: Some("v1".into())
                },
                GithubSkill {
                    repo: "o/r".into(),
                    path: "skills/b".into(),
                    version: None
                },
            ]
        );
        assert_eq!(r.android, vec!["c"]);
        assert!(r.warnings.is_empty());
        assert_eq!(
            r.conflicts,
            vec![
                "conflicting skill entries for 'a': gh:o/r|skills/a@v1 and gh:o/r|skills/a@v2; keeping gh:o/r|skills/a@v1",
                "conflicting skill entries for 'a': gh:o/r|skills/a@v1 and gh:o/r|skills/a; keeping gh:o/r|skills/a@v1",
                "conflicting skill entries for 'a': gh:o/r|skills/a@v1 and gh:x/y|tools/a@v1; keeping gh:o/r|skills/a@v1",
                "conflicting skill entries for 'b': gh:o/r|skills/b and android:b; keeping gh:o/r|skills/b",
            ]
        );
    }
    #[test]
    fn project_resolution_ignores_android_entries_for_conflicts() {
        // GitHub issue #278: android entries are never installed into a
        // project, so they must not push out a same-named gh: skill.
        let groups = BTreeMap::from([("android".into(), vec!["android:compose".into()])]);
        let selected = ["android".into()];
        let extras = ["gh:me/s|skills/compose".into()];
        let r = resolve_project(&groups, &selected, &extras);
        assert_eq!(
            r.github,
            vec![GithubSkill {
                repo: "me/s".into(),
                path: "skills/compose".into(),
                version: None
            }]
        );
        assert_eq!(r.android, vec!["compose"]);
        assert!(r.conflicts.is_empty());
        // Global scope still reports the conflict and keeps the first entry.
        let r = resolve(&groups, &selected, &extras);
        assert!(r.github.is_empty());
        assert_eq!(r.conflicts.len(), 1);
    }
    #[test]
    fn identical_skills_from_several_groups_are_not_conflicts() {
        let groups = BTreeMap::from([
            ("x".into(), vec!["gh:o/r|skills/a@v1".into()]),
            ("y".into(), vec!["gh:o/r|skills/a@v1".into()]),
        ]);
        let r = resolve(
            &groups,
            &["x".into(), "y".into()],
            &["gh:o/r|skills/a@v1".into()],
        );
        assert_eq!(r.github.len(), 1);
        assert!(r.conflicts.is_empty());
    }
    #[test]
    fn validates_entries_and_targets_like_resolve() {
        for good in ["gh:o/r|skills/a", "gh:o/r|skills/a@v1.2.0", "android:b"] {
            assert!(valid_skill_entry(good), "{good}");
        }
        for bad in [
            "gh:o/r",
            "gh:-x/r|skills/a",
            "gh:o/r|skills/a@-x",
            "android:-rf",
            "other:value",
            "plain",
        ] {
            assert!(!valid_skill_entry(bad), "{bad}");
            let r = resolve(&BTreeMap::new(), &[], &[bad.into()]);
            assert_eq!(r.warnings.len(), 1, "{bad}");
        }
        for target in SKILL_TARGETS {
            assert!(valid_skill_target(target));
            let (mapped, warnings) = skill_targets(&[target.into()], Path::new("/h"), false);
            assert_eq!(mapped.len(), 1);
            assert!(warnings.is_empty());
        }
        assert!(!valid_skill_target("claude"));
    }
    #[test]
    fn extracts_skill_name_from_path() {
        assert_eq!(skill_name("skills/a"), "a");
        assert_eq!(skill_name("nested/deep/b"), "b");
        assert_eq!(skill_name("plain"), "plain");
    }
    #[test]
    fn maps_targets_to_placement() {
        let (targets, warnings) = skill_targets(
            &[
                "claude-code".into(),
                "antigravity".into(),
                "common".into(),
                "agents".into(),
                "codex".into(),
            ],
            Path::new("/base"),
            false,
        );
        assert_eq!(
            targets,
            vec![
                SkillTarget {
                    name: "claude-code".into(),
                    agent: "claude-code".into(),
                    dir: PathBuf::from("/base/.claude/skills"),
                    custom_dir: false
                },
                SkillTarget {
                    name: "antigravity".into(),
                    agent: "antigravity".into(),
                    dir: PathBuf::from("/base/.gemini/config/skills"),
                    custom_dir: true
                },
                SkillTarget {
                    name: "common".into(),
                    agent: "universal".into(),
                    dir: PathBuf::from("/base/.agents/skills"),
                    custom_dir: true
                },
            ]
        );
        assert_eq!(warnings, vec!["unsupported skill target: codex"]);
    }
    #[test]
    fn maps_antigravity_aliases_and_opencode() {
        let targets = [
            "claude-code".into(),
            "antigravity-cli".into(),
            "antigravity2.0".into(),
            "antigravity".into(),
            "opencode".into(),
            "common".into(),
        ];
        let (global, warnings) = skill_targets(&targets, Path::new("/home"), false);
        assert!(warnings.is_empty());
        assert_eq!(
            global
                .iter()
                .map(|t| (t.name.as_str(), t.agent.as_str(), t.dir.to_str().unwrap()))
                .collect::<Vec<_>>(),
            vec![
                ("claude-code", "claude-code", "/home/.claude/skills"),
                (
                    "antigravity-cli",
                    "antigravity",
                    "/home/.gemini/config/skills"
                ),
                ("opencode", "opencode", "/home/.config/opencode/skills"),
                ("common", "universal", "/home/.agents/skills"),
            ]
        );
        assert!(global.iter().skip(1).all(|t| t.custom_dir));
        // In a project all but claude-code share the workspace `.agents/skills`.
        let (project, _) = skill_targets(&targets, Path::new("/p"), true);
        assert_eq!(
            project.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            vec!["claude-code", "antigravity-cli"]
        );
        assert_eq!(project[1].dir, PathBuf::from("/p/.agents/skills"));
    }
    #[test]
    fn project_antigravity_shares_the_workspace_agents_dir() {
        let (targets, warnings) = skill_targets(
            &["antigravity".into(), "common".into(), "claude-code".into()],
            Path::new("/project"),
            true,
        );
        assert!(warnings.is_empty());
        assert_eq!(
            targets,
            vec![
                SkillTarget {
                    name: "antigravity".into(),
                    agent: "antigravity".into(),
                    dir: PathBuf::from("/project/.agents/skills"),
                    custom_dir: true
                },
                SkillTarget {
                    name: "claude-code".into(),
                    agent: "claude-code".into(),
                    dir: PathBuf::from("/project/.claude/skills"),
                    custom_dir: false
                },
            ]
        );
    }
}
