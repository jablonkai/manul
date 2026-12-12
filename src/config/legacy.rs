use crate::config::load::is_root_key;
use crate::config::validate::valid_brew_package;

/// Parses `text`, tolerating the legacy malformed `[brew]` layout, and lifts
/// any recognized root-level keys that older manul versions mistakenly wrote
/// inside `[brew]` back out of that table. Returns the resulting root table
/// (with those keys already removed from `[brew]`) alongside the lifted
/// key/value pairs, so `apply_str` can apply them. `write_brew_config`
/// (src/app/commands/brew.rs) moves them back to the root on disk.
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

/// The table name when `line` is a TOML table header (`[name]` or
/// `[[name]]`), optionally followed by a `# comment`.
fn table_header(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix('[')?;
    let (name, after) = match rest.strip_prefix('[') {
        Some(rest) => rest.split_once("]]")?,
        None => rest.split_once(']')?,
    };
    let after = after.trim_start();
    (after.is_empty() || after.starts_with('#')).then(|| name.trim())
}

/// Rewrites the malformed `[brew]` layout older manul versions wrote into
/// valid TOML, or `None` when `text` needs no such repair.
pub(crate) fn normalize_legacy_brew_toml(text: &str) -> Option<String> {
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
    fn root_key_wins_over_copy_misplaced_after_brew() {
        let mut c = Config::default();
        c.apply_str(
            "source_repo=\"root/repo\"\n[brew]\nbrews=[\"jq\"]\nsource_repo=\"other/repo\"",
            "legacy",
        )
        .unwrap();
        assert_eq!(c.source_repo, "root/repo");
        assert_eq!(c.brew_brews, vec!["jq"]);
    }
}
