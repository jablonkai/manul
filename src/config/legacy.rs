use crate::config::load::is_root_key;
use crate::config::validate::valid_brew_package;

/// Parses `text`, tolerating the legacy malformed `[brew]` layout, and lifts
/// any recognized root-level keys that older manul versions mistakenly wrote
/// inside `[brew]` back out of that table. Returns the resulting root table
/// (with those keys already removed from `[brew]`) alongside the lifted
/// key/value pairs, so callers can both apply them (`apply_str`) and, when
/// rewriting the file on disk, physically move them back to the root instead
/// of discarding them (`save_brew` in src/app/commands/brew.rs).
pub(crate) fn parse_recovering(
    text: &str,
) -> Result<(toml::Table, Vec<(String, toml::Value)>), toml::de::Error> {
    let mut root: toml::Table = match toml::from_str(text) {
        Ok(root) => root,
        Err(original) => match normalize_legacy_brew_toml(text) {
            Some(normalized) => toml::from_str(&normalized)?,
            None => return Err(original),
        },
    };
    let mut misplaced = Vec::new();
    if let Some(brew) = root.get_mut("brew").and_then(toml::Value::as_table_mut) {
        for key in brew
            .keys()
            .filter(|key| is_root_key(key))
            .cloned()
            .collect::<Vec<_>>()
        {
            misplaced.push((key.clone(), brew.remove(&key).expect("key came from table")));
        }
    }
    Ok((root, misplaced))
}

/// Root-level settings recovered from a malformed `[brew]` block in `text`,
/// e.g. `source_repo = "..."` written after `[brew]` by older manul versions.
/// Used by `save_brew` (src/app/commands/brew.rs) to preserve them when it rewrites the file.
/// A recovered key that also has a genuine top-level declaration elsewhere
/// in `text` is dropped here, since re-emitting both would produce an
/// invalid TOML file with a duplicate key; the existing top-level line is
/// preserved as-is by the caller.
pub(crate) fn misplaced_root_settings(text: &str) -> Result<Vec<(String, toml::Value)>, String> {
    let (root, misplaced) = parse_recovering(text).map_err(|e| e.to_string())?;
    Ok(misplaced
        .into_iter()
        .filter(|(key, _)| !root.contains_key(key))
        .collect())
}

/// The table name when `line` is a TOML table header (`[name]` or
/// `[[name]]`), optionally followed by a `# comment`.
pub(crate) fn table_header(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix('[')?;
    let (name, after) = match rest.strip_prefix('[') {
        Some(rest) => rest.split_once("]]")?,
        None => rest.split_once(']')?,
    };
    let after = after.trim_start();
    (after.is_empty() || after.starts_with('#')).then(|| name.trim())
}

fn normalize_legacy_brew_toml(text: &str) -> Option<String> {
    let mut changed = false;
    let mut in_brew = false;
    let mut in_array = false;
    let mut lines = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if !in_array && let Some(name) = table_header(line) {
            in_brew = name == "brew";
            lines.push(line.to_owned());
            continue;
        }
        if !in_brew {
            lines.push(line.to_owned());
            continue;
        }
        if in_array {
            if trimmed.starts_with(']') {
                in_array = false;
                lines.push(line.to_owned());
                continue;
            }
            if let Some(item) = normalize_legacy_brew_array_item(line) {
                changed = true;
                lines.push(item);
            } else {
                lines.push(line.to_owned());
            }
            continue;
        }

        let Some((key, rhs)) = trimmed.split_once('=') else {
            lines.push(line.to_owned());
            continue;
        };
        let key = key.trim();
        let rhs = rhs.trim();
        if !matches!(
            key,
            "tap"
                | "taps"
                | "packages"
                | "brews"
                | "formulas"
                | "casks"
                | "mas"
                | "vscode"
                | "whalebrew"
        ) || !rhs.starts_with('[')
        {
            lines.push(line.to_owned());
            continue;
        }

        let indent = &line[..line.len() - line.trim_start().len()];
        let normalized_key = if key == "tap" {
            changed = true;
            "taps"
        } else {
            key
        };
        lines.push(format!("{indent}{normalized_key} = {rhs}"));
        in_array = !rhs.contains(']');
    }

    if !changed {
        return None;
    }
    let mut normalized = lines.join("\n");
    if text.ends_with('\n') {
        normalized.push('\n');
    }
    Some(normalized)
}

fn normalize_legacy_brew_array_item(line: &str) -> Option<String> {
    let trimmed = line.trim();
    let (value, comment) = trimmed
        .split_once('#')
        .map_or((trimmed, ""), |(value, comment)| {
            (value.trim_end(), comment)
        });
    if value.is_empty() || value.ends_with(',') {
        return None;
    }
    let quoted = if value.starts_with('"') && value.ends_with('"') {
        value
    } else {
        ["tap ", "brew ", "cask "]
            .iter()
            .find_map(|prefix| value.strip_prefix(prefix))
            .filter(|item| item.starts_with('"') && item.ends_with('"'))?
    };
    let package = quoted.strip_prefix('"')?.strip_suffix('"')?;
    if !valid_brew_package(package) {
        return None;
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let suffix = if comment.is_empty() {
        String::new()
    } else {
        format!(" #{comment}")
    };
    Some(format!("{indent}{quoted},{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn table_header_accepts_trailing_comments() {
        assert_eq!(table_header("[brew]"), Some("brew"));
        assert_eq!(table_header("  [npm] # js tools"), Some("npm"));
        assert_eq!(table_header("[[x.y]]#c"), Some("x.y"));
        assert_eq!(table_header("[brew] x"), None);
        assert_eq!(table_header("brews = [\"jq\"]"), None);
    }

    #[test]
    fn recovers_legacy_brew_arrays_and_singular_tap_key() {
        let mut c = Config::default();
        c.apply_str(
            "[brew]\ntap = [\n  \"homebrew/cask\"\n]\npackages = [\n  brew \"gh\"\n  \"chezmoi\"\n]\n",
            "legacy",
        )
        .unwrap();
        assert_eq!(c.brew_taps, vec!["homebrew/cask"]);
        assert_eq!(c.legacy_brew_packages, vec!["gh", "chezmoi"]);
    }

    #[test]
    fn recovers_root_keys_misplaced_after_brew() {
        let mut c = Config::default();
        c.apply_str(
            "[brew]\nbrews=[\"jq\"]\nsource_repo=\"other/repo\"",
            "legacy",
        )
        .unwrap();
        assert_eq!(c.source_repo, "other/repo");
        assert_eq!(c.brew_brews, vec!["jq"]);
    }

    #[test]
    fn misplaced_root_settings_finds_keys_stuffed_inside_brew() {
        let found =
            misplaced_root_settings("[brew]\nbrews=[\"jq\"]\nsource_repo=\"other/repo\"").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "source_repo");
        assert_eq!(found[0].1.as_str(), Some("other/repo"));
    }

    #[test]
    fn misplaced_root_settings_drops_keys_already_present_at_the_true_root() {
        // Avoid ever rendering the same key twice at the root, which would
        // make the rewritten file invalid TOML.
        let found = misplaced_root_settings(
            "source_repo=\"top\"\n[brew]\nbrews=[\"jq\"]\nsource_repo=\"other/repo\"",
        )
        .unwrap();
        assert!(found.is_empty());
    }
}
