use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Default, PartialEq)]
pub struct ResolvedSkills {
    pub github: Vec<(String, String)>,
    pub android: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn resolve(
    groups: &BTreeMap<String, Vec<String>>,
    selected: &[String],
    extras: &[String],
) -> Result<ResolvedSkills, String> {
    let mut entries = Vec::new();
    for group in selected {
        entries.extend(
            groups
                .get(group)
                .ok_or_else(|| format!("unknown skill group: {group}"))?
                .iter()
                .cloned(),
        );
    }
    entries.extend_from_slice(extras);
    let mut seen = HashSet::new();
    let mut out = ResolvedSkills::default();
    for entry in entries {
        if !seen.insert(entry.clone()) {
            continue;
        }
        if let Some(spec) = entry.strip_prefix("gh:") {
            let Some((repo, path)) = spec.split_once('|') else {
                out.warnings
                    .push(format!("skipping malformed gh: skill entry: {entry}"));
                continue;
            };
            if !valid_repo(repo) || path.is_empty() || path.starts_with('-') {
                out.warnings
                    .push(format!("skipping malformed gh: skill entry: {entry}"));
            } else {
                out.github.push((repo.into(), path.into()));
            }
        } else if let Some(name) = entry.strip_prefix("android:") {
            if name.is_empty() || name.starts_with('-') {
                out.warnings
                    .push(format!("skipping malformed android: skill entry: {entry}"));
            } else {
                out.android.push(name.into());
            }
        } else {
            out.warnings
                .push(format!("skipping skill entry with unknown prefix: {entry}"));
        }
    }
    Ok(out)
}

fn valid_repo(s: &str) -> bool {
    let Some((owner, repo)) = s.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && !repo.contains('/')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-/".contains(c))
}
pub fn agents(targets: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    targets
        .iter()
        .map(|s| {
            if s == "common" || s == "agents" {
                "universal".into()
            } else {
                s.clone()
            }
        })
        .filter(|s| seen.insert(s.clone()))
        .collect()
}
pub fn by_repo(skills: &ResolvedSkills) -> Vec<(String, Vec<String>)> {
    let mut order = Vec::new();
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (repo, path) in &skills.github {
        if !map.contains_key(repo) {
            order.push(repo.clone());
        }
        map.entry(repo.clone())
            .or_default()
            .push(path.rsplit('/').next().unwrap_or(path).into());
    }
    order
        .into_iter()
        .map(|r| {
            let names = map.remove(&r).unwrap();
            (r, names)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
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
        )
        .unwrap();
        assert_eq!(r.github, vec![("o/r".into(), "skills/a".into())]);
        assert_eq!(r.android, vec!["b"]);
        assert_eq!(
            agents(&["common".into(), "agents".into()]),
            vec!["universal"]
        );
    }
    #[test]
    fn rejects_unknown_groups() {
        assert!(
            resolve(&BTreeMap::new(), &["missing".into()], &[])
                .unwrap_err()
                .contains("unknown skill group")
        );
    }
    #[test]
    fn skips_injection_shaped_entries_but_keeps_valid_ones() {
        let r = resolve(
            &BTreeMap::new(),
            &[],
            &[
                "gh:owner/repo|skills/ok".into(),
                "gh:-x/repo|--dir".into(),
                "android:-rf".into(),
                "other:value".into(),
            ],
        )
        .unwrap();
        assert_eq!(r.github.len(), 1);
        assert!(r.android.is_empty());
        assert_eq!(r.warnings.len(), 3);
    }
    #[test]
    fn groups_github_skills_by_first_seen_repository_order() {
        let resolved = ResolvedSkills {
            github: vec![
                ("z/repo".into(), "skills/a".into()),
                ("a/repo".into(), "nested/b".into()),
                ("z/repo".into(), "skills/c".into()),
            ],
            ..Default::default()
        };
        assert_eq!(
            by_repo(&resolved),
            vec![
                ("z/repo".into(), vec!["a".into(), "c".into()]),
                ("a/repo".into(), vec!["b".into()]),
            ]
        );
    }
}
