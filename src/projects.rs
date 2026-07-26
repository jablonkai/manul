use crate::config::Config;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, PartialEq)]
pub struct ProjectConfig {
    pub groups: Vec<String>,
    pub skills: Vec<String>,
    pub targets: Vec<String>,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            skills: Vec::new(),
            targets: vec!["claude-code".into(), "agents".into()],
        }
    }
}

pub fn find_root(start: &Path) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dir = start.canonicalize().ok()?;
    loop {
        if dir.join(".manul.conf").is_file() {
            return Some(dir);
        }
        if home.as_ref() == Some(&dir) || !dir.pop() {
            return None;
        }
    }
}

pub fn load(root: &Path) -> Result<ProjectConfig, String> {
    let path = root.join(".manul.conf");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse(text: &str) -> Result<ProjectConfig, String> {
    let mut out = ProjectConfig::default();
    let mut target_seen = false;
    for (index, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let (name, append, rhs) = assignment(line).ok_or_else(|| {
            format!(
                "line {} is not a literal SKILL_GROUPS/EXTRA_SKILLS/TARGETS assignment",
                index + 1
            )
        })?;
        let values = parse_literals(rhs).map_err(|e| format!("line {}: {e}", index + 1))?;
        let dest = match name {
            "SKILL_GROUPS" => &mut out.groups,
            "EXTRA_SKILLS" => &mut out.skills,
            "TARGETS" => {
                if !target_seen {
                    out.targets.clear();
                    target_seen = true;
                }
                &mut out.targets
            }
            _ => return Err(format!("line {}: unsupported variable {name}", index + 1)),
        };
        if !append {
            dest.clear();
        }
        dest.extend(values);
    }
    Ok(out)
}

fn strip_comment(line: &str) -> &str {
    let mut quote = None;
    for (i, c) in line.char_indices() {
        match (quote, c) {
            (None, '\'' | '"') => quote = Some(c),
            (Some(q), x) if q == x => quote = None,
            (None, '#') => return &line[..i],
            _ => {}
        }
    }
    line
}
fn assignment(line: &str) -> Option<(&str, bool, &str)> {
    let eq = line.find('=')?;
    let mut name = line[..eq].trim();
    let append = name.ends_with('+');
    if append {
        name = name[..name.len() - 1].trim();
    }
    if !matches!(name, "SKILL_GROUPS" | "EXTRA_SKILLS" | "TARGETS") {
        return None;
    }
    Some((name, append, line[eq + 1..].trim()))
}
fn parse_literals(rhs: &str) -> Result<Vec<String>, String> {
    let body = if rhs.starts_with('(') && rhs.ends_with(')') {
        &rhs[1..rhs.len() - 1]
    } else {
        rhs
    };
    if body.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut chars = body.chars().peekable();
    while chars.peek().is_some() {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let quote = match chars.peek() {
            Some('\'') | Some('"') => chars.next(),
            _ => None,
        };
        let mut word = String::new();
        let mut closed = quote.is_none();
        while let Some(&c) = chars.peek() {
            if let Some(q) = quote {
                chars.next();
                if c == q {
                    closed = true;
                    break;
                }
                if c == '$' || c == '`' || c == '\\' {
                    return Err("expansion and escapes are forbidden".into());
                }
                word.push(c);
            } else if c.is_whitespace() {
                break;
            } else {
                chars.next();
                if !c.is_ascii_alphanumeric() && !"_.:/@%+-".contains(c) {
                    return Err(format!("unsafe character '{c}'"));
                }
                word.push(c);
            }
        }
        if !closed {
            return Err("unterminated quote".into());
        }
        if word.is_empty() {
            return Err("empty literal".into());
        }
        out.push(word);
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
    }
    Ok(out)
}

pub struct Registry {
    path: PathBuf,
}
impl Registry {
    pub fn new(config: &Config) -> Self {
        Self {
            path: config.registry_file(),
        }
    }
    pub fn entries(&self) -> Vec<PathBuf> {
        fs::read_to_string(&self.path)
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(PathBuf::from)
            .collect()
    }
    pub fn contains(&self, path: &Path) -> bool {
        self.entries().iter().any(|p| p == path)
    }
    pub fn add(&self, path: &Path) -> Result<(), String> {
        if self.contains(path) {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut entries = self.entries();
        entries.push(path.to_owned());
        self.write(&entries)
    }
    pub fn remove(&self, path: &Path) -> Result<bool, String> {
        let mut entries = self.entries();
        let before = entries.len();
        entries.retain(|p| p != path);
        if before == entries.len() {
            return Ok(false);
        }
        self.write(&entries)?;
        Ok(true)
    }
    pub fn prune(&self) -> Result<Vec<PathBuf>, String> {
        let entries = self.entries();
        let removed: Vec<_> = entries.iter().filter(|p| !p.is_dir()).cloned().collect();
        let kept: Vec<_> = entries.into_iter().filter(|p| p.is_dir()).collect();
        self.write(&kept)?;
        Ok(removed)
    }
    fn write(&self, entries: &[PathBuf]) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = entries
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        fs::write(
            &self.path,
            if text.is_empty() {
                text
            } else {
                format!("{text}\n")
            },
        )
        .map_err(|e| e.to_string())
    }
}

pub const PROJECT_CONFIG_TEMPLATE: &str = r#"# .manul.conf — safe per-project skill config
SKILL_GROUPS=()
#EXTRA_SKILLS=("gh:owner/repo|skills/my-skill")
#TARGETS=(claude-code agents)
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_literals() {
        let c = parse("SKILL_GROUPS=(base 'kmp')\nEXTRA_SKILLS+=(\"gh:o/r|x\")\nTARGETS=(agents)")
            .unwrap();
        assert_eq!(c.groups, vec!["base", "kmp"]);
        assert_eq!(c.targets, vec!["agents"]);
    }
    #[test]
    fn rejects_execution() {
        assert!(parse("SKILL_GROUPS=($(touch /tmp/oops))").is_err());
        assert!(parse("echo bad").is_err());
    }
    #[test]
    fn comments_and_hashes_in_quotes_are_distinct() {
        let c = parse("EXTRA_SKILLS=(\"gh:o/r|skills/a#b\") # comment").unwrap();
        assert_eq!(c.skills, vec!["gh:o/r|skills/a#b"]);
    }
    #[test]
    fn explicit_targets_replace_defaults_and_append() {
        let c = parse("TARGETS=(claude-code)\nTARGETS+=(agents)").unwrap();
        assert_eq!(c.targets, vec!["claude-code", "agents"]);
    }
    #[test]
    fn rejects_expansions_backticks_escapes_and_unknown_variables() {
        for text in [
            "EXTRA_SKILLS=(\"$HOME\")",
            "EXTRA_SKILLS=('`id`')",
            r#"EXTRA_SKILLS=("a\\b")"#,
            "OTHER=(base)",
            "TARGETS=('unterminated)",
        ] {
            assert!(parse(text).is_err(), "accepted {text}");
        }
    }
    #[test]
    fn registry_roundtrip_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        let registry = Registry::new(&config);
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        registry.add(&project).unwrap();
        registry.add(&project).unwrap();
        assert_eq!(registry.entries(), vec![project.clone()]);
        assert!(registry.remove(&project).unwrap());
        assert!(!registry.remove(&project).unwrap());
    }
}
