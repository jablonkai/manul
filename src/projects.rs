use crate::app::paths::write_atomic;
use crate::config::Config;
use crate::skills;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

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
            targets: vec!["claude-code".into(), "universal".into()],
        }
    }
}

/// Finds the nearest `.manul.conf` root at or above `start`, searching only
/// inside the (canonical) home directory: a start path outside `$HOME`, or an
/// unresolvable `$HOME`, finds nothing, so a `.manul.conf` in a shared
/// directory such as `/tmp` is never picked up.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    let home = crate::config::home_dir().ok()?.canonicalize().ok()?;
    find_root_within(start, &home)
}

fn find_root_within(start: &Path, home: &Path) -> Option<PathBuf> {
    let dir = start.canonicalize().ok()?;
    if !dir.starts_with(home) {
        return None;
    }
    nearest_root(dir, Some(home))
}

/// Walks up from the canonical `dir` to the first directory holding a
/// `.manul.conf`, stopping after `stop` (when given) or the filesystem root.
fn nearest_root(mut dir: PathBuf, stop: Option<&Path>) -> Option<PathBuf> {
    loop {
        if is_project_conf(&dir.join(".manul.conf")) {
            return Some(dir);
        }
        if stop == Some(dir.as_path()) || !dir.pop() {
            return None;
        }
    }
}

/// Whether `path` is a regular file itself: [`load`] never follows a symlink,
/// so a symlinked `.manul.conf` does not make a project.
pub(crate) fn is_project_conf(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}

/// Largest `.manul.conf` manul reads. The file is untrusted, and a real one
/// is a few lines, so anything bigger is refused instead of buffered.
pub const MAX_PROJECT_CONF_BYTES: u64 = 64 * 1024;

pub fn load(root: &Path) -> Result<ProjectConfig, String> {
    let path = root.join(".manul.conf");
    let text = read_capped(&path, MAX_PROJECT_CONF_BYTES)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads at most `max` bytes of UTF-8 text, failing (rather than truncating)
/// when the file is larger, so the size limit never depends on a separate,
/// racy metadata check. Only a regular file is read: on Unix the open neither
/// follows a symlink nor blocks (a FIFO or terminal would otherwise hang the
/// run), and the opened handle itself is checked before any read.
pub(crate) fn read_capped(path: &Path, max: u64) -> Result<String, String> {
    use std::io::Read;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("not a regular file".to_owned());
    }
    let mut bytes = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err(format!("file is larger than {max} bytes"));
    }
    String::from_utf8(bytes).map_err(|_| "stream did not contain valid UTF-8".to_owned())
}

pub fn parse(text: &str) -> Result<ProjectConfig, String> {
    let mut out = ProjectConfig::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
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
            "TARGETS" => &mut out.targets,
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
const ADJACENT_QUOTE: &str =
    "quoted and unquoted text must be separated by whitespace (Bash would join them)";
fn parse_literals(rhs: &str) -> Result<Vec<String>, String> {
    let body = if rhs.starts_with('(') && rhs.ends_with(')') {
        &rhs[1..rhs.len() - 1]
    } else if rhs.starts_with('(') {
        return Err("unclosed array; each array must be on one line".into());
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
                if c.is_control() {
                    return Err("control characters are forbidden".into());
                }
                word.push(c);
            } else if c.is_whitespace() {
                break;
            } else {
                chars.next();
                if c == '\'' || c == '"' {
                    return Err(ADJACENT_QUOTE.into());
                }
                if !c.is_ascii_alphanumeric() && !"_.:/@%+-".contains(c) {
                    return Err(format!("unsafe character '{c}'"));
                }
                word.push(c);
            }
        }
        if !closed {
            return Err("unterminated quote".into());
        }
        if quote.is_some() && chars.peek().is_some_and(|c| !c.is_whitespace()) {
            return Err(ADJACENT_QUOTE.into());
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

/// Guards an exclusive OS advisory lock (`File::lock`) on a lock file (the
/// registry's, or `config.toml.lock` while `manul brew` saves), held for the duration of a read-modify-write cycle. A
/// concurrent `manul` process attempting the same cycle blocks until this
/// guard drops. The kernel releases the lock when its holder exits, even on a
/// crash or SIGKILL, so a leftover lock file never blocks later runs. The file
/// itself is kept: unlinking it would let two processes lock different inodes.
pub(crate) struct LockGuard {
    _file: fs::File,
}
pub(crate) fn acquire_lock(path: &Path) -> Result<LockGuard, String> {
    acquire_lock_within(path, Duration::from_secs(10))
}
fn acquire_lock_within(path: &Path, timeout: Duration) -> Result<LockGuard, String> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let deadline = Instant::now() + timeout;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(LockGuard { _file: file }),
            Err(fs::TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(format!("timed out waiting for lock: {}", path.display()));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(fs::TryLockError::Error(e)) => return Err(format!("{}: {e}", path.display())),
        }
    }
}

/// Rejects paths that cannot round-trip through the newline-delimited,
/// whitespace-trimmed registry file: non-UTF-8 paths, paths containing
/// control characters (a newline would split one path into two entries),
/// and paths with leading or trailing whitespace.
pub fn check_registrable(path: &Path) -> Result<(), String> {
    let Some(text) = path.to_str() else {
        return Err(format!(
            "error: cannot register non-UTF-8 path: {}",
            skills::escape_control(&path.to_string_lossy())
        ));
    };
    if text.chars().any(char::is_control) {
        return Err(format!(
            "error: cannot register path containing control characters: {}",
            skills::escape_control(text)
        ));
    }
    if text.trim() != text {
        return Err(format!(
            "error: cannot register path with leading or trailing whitespace: '{text}'"
        ));
    }
    Ok(())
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
    pub fn entries(&self) -> Result<Vec<PathBuf>, String> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .map(PathBuf::from)
                .collect()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(format!("{}: {e}", self.path.display())),
        }
    }
    pub fn contains(&self, path: &Path) -> Result<bool, String> {
        Ok(self.entries()?.iter().any(|p| p == path))
    }
    pub fn add(&self, path: &Path) -> Result<(), String> {
        check_registrable(path)?;
        self.ensure_dir()?;
        self.with_lock(|| {
            let mut entries = self.entries()?;
            if entries.iter().any(|p| p == path) {
                return Ok(());
            }
            entries.push(path.to_owned());
            self.write(&entries)
        })
    }
    pub fn remove(&self, path: &Path) -> Result<bool, String> {
        self.ensure_dir()?;
        self.with_lock(|| {
            let mut entries = self.entries()?;
            let before = entries.len();
            entries.retain(|p| p != path);
            if before == entries.len() {
                return Ok(false);
            }
            self.write(&entries)?;
            Ok(true)
        })
    }
    /// Registered paths that [`Registry::prune`] would remove. Only reads:
    /// nothing is locked, created or written.
    pub fn missing(&self) -> Result<Vec<PathBuf>, String> {
        let mut entries = self.entries()?;
        entries.retain(|p| !p.is_dir());
        Ok(entries)
    }
    pub fn prune(&self) -> Result<Vec<PathBuf>, String> {
        self.ensure_dir()?;
        self.with_lock(|| {
            let entries = self.entries()?;
            let removed: Vec<_> = entries.iter().filter(|p| !p.is_dir()).cloned().collect();
            let kept: Vec<_> = entries.into_iter().filter(|p| p.is_dir()).collect();
            self.write(&kept)?;
            Ok(removed)
        })
    }
    fn ensure_dir(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn lock_path(&self) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(".lock");
        PathBuf::from(name)
    }
    fn with_lock<T>(&self, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let _guard = acquire_lock(&self.lock_path())?;
        f()
    }
    /// Replaces the registry atomically, keeping a symlinked registry file
    /// (e.g. in a dotfiles checkout) a symlink and its permissions unchanged.
    fn write(&self, entries: &[PathBuf]) -> Result<(), String> {
        let text = entries
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("\n");
        let text = if text.is_empty() {
            text
        } else {
            format!("{text}\n")
        };
        write_atomic(&self.path, text.as_bytes())
            .map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

/// The pre-commit configuration a project must declare before `manul project
/// hooks` will install its Git hooks.
pub const PRE_COMMIT_CONFIG: &str = ".pre-commit-config.yaml";

/// Arguments passed to `pre-commit` (run with the project as its working
/// directory). Deliberately fixed: no `--overwrite` (pre-commit keeps its
/// legacy-hook migration), no `autoupdate`, and no global
/// `init.templateDir`/`core.hooksPath` changes. No project-derived value is
/// ever appended, so nothing can be turned into an option.
pub const PRE_COMMIT_INSTALL_ARGS: [&str; 2] = ["install", "--install-hooks"];

/// Why a registered project cannot have its hooks installed, or `None` when
/// it is eligible. Only inspects the filesystem; never reads or runs the
/// pre-commit configuration itself.
pub fn hooks_skip_reason(root: &Path) -> Option<String> {
    if !root.is_dir() {
        return Some("missing directory (run 'manul project prune')".into());
    }
    if !root.join(PRE_COMMIT_CONFIG).is_file() {
        return Some(format!("no {PRE_COMMIT_CONFIG}"));
    }
    None
}

/// Project-root files that declare mise-managed tool versions. Only their
/// presence is checked; manul never reads, sources or rewrites them.
pub const MISE_CONFIG_FILES: [&str; 3] = ["mise.toml", ".mise.toml", ".tool-versions"];

/// Arguments passed to `mise` (run with the project as its working
/// directory). Deliberately fixed: never `upgrade` or `use`, which would
/// change or bypass the project's version declarations, and no
/// project-derived value is ever appended, so nothing can become an option.
pub const MISE_INSTALL_ARGS: [&str; 1] = ["install"];

/// Why a registered project is not eligible for `mise install`, or `None`
/// when it declares tool versions in one of [`MISE_CONFIG_FILES`].
pub fn mise_skip_reason(root: &Path) -> Option<String> {
    if !root.is_dir() {
        return Some("missing directory (run 'manul project prune')".into());
    }
    if MISE_CONFIG_FILES
        .iter()
        .any(|name| root.join(name).is_file())
    {
        return None;
    }
    Some("no mise.toml, .mise.toml or .tool-versions".into())
}

/// Tracked-file entries of `git status --porcelain` (v1) output: untracked
/// (`??`) and ignored (`!!`) lines are dropped, as is anything blank.
pub fn tracked_status_entries(porcelain: &str) -> Vec<String> {
    porcelain
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| !line.starts_with("??") && !line.starts_with("!!"))
        .map(str::to_owned)
        .collect()
}

/// Tracked-file status entries present `after` a command that were not
/// present `before` it, in `after` order. An entry whose status letters
/// changed (for example ` M` to `MM`) counts as a new change.
pub fn unexpected_tracked_changes(before: &str, after: &str) -> Vec<String> {
    let before = tracked_status_entries(before);
    tracked_status_entries(after)
        .into_iter()
        .filter(|entry| !before.contains(entry))
        .collect()
}

/// Resolves the registered project that `start` (an existing directory)
/// belongs to: `start` itself when registered, otherwise its nearest
/// `.manul.conf` root when that is registered.
pub fn registered_root(start: &Path, registered: &[PathBuf]) -> Option<PathBuf> {
    let start = start.canonicalize().ok()?;
    if registered.contains(&start) {
        return Some(start);
    }
    // Only explicitly registered roots are accepted, so this lookup need not
    // be confined to $HOME like auto-discovery via [`find_root`].
    nearest_root(start, None).filter(|root| registered.contains(root))
}

pub const PROJECT_CONFIG_TEMPLATE: &str = r#"# .manul.conf — safe per-project skill config
SKILL_GROUPS=()
#EXTRA_SKILLS=("owner/repo|skills/my-skill")
#TARGETS=(claude-code universal)
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pre_commit_install_never_overwrites_or_updates() {
        assert_eq!(PRE_COMMIT_INSTALL_ARGS, ["install", "--install-hooks"]);
        assert!(!PRE_COMMIT_INSTALL_ARGS.contains(&"--overwrite"));
    }
    #[test]
    fn hooks_require_directory_and_pre_commit_config() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            hooks_skip_reason(&dir.path().join("gone")).unwrap(),
            "missing directory (run 'manul project prune')"
        );
        assert_eq!(
            hooks_skip_reason(dir.path()).unwrap(),
            "no .pre-commit-config.yaml"
        );
        fs::create_dir(dir.path().join(PRE_COMMIT_CONFIG)).unwrap();
        assert!(hooks_skip_reason(dir.path()).is_some());
        fs::remove_dir(dir.path().join(PRE_COMMIT_CONFIG)).unwrap();
        fs::write(dir.path().join(PRE_COMMIT_CONFIG), "repos: []\n").unwrap();
        assert_eq!(hooks_skip_reason(dir.path()), None);
    }
    #[test]
    fn mise_install_never_upgrades_or_changes_declarations() {
        assert_eq!(MISE_INSTALL_ARGS, ["install"]);
    }
    #[test]
    fn mise_requires_directory_and_a_supported_config_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            mise_skip_reason(&dir.path().join("gone")).unwrap(),
            "missing directory (run 'manul project prune')"
        );
        assert_eq!(
            mise_skip_reason(dir.path()).unwrap(),
            "no mise.toml, .mise.toml or .tool-versions"
        );
        // Unsupported names and directories do not count.
        fs::write(dir.path().join("mise.local.toml"), "").unwrap();
        fs::create_dir(dir.path().join("mise.toml")).unwrap();
        assert!(mise_skip_reason(dir.path()).is_some());
        for name in MISE_CONFIG_FILES {
            let project = tempfile::tempdir().unwrap();
            fs::write(project.path().join(name), "").unwrap();
            assert_eq!(mise_skip_reason(project.path()), None, "{name}");
        }
    }
    #[test]
    fn tracked_status_entries_ignore_untracked_and_ignored_files() {
        let porcelain = " M src/lib.rs\n?? new.txt\n!! target/\nA  added.rs\n\n";
        assert_eq!(
            tracked_status_entries(porcelain),
            vec![" M src/lib.rs", "A  added.rs"]
        );
    }
    #[test]
    fn unexpected_tracked_changes_reports_only_new_entries() {
        assert!(unexpected_tracked_changes("", "").is_empty());
        assert!(unexpected_tracked_changes(" M a\n", " M a\n").is_empty());
        assert!(unexpected_tracked_changes("", "?? lockfile\n").is_empty());
        assert_eq!(
            unexpected_tracked_changes(" M a\n", " M a\n M mise.toml\n D b\n"),
            vec![" M mise.toml", " D b"]
        );
        // A changed status for an already-dirty file is reported.
        assert_eq!(unexpected_tracked_changes(" M a\n", "MM a\n"), vec!["MM a"]);
        // Changes that disappear are not unexpected.
        assert!(unexpected_tracked_changes(" M a\n", "").is_empty());
    }
    #[test]
    fn find_root_stays_inside_home() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let home = base.join("home");
        let project = home.join("project");
        let sub = project.join("src");
        let outside = base.join("shared/x");
        fs::create_dir_all(&sub).unwrap();
        fs::create_dir_all(&outside).unwrap();
        // A .manul.conf above $HOME is never reached from inside it.
        fs::write(base.join(".manul.conf"), "").unwrap();
        assert_eq!(find_root_within(&sub, &home), None);
        // Nor from a start path outside $HOME, even though it exists there.
        assert_eq!(find_root_within(&outside, &home), None);
        fs::write(project.join(".manul.conf"), "").unwrap();
        assert_eq!(find_root_within(&sub, &home), Some(project.clone()));
        assert_eq!(find_root_within(&project, &home), Some(project));
        fs::write(home.join(".manul.conf"), "").unwrap();
        assert_eq!(find_root_within(&home, &home), Some(home));
    }
    #[cfg(unix)]
    #[test]
    fn symlinked_manul_conf_is_not_a_project_root() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let project = home.join("project");
        fs::create_dir(&project).unwrap();
        fs::write(home.join("real.conf"), "").unwrap();
        std::os::unix::fs::symlink(home.join("real.conf"), project.join(".manul.conf")).unwrap();
        assert_eq!(find_root_within(&project, &home), None);
        // The search continues to a parent with a regular file.
        fs::write(home.join(".manul.conf"), "").unwrap();
        assert_eq!(find_root_within(&project, &home), Some(home));
    }
    #[test]
    fn registered_root_requires_registration() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let sub = root.join("src");
        fs::create_dir(&sub).unwrap();
        assert_eq!(registered_root(&root, &[]), None);
        let registered = vec![root.clone()];
        assert_eq!(registered_root(&root, &registered), Some(root.clone()));
        // A subdirectory resolves only through a registered .manul.conf root.
        assert_eq!(registered_root(&sub, &registered), None);
        fs::write(root.join(".manul.conf"), "SKILL_GROUPS=()\n").unwrap();
        assert_eq!(registered_root(&sub, &registered), Some(root));
    }
    #[test]
    fn accepts_literals() {
        let c = parse("SKILL_GROUPS=(base 'kmp')\nEXTRA_SKILLS+=(\"o/r|x\")\nTARGETS=(agents)")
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
        let c = parse("EXTRA_SKILLS=(\"o/r|skills/a#b\") # comment").unwrap();
        assert_eq!(c.skills, vec!["o/r|skills/a#b"]);
    }
    #[test]
    fn explicit_targets_replace_defaults_and_append() {
        let c = parse("TARGETS=(claude-code)\nTARGETS+=(agents)").unwrap();
        assert_eq!(c.targets, vec!["claude-code", "agents"]);
    }
    #[test]
    fn appended_targets_extend_the_defaults() {
        let c = parse("TARGETS+=(kiro-cli)\nTARGETS+=(kilo)").unwrap();
        assert_eq!(
            c.targets,
            vec!["claude-code", "universal", "kiro-cli", "kilo"]
        );
        // A later plain assignment still replaces everything before it.
        let c = parse("TARGETS+=(kiro-cli)\nTARGETS=(kilo)").unwrap();
        assert_eq!(c.targets, vec!["kilo"]);
    }
    #[test]
    fn rejects_expansions_backticks_escapes_and_unknown_variables() {
        for text in [
            "EXTRA_SKILLS=(\"$HOME\")",
            "EXTRA_SKILLS=('`id`')",
            r#"EXTRA_SKILLS=("a\\b")"#,
            "OTHER=(base)",
            "TARGETS=('unterminated)",
            "TARGETS=(agents",
        ] {
            assert!(parse(text).is_err(), "accepted {text}");
        }
    }
    #[test]
    fn rejects_control_characters_in_quoted_literals() {
        for text in [
            "EXTRA_SKILLS=(\"o/r|x\" \"\u{1b}[2K\r  extra skills: (none)\")",
            "SKILL_GROUPS=('base\u{1b}[8m')",
            "TARGETS=(\"agents\u{7}\")",
            "SKILL_GROUPS=(\"a\tb\")",
            "SKILL_GROUPS=('\u{9b}2K')",
            "SKILL_GROUPS=(\"a\u{0}\")",
        ] {
            let err = parse(text).expect_err(text);
            assert!(err.contains("control characters"), "{text:?}: {err}");
        }
        // Unquoted control characters were already rejected as unsafe.
        assert!(parse("SKILL_GROUPS=(base\u{1b}[2K)").is_err());
    }
    #[test]
    fn registry_rejects_paths_that_cannot_round_trip() {
        // GitHub issue #256: a newline in a path used to register a second,
        // attacker-chosen entry.
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        let registry = Registry::new(&config);
        for bad in [
            "/home/u/x\n/tmp/evil",
            "/home/u/x\r",
            "/home/u/\u{1b}[2K",
            "/home/u/x ",
        ] {
            let err = registry.add(Path::new(bad)).expect_err(bad);
            assert!(err.starts_with("error: cannot register"), "{bad:?}: {err}");
            assert!(!err.contains('\n') && !err.contains('\u{1b}'), "{err}");
        }
        assert!(registry.entries().unwrap().is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let path = Path::new(std::ffi::OsStr::from_bytes(b"/home/u/\xff"));
            let err = registry.add(path).unwrap_err();
            assert!(err.contains("non-UTF-8"), "{err}");
        }
        assert!(check_registrable(Path::new("/home/u/my project")).is_ok());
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
        assert_eq!(registry.entries().unwrap(), vec![project.clone()]);
        assert!(registry.remove(&project).unwrap());
        assert!(!registry.remove(&project).unwrap());
    }
    #[test]
    fn concurrent_writers_do_not_lose_each_others_entries() {
        const WRITERS: usize = 8;
        const ADDS: usize = 3;
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        let start = std::sync::Barrier::new(WRITERS);
        thread::scope(|scope| {
            for writer in 0..WRITERS {
                let (start, config) = (&start, &config);
                scope.spawn(move || {
                    let registry = Registry::new(config);
                    start.wait();
                    for n in 0..ADDS {
                        registry
                            .add(Path::new(&format!("/project-{writer}-{n}")))
                            .unwrap();
                    }
                });
            }
        });
        let mut entries = Registry::new(&config).entries().unwrap();
        entries.sort();
        let expected: Vec<PathBuf> = (0..WRITERS)
            .flat_map(|writer| (0..ADDS).map(move |n| format!("/project-{writer}-{n}").into()))
            .collect();
        assert_eq!(entries, expected);
    }
    #[test]
    fn sequential_writers_do_not_lose_each_others_entries() {
        // Two independent `Registry` handles pointing at the same file,
        // standing in for two concurrent manul processes. Each performs its
        // own read-modify-write cycle; the second must still see the first's
        // addition rather than clobbering it with a stale read.
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        let writer_a = Registry::new(&config);
        let writer_b = Registry::new(&config);
        let project_a = temp.path().join("a");
        let project_b = temp.path().join("b");
        fs::create_dir(&project_a).unwrap();
        fs::create_dir(&project_b).unwrap();

        writer_a.add(&project_a).unwrap();
        writer_b.add(&project_b).unwrap();

        let mut entries = writer_a.entries().unwrap();
        entries.sort();
        let mut expected = vec![project_a, project_b];
        expected.sort();
        assert_eq!(entries, expected);
    }
    #[test]
    fn write_is_atomic_via_temp_file_and_rename() {
        // The registry file must never be observed empty or partially
        // written: `write` builds the new contents in a sibling temp file
        // and only becomes visible via a single atomic rename.
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        let registry = Registry::new(&config);
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        registry.add(&project).unwrap();

        let mut dir_entries: Vec<_> = fs::read_dir(&config.config_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        dir_entries.sort();
        // No leftover temp file after the operation completes; only the
        // final registry file and the (unlocked) lock file remain.
        assert_eq!(
            dir_entries,
            vec![
                std::ffi::OsString::from("projects"),
                std::ffi::OsString::from("projects.lock"),
            ]
        );
        assert_eq!(
            fs::read_to_string(config.registry_file()).unwrap(),
            format!("{}\n", project.display())
        );
    }
    #[cfg(unix)]
    #[test]
    fn write_keeps_a_symlinked_registry_and_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        fs::create_dir(&config.config_dir).unwrap();
        let target = temp.path().join("dotfiles-projects");
        fs::write(&target, "/kept\n").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
        let link = config.registry_file();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        Registry::new(&config).add(Path::new("/added")).unwrap();

        assert_eq!(fs::read_link(&link).unwrap(), target);
        assert_eq!(fs::read_to_string(&target).unwrap(), "/kept\n/added\n");
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
    #[test]
    fn entries_reports_read_errors_instead_of_empty_registry() {
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        fs::create_dir_all(&config.config_dir).unwrap();
        // Invalid UTF-8 must surface as an error, not a silently empty registry.
        fs::write(config.registry_file(), [0xff, 0xfe, 0xfd]).unwrap();
        let registry = Registry::new(&config);
        assert!(registry.entries().is_err());
    }
    #[test]
    fn leftover_lock_file_without_holder_does_not_block() {
        let temp = tempfile::tempdir().unwrap();
        let config = Config {
            config_dir: temp.path().join("config"),
            ..Config::default()
        };
        fs::create_dir_all(&config.config_dir).unwrap();
        let registry = Registry::new(&config);
        // A lock file left behind by a crashed process, with no holder.
        fs::write(registry.lock_path(), "stale").unwrap();
        let project = temp.path().join("project");
        fs::create_dir(&project).unwrap();
        let start = Instant::now();
        registry.add(&project).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(registry.entries().unwrap(), vec![project]);
    }
    #[test]
    fn held_lock_times_out_and_is_released_on_drop() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("projects.lock");
        let held = acquire_lock(&path).unwrap();
        let err = acquire_lock_within(&path, Duration::from_millis(100))
            .err()
            .unwrap();
        assert!(err.contains("timed out waiting for lock"), "{err}");
        drop(held);
        assert!(acquire_lock_within(&path, Duration::from_millis(100)).is_ok());
    }
    #[test]
    fn rejects_adjacent_quoted_and_unquoted_words() {
        for text in [
            "EXTRA_SKILLS=(\"o/r|skills/x\"@v1.2.0)",
            "EXTRA_SKILLS=(\"a\"b)",
            "EXTRA_SKILLS=(a\"b\")",
            "EXTRA_SKILLS=('a'\"b\")",
            "EXTRA_SKILLS=(a'b')",
            "EXTRA_SKILLS=\"a\"b",
        ] {
            let err = parse(text).unwrap_err();
            assert!(err.contains("separated by whitespace"), "{text}: {err}");
        }
        let c = parse("EXTRA_SKILLS=(\"a\" b 'c'\t\"d\")").unwrap();
        assert_eq!(c.skills, vec!["a", "b", "c", "d"]);
    }
    #[test]
    fn strips_leading_bom() {
        let c = parse("\u{feff}SKILL_GROUPS=(base)\n").unwrap();
        assert_eq!(c.groups, vec!["base"]);
        // Only a leading BOM is tolerated.
        assert!(parse("SKILL_GROUPS=(base)\n\u{feff}TARGETS=(agents)").is_err());
    }
    #[test]
    fn multi_line_arrays_are_rejected_clearly() {
        let err = parse("SKILL_GROUPS=(\n  base\n)").unwrap_err();
        assert!(err.contains("one line"), "{err}");
    }

    #[test]
    fn shell_syntax_never_parses() {
        for text in [
            "EXTRA_SKILLS=($(touch /tmp/pwned))",
            "EXTRA_SKILLS=(\"$(id)\")",
            "EXTRA_SKILLS=(`id`)",
            "EXTRA_SKILLS=('a\\'b')",
            "EXTRA_SKILLS=(a;id)",
            "EXTRA_SKILLS=(a|id)",
            "EXTRA_SKILLS=(a&&id)",
            "EXTRA_SKILLS=(a>out)",
            "EXTRA_SKILLS=(${HOME})",
            "EXTRA_SKILLS=(~/x)",
            "EXTRA_SKILLS=(*)",
            "EXTRA_SKILLS=(a'b')",
            "EXTRA_SKILLS=('a\u{7}')",
            "EXTRA_SKILLS=('')",
            "EXTRA_SKILLS=('unterminated)",
            "source ./evil.sh",
            "PATH=(/tmp)",
            "export EXTRA_SKILLS=(a)",
            "EXTRA_SKILLS=(a)\nrm -rf ~",
        ] {
            assert!(parse(text).is_err(), "accepted: {text:?}");
        }
    }

    /// Values the literal parser accepts are still untrusted: the skill and
    /// target resolution after it must drop every option-shaped or
    /// path-escaping entry instead of passing it on.
    #[test]
    fn adversarial_literals_are_rejected_at_resolution() {
        let c = parse(
            "SKILL_GROUPS=(--all ../x)\n\
             EXTRA_SKILLS=('gh:-o/r|x' 'gh:o/-r|x' 'gh:o/r|../../etc' 'gh:o/r|a/./b' \
             'gh:o/r|-x' 'gh:o/r|a@-v' 'gh:o/r|a@' android:--force android:.. \
             'gh:o/r|a@v1' file:/etc/passwd gh:o/r)\n\
             TARGETS=(../../x /abs --dir claude-code)\n",
        )
        .unwrap();
        let groups = std::collections::BTreeMap::new();
        let resolved = skills::resolve(&groups, &c.groups, &c.skills);
        assert_eq!(resolved.unknown_groups, ["--all", "../x"]);
        assert_eq!(resolved.android, Vec::<String>::new());
        assert_eq!(resolved.github.len(), 1, "{:?}", resolved.github);
        assert_eq!(resolved.github[0].path, "a");
        assert_eq!(resolved.github[0].version.as_deref(), Some("v1"));
        assert_eq!(resolved.warnings.len(), c.skills.len() - 1);

        let root = Path::new("/project");
        let (targets, warnings) = skills::skill_targets(&c.targets, root, true);
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].dir, Some(root.join(".claude/skills")));
        assert_eq!(warnings.len(), 3);
    }

    #[test]
    fn oversized_project_conf_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".manul.conf");
        let line = "EXTRA_SKILLS+=('gh:o/r|a')\n";
        let fits = line.repeat(MAX_PROJECT_CONF_BYTES as usize / line.len());
        fs::write(&path, &fits).unwrap();
        assert!(load(dir.path()).is_ok());

        let mut huge = "#".repeat(MAX_PROJECT_CONF_BYTES as usize);
        huge.push('\n');
        fs::write(&path, huge).unwrap();
        let err = load(dir.path()).unwrap_err();
        assert!(err.contains("larger than 65536 bytes"), "{err}");

        fs::write(&path, b"EXTRA_SKILLS=(\xff)").unwrap();
        assert!(load(dir.path()).unwrap_err().contains("UTF-8"));
    }

    #[cfg(unix)]
    #[test]
    fn non_regular_project_conf_is_refused_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".manul.conf");

        // A FIFO with no writer would block a plain open forever.
        use std::os::unix::ffi::OsStrExt;
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `c_path` is a valid NUL-terminated path for the call.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let err = load(dir.path()).unwrap_err();
        assert!(err.contains("not a regular file"), "{err}");

        // A symlink, even to a device, is never followed.
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/dev/null", &path).unwrap();
        assert!(load(dir.path()).is_err());

        // A directory is not a regular file either.
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(load(dir.path()).is_err());
    }
}
