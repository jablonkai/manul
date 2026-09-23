use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepConfig {
    pub id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub steps: Vec<StepConfig>,
    pub skill_targets: Vec<String>,
    pub agents: Vec<String>,
    pub enabled_groups: Vec<String>,
    pub extra_skills: Vec<String>,
    pub android_sdk_packages: Vec<String>,
    pub init_brew_formulas: Vec<String>,
    pub init_brew_casks: Vec<String>,
    pub rtk_agents: Vec<String>,
    pub pin_sha256: Vec<String>,
    pub flutter_dir: PathBuf,
    pub flutter_upgrade_mode: FlutterUpgradeMode,
    /// Optional Flutter channel selected before upgrading; empty leaves the
    /// SDK's current channel unchanged.
    pub flutter_channel: String,
    /// Optional exact Flutter SDK version `manul init` installs; empty means
    /// the manifest's latest stable release. Never used by the update step.
    pub flutter_version: String,
    pub source_repo: String,
    pub agents_path: String,
    pub claude_md_path: String,
    pub manul_repo: String,
    pub manul_install_path: PathBuf,
    pub groups: BTreeMap<String, Vec<String>>,
    pub brew_taps: Vec<String>,
    pub brew_brews: Vec<String>,
    pub brew_casks: Vec<String>,
    pub brew_mas: Vec<String>,
    pub brew_vscode: Vec<String>,
    pub brew_whalebrew: Vec<String>,
    pub legacy_brew_packages: Vec<String>,
    /// Cargo-installed binaries (`[cargo].tools`) the opt-in `cargo-tools`
    /// step installs and updates. Rustup components are out of scope.
    pub cargo_tools: Vec<String>,
    /// `[cargo].update_all`: also run `cargo install-update --all`.
    pub cargo_update_all: bool,
    /// Global npm packages (`[npm].tools`) the `npm-tools` step installs and
    /// updates one by one. Each entry is a registry spec such as
    /// `ctx7@latest` or `@playwright/cli@latest`.
    pub npm_tools: Vec<String>,
    /// Python CLI tools (`[uv].tools`) the `uv-tools` step installs with
    /// `uv tool install <spec>` and upgrades with `uv tool upgrade <name>`.
    /// Each entry is a PEP 508-style requirement such as `ruff` or
    /// `mkdocs[i18n]>=1.6,<2`.
    pub uv_tools: Vec<String>,
    /// `[xcode].version`: exact stable Xcode version the opt-in `xcode` step
    /// (and `manul init`) installs with xcodes. Empty disables Xcode
    /// management entirely.
    pub xcode_version: String,
    /// `[xcode].select`: also run `xcodes select <version>` (needs sudo).
    pub xcode_select: bool,
    /// `[xcode].runtimes`: simulator runtimes such as `iOS 26.0`, installed
    /// with `xcodes runtimes install "<runtime>"`.
    pub xcode_runtimes: Vec<String>,
    /// `[chezmoi].repo`: dotfiles repository `manul init` initializes with
    /// chezmoi when no chezmoi source directory exists yet. Empty disables
    /// the bootstrap (the opt-in `chezmoi` step still updates an existing
    /// source directory).
    pub chezmoi_repo: String,
    /// `[chezmoi].apply_on_init`: apply the managed state right after
    /// `manul init` initializes the repository (default true).
    pub chezmoi_apply_on_init: bool,
    /// `[chezmoi].run_scripts`: let chezmoi run the repository's scripts.
    /// Off by default, so `--exclude=scripts` is passed to apply/update.
    pub chezmoi_run_scripts: bool,
    pub config_dir: PathBuf,
}

/// How the `flutter` step upgrades the SDK. `Safe` (the default) keeps local
/// framework/engine changes; `Force` discards them via `--force`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FlutterUpgradeMode {
    #[default]
    Safe,
    Force,
}

impl FlutterUpgradeMode {
    /// Parses a `flutter_upgrade_mode` value strictly: only `"safe"` and
    /// `"force"` are accepted.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "safe" => Ok(Self::Safe),
            "force" => Ok(Self::Force),
            other => Err(format!(
                "invalid flutter_upgrade_mode '{other}' (expected \"safe\" or \"force\")"
            )),
        }
    }
    /// Arguments passed to `flutter` for the upgrade step.
    pub fn upgrade_args(self) -> &'static [&'static str] {
        match self {
            Self::Safe => &["upgrade"],
            Self::Force => &["upgrade", "--force"],
        }
    }
}

/// Validates a `flutter_channel` value. Empty means "leave the channel
/// unchanged". Otherwise the value is passed to `flutter channel` as a single
/// argument, so it must not look like an option and must only contain
/// `[A-Za-z0-9._-]`.
pub fn validate_flutter_channel(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Ok(());
    }
    if value.starts_with('-') {
        return Err(format!(
            "invalid flutter_channel '{value}' (must not start with '-')"
        ));
    }
    if !value
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(format!(
            "invalid flutter_channel '{value}' (allowed characters: A-Z a-z 0-9 . _ -)"
        ));
    }
    Ok(())
}

/// Validates a `flutter_version` value. Empty means "latest stable".
/// Otherwise it is matched literally against the release manifest's
/// `version` field, so it must not look like an option and must only contain
/// `[A-Za-z0-9._+-]` (e.g. `3.24.3`, `3.27.0-0.1.pre`, `v1.12.13+hotfix.9`).
pub fn validate_flutter_version(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Ok(());
    }
    if value.starts_with('-') {
        return Err(format!(
            "invalid flutter_version '{value}' (must not start with '-')"
        ));
    }
    if value.len() > 64
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
    {
        return Err(format!(
            "invalid flutter_version '{value}' (allowed characters: A-Z a-z 0-9 . _ + -, max 64)"
        ));
    }
    Ok(())
}

/// Parses an exact stable Xcode version (`MAJOR.MINOR` or
/// `MAJOR.MINOR.PATCH`, ASCII digits only, at most 4 digits per component)
/// into a comparable `[major, minor, patch]` key; `26.0` and `26.0.0` are
/// equal. Beta/RC/prerelease strings, whitespace, and anything that could be
/// read as an option are rejected by construction.
pub fn xcode_version_key(value: &str) -> Option<[u32; 3]> {
    let parts: Vec<&str> = value.split('.').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    let mut key = [0; 3];
    for (slot, part) in key.iter_mut().zip(&parts) {
        if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    Some(key)
}

/// Validates an Xcode version from `[xcode].version` or a project
/// `.xcode-version` file (see [`xcode_version_key`]).
pub fn validate_xcode_version(value: &str) -> Result<(), String> {
    xcode_version_key(value).map(|_| ()).ok_or_else(|| {
        format!(
            "invalid Xcode version '{value}' (expected an exact stable version such as \"26.0\" or \"16.4.1\"; beta, RC and prerelease versions are not allowed)"
        )
    })
}

/// Simulator platforms accepted in `[xcode].runtimes`.
pub const XCODE_RUNTIME_PLATFORMS: &[&str] = &["iOS", "watchOS", "tvOS", "visionOS"];

/// Validates an `[xcode].runtimes` entry: exactly `<Platform> <version>`
/// separated by a single space, where the platform is one of
/// [`XCODE_RUNTIME_PLATFORMS`] (case-sensitive) and the version is an exact
/// stable version (e.g. `iOS 26.0`). Returns the platform and version key
/// for duplicate detection.
pub fn xcode_runtime_key(value: &str) -> Option<(&str, [u32; 3])> {
    let (platform, version) = value.split_once(' ')?;
    if !XCODE_RUNTIME_PLATFORMS.contains(&platform) {
        return None;
    }
    Some((platform, xcode_version_key(version)?))
}

/// Reads the contents of a project `.xcode-version` file as untrusted data:
/// exactly one non-empty line (surrounding whitespace and a trailing newline
/// are ignored) holding an exact stable Xcode version.
pub fn parse_xcode_version_file(text: &str) -> Result<String, String> {
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let version = lines
        .next()
        .ok_or_else(|| "empty file (expected one Xcode version)".to_string())?;
    if lines.next().is_some() {
        return Err("expected exactly one line with an Xcode version".into());
    }
    validate_xcode_version(version)?;
    Ok(version.to_owned())
}

/// Validates a chezmoi dotfiles repository from `[chezmoi].repo` or
/// `manul init --chezmoi-repo`, which is passed to `chezmoi init` as a single
/// argument. Accepted forms:
///
/// - `https://host[:port]/path` and `ssh://[user@]host[:port]/path`
/// - scp-like `user@host:path` (e.g. `git@github.com:owner/dotfiles.git`)
/// - chezmoi's GitHub shorthand `owner` or `owner/repo`
///
/// Leading `-`, whitespace, control and non-ASCII characters, other URL
/// schemes (`file://`, `http://`, ...) and git `<transport>::<address>`
/// forms are rejected, so the value can never be read as an option or select
/// a command-executing transport.
pub fn validate_chezmoi_repo(repo: &str) -> Result<(), String> {
    if valid_chezmoi_repo(repo) {
        Ok(())
    } else {
        Err(format!(
            "invalid chezmoi repository '{repo}' (expected https://host/path, ssh://[user@]host/path, user@host:path, or GitHub shorthand owner or owner/repo; no leading '-', whitespace or control characters)"
        ))
    }
}
fn valid_chezmoi_repo(repo: &str) -> bool {
    fn name(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 100
            && s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    }
    fn host(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 253
            && s.starts_with(|c: char| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
    }
    fn host_port(s: &str) -> bool {
        match s.split_once(':') {
            Some((h, port)) => {
                host(h)
                    && !port.is_empty()
                    && port.len() <= 5
                    && port.bytes().all(|b| b.is_ascii_digit())
            }
            None => host(s),
        }
    }
    fn path(s: &str) -> bool {
        !s.is_empty() && !s.starts_with('-') && !s.contains(':') && !s.contains('@')
    }
    if repo.is_empty()
        || repo.len() > 512
        || repo.starts_with('-')
        || repo.contains("::")
        || !repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._~:/@%+-".contains(c))
    {
        return false;
    }
    if let Some(rest) = repo.strip_prefix("https://") {
        return rest
            .split_once('/')
            .is_some_and(|(authority, p)| host_port(authority) && path(p));
    }
    if let Some(rest) = repo.strip_prefix("ssh://") {
        return rest.split_once('/').is_some_and(|(authority, p)| {
            let hp = match authority.split_once('@') {
                Some((user, hp)) => {
                    if !name(user) {
                        return false;
                    }
                    hp
                }
                None => authority,
            };
            host_port(hp) && path(p)
        });
    }
    if repo.contains("://") {
        return false;
    }
    if let Some((user, rest)) = repo.split_once('@') {
        return rest
            .split_once(':')
            .is_some_and(|(h, p)| name(user) && host(h) && path(p));
    }
    let segments: Vec<&str> = repo.split('/').collect();
    segments.len() <= 2 && segments.iter().all(|s| name(s))
}

/// Resolves `$HOME` to a trustworthy, absolute, non-root directory.
///
/// Never falls back to `/`: an unset, empty, relative, or root `HOME`
/// returns an error instead, so callers can refuse user-scoped
/// configuration, sync, init, and cleanup operations rather than silently
/// deriving destructive paths from the filesystem root.
pub fn home_dir() -> Result<PathBuf, String> {
    validate_home(env::var_os("HOME"))
}

/// Pure validation core of [`home_dir`], separated out so tests can exercise
/// every rejection case without mutating the process-wide `$HOME` variable
/// (which would race with other tests running in the same process).
fn validate_home(raw: Option<OsString>) -> Result<PathBuf, String> {
    let raw = raw
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "manul: $HOME is not set; refusing user-scoped operations".to_string())?;
    let path = PathBuf::from(raw);
    if !path.is_absolute() || path == Path::new("/") {
        return Err(format!(
            "manul: $HOME ('{}') is not a trustworthy home directory; refusing user-scoped operations",
            path.display()
        ));
    }
    Ok(path)
}

fn default_steps() -> Vec<StepConfig> {
    [
        ("self", true),
        ("chezmoi", false),
        ("brew-install", true),
        ("brew-update", true),
        ("brew-upgrade", true),
        ("brew-casks", false),
        ("brew-mas", true),
        ("brew-vscode", true),
        ("brew-whalebrew", true),
        ("android", true),
        ("android-skills", true),
        ("flutter", true),
        ("sdk", true),
        ("xcode", false),
        ("rust", true),
        ("cargo-tools", false),
        ("npm-tools", true),
        ("uv-tools", true),
        ("pipx", true),
        ("gh-ext", true),
        ("skills", true),
        ("projects", true),
        ("agents", true),
        ("claude-md", true),
        ("mo-clean", true),
        ("mo-optimize", true),
        ("cleanmymac-clean", true),
        ("cleanmymac-optimize", true),
        ("macos", true),
        ("brew-cleanup", false),
        ("brew-doctor", false),
        ("cleanup", false),
        ("mo-purge", false),
        ("cleanmymac-purge", false),
        ("mo-installer", false),
    ]
    .into_iter()
    .map(|(id, enabled)| StepConfig {
        id: id.to_owned(),
        enabled,
    })
    .collect()
}

impl Default for Config {
    fn default() -> Self {
        let mut c = Self {
            steps: default_steps(),
            skill_targets: vec!["claude-code", "antigravity", "common"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            agents: vec![
                "delegate-scout",
                "flutter-dev",
                "ios-macos-dev",
                "kmp-compose-dev",
                "skill-smith",
                "ultra-data",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            enabled_groups: Vec::new(),
            extra_skills: Vec::new(),
            android_sdk_packages: vec![
                "platform-tools",
                "emulator",
                "platforms/android-35",
                "build-tools/35.0.0",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            init_brew_formulas: vec![
                "node|node",
                "pipx|pipx",
                "uv|uv",
                "gh|gh",
                "mo|tw93/tap/mole",
                "opencode|opencode",
                "kilo|kilo-org/tap/kilo",
                "rtk|rtk",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            init_brew_casks: vec![
                "claude|claude-code",
                "copilot|copilot-cli",
                "codex|codex",
                "agy|antigravity-cli",
                "cursor-agent|cursor-cli",
                "kiro-cli|kiro-cli",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            rtk_agents: vec![
                "Claude Code|claude|--global --auto-patch",
                "Cursor|cursor-agent|--agent cursor --global --auto-patch",
                "OpenCode|opencode|--opencode --global --auto-patch",
                "Codex|codex|--codex --global",
                "Copilot|copilot|--copilot --global --auto-patch",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            pin_sha256: Vec::new(),
            flutter_dir: home_dir().unwrap_or_default().join("Utils/flutter"),
            flutter_upgrade_mode: FlutterUpgradeMode::Safe,
            flutter_channel: String::new(),
            flutter_version: String::new(),
            source_repo: "jablonkai/agent-tools".into(),
            agents_path: "agents".into(),
            claude_md_path: "instructions/CLAUDE.md".into(),
            manul_repo: "jablonkai/manul".into(),
            manul_install_path: PathBuf::from("/usr/local/bin/manul"),
            groups: BTreeMap::new(),
            brew_taps: Vec::new(),
            brew_brews: Vec::new(),
            brew_casks: Vec::new(),
            brew_mas: Vec::new(),
            brew_vscode: Vec::new(),
            brew_whalebrew: Vec::new(),
            legacy_brew_packages: Vec::new(),
            cargo_tools: Vec::new(),
            cargo_update_all: false,
            npm_tools: Vec::new(),
            uv_tools: Vec::new(),
            xcode_version: String::new(),
            xcode_select: false,
            xcode_runtimes: Vec::new(),
            chezmoi_repo: String::new(),
            chezmoi_apply_on_init: true,
            chezmoi_run_scripts: false,
            config_dir: env::var_os("MANUL_CONFIG_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| home_dir().unwrap_or_default().join(".config/manul")),
        };
        c.apply_str(
            include_str!("../config.local.toml"),
            "embedded config.local.toml",
        )
        .expect("embedded config must be valid");
        c
    }
}

impl Config {
    pub fn load() -> Result<Self, String> {
        if env::var_os("MANUL_CONFIG_DIR").is_none() {
            // config_dir is derived from $HOME below; refuse to load
            // user-scoped configuration from an unresolved home directory
            // instead of silently falling back to a path under `/`.
            home_dir()?;
        }
        Self::load_in(Self::default().config_dir)
    }

    /// Loads the built-in defaults layered with the user config in
    /// `config_dir`. Used by [`Config::load`] and to reload the configuration
    /// after `manul init` applied chezmoi-managed dotfiles.
    pub fn load_in(config_dir: PathBuf) -> Result<Self, String> {
        let mut c = Self {
            config_dir,
            ..Self::default()
        };
        let path = c.user_config();
        if path.is_file() {
            c.apply_file(&path)?;
        } else if c.config_dir.join("config.sh").is_file() {
            eprintln!(
                "manul: WARNING: legacy config at {} is no longer loaded — migrate it to {} ('manul config' creates a template)",
                c.config_dir.join("config.sh").display(),
                path.display()
            );
        }
        Ok(c)
    }

    pub fn user_config(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }
    /// Resolves the user config directory exactly as [`Config::load`] does
    /// (via `MANUL_CONFIG_DIR`, else `$HOME/.config/manul`), without parsing
    /// or strictly validating the config file itself. Used by commands that
    /// must keep working even when `config.toml` contains invalid TOML or an
    /// unknown key — `config` and `config --path` — so they don't depend on
    /// [`Config::load`]'s strict validation succeeding.
    pub fn resolve_config_dir() -> Result<PathBuf, String> {
        match env::var_os("MANUL_CONFIG_DIR") {
            Some(dir) => Ok(PathBuf::from(dir)),
            None => Ok(home_dir()?.join(".config/manul")),
        }
    }
    pub fn registry_file(&self) -> PathBuf {
        self.config_dir.join("projects")
    }

    pub fn apply_file(&mut self, path: &Path) -> Result<(), String> {
        let text =
            fs::read_to_string(path).map_err(|e| format!("manul: {}: {e}", path.display()))?;
        self.apply_str(&text, &path.display().to_string())
    }

    pub fn apply_str(&mut self, text: &str, source: &str) -> Result<(), String> {
        let (mut root, misplaced) =
            parse_recovering(text).map_err(|e| format!("manul: {source}: {e}"))?;
        for (key, value) in misplaced {
            root.insert(key, value);
        }
        for (key, value) in root {
            match key.as_str() {
                "steps" => {
                    let configured = steps(value, source)?;
                    self.steps = merge_steps(configured, &self.steps);
                }
                "skill_targets" => self.skill_targets = strings(value, source, &key)?,
                "agents" => self.agents = strings(value, source, &key)?,
                "enabled_groups" => self.enabled_groups = strings(value, source, &key)?,
                "extra_skills" => self.extra_skills = strings(value, source, &key)?,
                "android_sdk_packages" => self.android_sdk_packages = strings(value, source, &key)?,
                "init_brew_formulas" => self.init_brew_formulas = strings(value, source, &key)?,
                "init_brew_casks" => self.init_brew_casks = strings(value, source, &key)?,
                "rtk_agents" => self.rtk_agents = strings(value, source, &key)?,
                "pin_sha256" => self.pin_sha256 = pin_sha256_entries(value, source, &key)?,
                "flutter_dir" => self.flutter_dir = expand_home(string(value, source, &key)?),
                "flutter_upgrade_mode" => {
                    self.flutter_upgrade_mode =
                        FlutterUpgradeMode::parse(&string(value, source, &key)?)
                            .map_err(|e| format!("manul: {source}: {e}"))?
                }
                "flutter_channel" => {
                    let channel = string(value, source, &key)?;
                    validate_flutter_channel(&channel)
                        .map_err(|e| format!("manul: {source}: {e}"))?;
                    self.flutter_channel = channel;
                }
                "flutter_version" => {
                    let version = string(value, source, &key)?;
                    validate_flutter_version(&version)
                        .map_err(|e| format!("manul: {source}: {e}"))?;
                    self.flutter_version = version;
                }
                "source_repo" => self.source_repo = string(value, source, &key)?,
                "agents_path" => self.agents_path = string(value, source, &key)?,
                "claude_md_path" => self.claude_md_path = string(value, source, &key)?,
                "manul_repo" => self.manul_repo = string(value, source, &key)?,
                "manul_install_path" => {
                    self.manul_install_path = expand_home(string(value, source, &key)?)
                }
                "skill_groups" => apply_groups(&mut self.groups, value, false, source)?,
                "skill_groups_extra" => apply_groups(&mut self.groups, value, true, source)?,
                "brew" => self.apply_brew(value, source)?,
                "cargo" => self.apply_cargo(value, source)?,
                "npm" => self.apply_npm(value, source)?,
                "uv" => self.apply_uv(value, source)?,
                "xcode" => self.apply_xcode(value, source)?,
                "chezmoi" => self.apply_chezmoi(value, source)?,
                _ => return Err(format!("manul: {source}: unknown key '{key}'")),
            }
        }
        Ok(())
    }

    fn apply_brew(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [brew] must be a table"))?;
        for (key, value) in table {
            let values = strings(value.clone(), source, key)?;
            if values.iter().any(|v| !valid_brew_package(v)) {
                let bad = values.iter().find(|v| !valid_brew_package(v)).unwrap();
                return Err(format!(
                    "manul: {source}: invalid Homebrew package name '{bad}'"
                ));
            }
            match key.as_str() {
                "tap" | "taps" => self.brew_taps = values,
                "brews" | "formulas" => {
                    self.legacy_brew_packages.clear();
                    self.brew_brews = values;
                }
                "casks" => {
                    self.legacy_brew_packages.clear();
                    self.brew_casks = values;
                }
                "mas" => self.brew_mas = values,
                "vscode" => self.brew_vscode = values,
                "whalebrew" => self.brew_whalebrew = values,
                "packages" => {
                    self.brew_taps.clear();
                    self.brew_brews.clear();
                    self.brew_casks.clear();
                    self.legacy_brew_packages = values;
                }
                // Written by `save_brew` (src/app.rs) for legacy `packages`
                // entries whose Homebrew type (formula vs. cask) could not
                // be resolved from `brew info`. Unlike `packages`, this key
                // coexists with typed `brews`/`casks`/`taps` in the same
                // table and must not clear them — the whole point is to
                // retain an unresolved entry alongside already-typed ones
                // instead of guessing its type.
                "unresolved_packages" => {
                    self.legacy_brew_packages = values;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [brew]")),
            }
        }
        Ok(())
    }

    fn apply_cargo(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [cargo] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "tools" => {
                    let tools = strings(value.clone(), source, key)?;
                    let mut seen = std::collections::BTreeSet::new();
                    for tool in &tools {
                        if !valid_cargo_crate(tool) {
                            return Err(format!(
                                "manul: {source}: invalid Cargo crate name '{tool}' in [cargo].tools (must start with A-Z a-z 0-9; allowed characters: A-Z a-z 0-9 _ -; max 64)"
                            ));
                        }
                        if !seen.insert(tool.as_str()) {
                            return Err(format!(
                                "manul: {source}: duplicate Cargo crate '{tool}' in [cargo].tools"
                            ));
                        }
                    }
                    self.cargo_tools = tools;
                }
                "update_all" => {
                    self.cargo_update_all = value.as_bool().ok_or_else(|| {
                        format!("manul: {source}: 'update_all' in [cargo] expects a bool")
                    })?;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [cargo]")),
            }
        }
        Ok(())
    }

    fn apply_npm(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [npm] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "tools" => {
                    let tools = strings(value.clone(), source, key)?;
                    let mut seen = std::collections::BTreeSet::new();
                    for tool in &tools {
                        let name = npm_package_name(tool).ok_or_else(|| {
                            format!(
                                "manul: {source}: invalid npm package spec '{tool}' in [npm].tools (expected name, @scope/name, optionally followed by @version-or-tag; no leading '-', whitespace or control characters)"
                            )
                        })?;
                        if !seen.insert(name) {
                            return Err(format!(
                                "manul: {source}: duplicate npm package '{name}' in [npm].tools"
                            ));
                        }
                    }
                    self.npm_tools = tools;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [npm]")),
            }
        }
        Ok(())
    }

    fn apply_uv(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [uv] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "tools" => {
                    let tools = strings(value.clone(), source, key)?;
                    let mut seen = std::collections::BTreeSet::new();
                    for tool in &tools {
                        let name = uv_tool_name(tool).ok_or_else(|| {
                            format!(
                                "manul: {source}: invalid uv tool spec '{tool}' in [uv].tools (expected name, optionally name[extra,...], optionally followed by comma-separated version constraints such as ==1.2 or >=1,<2; no leading '-', whitespace, control characters, URLs or paths)"
                            )
                        })?;
                        let normalized = normalize_python_name(name);
                        if !seen.insert(normalized) {
                            return Err(format!(
                                "manul: {source}: duplicate uv tool '{name}' in [uv].tools"
                            ));
                        }
                    }
                    self.uv_tools = tools;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [uv]")),
            }
        }
        Ok(())
    }

    /// Applies the strictly validated `[xcode]` table. Apple credentials are
    /// deliberately not configurable here; xcodes prompts for them itself.
    fn apply_xcode(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [xcode] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "version" => {
                    let version = string(value.clone(), source, key)?;
                    if !version.is_empty() {
                        validate_xcode_version(&version)
                            .map_err(|e| format!("manul: {source}: [xcode].version: {e}"))?;
                    }
                    self.xcode_version = version;
                }
                "select" => {
                    self.xcode_select = value.as_bool().ok_or_else(|| {
                        format!("manul: {source}: 'select' in [xcode] expects a bool")
                    })?;
                }
                "runtimes" => {
                    let runtimes = strings(value.clone(), source, key)?;
                    let mut seen = std::collections::BTreeSet::new();
                    for runtime in &runtimes {
                        let parsed = xcode_runtime_key(runtime).ok_or_else(|| {
                            format!(
                                "manul: {source}: invalid runtime '{runtime}' in [xcode].runtimes (expected \"<Platform> <version>\" with one space, Platform one of {}, and an exact stable version such as \"iOS 26.0\")",
                                XCODE_RUNTIME_PLATFORMS.join(", ")
                            )
                        })?;
                        if !seen.insert(parsed) {
                            return Err(format!(
                                "manul: {source}: duplicate runtime '{runtime}' in [xcode].runtimes"
                            ));
                        }
                    }
                    self.xcode_runtimes = runtimes;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [xcode]")),
            }
        }
        Ok(())
    }

    /// Applies the strictly validated `[chezmoi]` table. Only the repository
    /// and two booleans are configurable; arbitrary chezmoi arguments are
    /// deliberately not exposed.
    fn apply_chezmoi(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [chezmoi] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "repo" => {
                    let repo = string(value.clone(), source, key)?;
                    if !repo.is_empty() {
                        validate_chezmoi_repo(&repo)
                            .map_err(|e| format!("manul: {source}: [chezmoi].repo: {e}"))?;
                    }
                    self.chezmoi_repo = repo;
                }
                "apply_on_init" => {
                    self.chezmoi_apply_on_init = value.as_bool().ok_or_else(|| {
                        format!("manul: {source}: 'apply_on_init' in [chezmoi] expects a bool")
                    })?;
                }
                "run_scripts" => {
                    self.chezmoi_run_scripts = value.as_bool().ok_or_else(|| {
                        format!("manul: {source}: 'run_scripts' in [chezmoi] expects a bool")
                    })?;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [chezmoi]")),
            }
        }
        Ok(())
    }
}

/// Parses `text`, tolerating the legacy malformed `[brew]` layout, and lifts
/// any recognized root-level keys that older manul versions mistakenly wrote
/// inside `[brew]` back out of that table. Returns the resulting root table
/// (with those keys already removed from `[brew]`) alongside the lifted
/// key/value pairs, so callers can both apply them (`apply_str`) and, when
/// rewriting the file on disk, physically move them back to the root instead
/// of discarding them (`save_brew` in app.rs).
fn parse_recovering(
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
/// Used by `save_brew` in app.rs to preserve them when it rewrites the file.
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

fn normalize_legacy_brew_toml(text: &str) -> Option<String> {
    let mut changed = false;
    let mut in_brew = false;
    let mut in_array = false;
    let mut lines = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();
        if !in_array && trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_brew = trimmed == "[brew]";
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

/// Labels the pinned-installer path (`install_script`/`install_script_args`
/// and the Flutter SDK zip pin) in src/app.rs actually recognizes for
/// `pin_sha256` entries ("label|sha256"). Keep in sync with the pin_label
/// literals used there so documentation and runtime support cannot drift.
const PIN_SHA256_LABELS: &[&str] = &["android", "gen-ai", "sdkman", "rustup", "flutter"];

fn pin_sha256_entries(value: toml::Value, source: &str, key: &str) -> Result<Vec<String>, String> {
    let entries = strings(value, source, key)?;
    for entry in &entries {
        match entry.split_once('|') {
            Some((label, _)) if PIN_SHA256_LABELS.contains(&label) => {}
            _ => {
                return Err(format!(
                    "manul: {source}: '{key}' entry '{entry}' must be 'label|sha256' with label one of: {}",
                    PIN_SHA256_LABELS.join(", ")
                ));
            }
        }
    }
    Ok(entries)
}
fn strings(value: toml::Value, source: &str, key: &str) -> Result<Vec<String>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("manul: {source}: '{key}' expects an array"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("manul: {source}: '{key}' accepts only strings"))
        })
        .collect()
}
fn steps(value: toml::Value, source: &str) -> Result<Vec<StepConfig>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("manul: {source}: 'steps' expects an array"))?
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let table = value.as_table().ok_or_else(|| {
                format!("manul: {source}: steps[{index}] must be an inline table")
            })?;
            for key in table.keys() {
                if key != "id" && key != "enabled" {
                    return Err(format!(
                        "manul: {source}: unknown key '{key}' in steps[{index}]"
                    ));
                }
            }
            let id = table
                .get("id")
                .and_then(toml::Value::as_str)
                .ok_or_else(|| format!("manul: {source}: steps[{index}].id must be a string"))?;
            let enabled = table
                .get("enabled")
                .and_then(toml::Value::as_bool)
                .ok_or_else(|| format!("manul: {source}: steps[{index}].enabled must be a bool"))?;
            Ok(StepConfig {
                id: id.to_owned(),
                enabled,
            })
        })
        .collect()
}
fn merge_steps(configured: Vec<StepConfig>, fallback: &[StepConfig]) -> Vec<StepConfig> {
    let configured_ids = configured
        .iter()
        .map(|step| step.id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let mut merged = configured;
    merged.extend(
        fallback
            .iter()
            .filter(|step| !configured_ids.contains(&step.id))
            .cloned(),
    );
    merged
}
fn string(value: toml::Value, source: &str, key: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("manul: {source}: '{key}' expects a string"))
}
fn apply_groups(
    groups: &mut BTreeMap<String, Vec<String>>,
    value: toml::Value,
    append: bool,
    source: &str,
) -> Result<(), String> {
    let table = value
        .as_table()
        .ok_or_else(|| format!("manul: {source}: skill groups must be a table"))?;
    for (name, value) in table {
        if !valid_group(name) {
            return Err(format!("manul: {source}: invalid skill group '{name}'"));
        }
        let entries = strings(value.clone(), source, name)?;
        if append {
            groups.entry(name.clone()).or_default().extend(entries);
        } else {
            groups.insert(name.clone(), entries);
        }
    }
    Ok(())
}
fn valid_group(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some('a'..='z'))
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '_')
}
fn is_root_key(key: &str) -> bool {
    matches!(
        key,
        "steps"
            | "skill_targets"
            | "agents"
            | "enabled_groups"
            | "extra_skills"
            | "android_sdk_packages"
            | "init_brew_formulas"
            | "init_brew_casks"
            | "rtk_agents"
            | "pin_sha256"
            | "flutter_dir"
            | "flutter_upgrade_mode"
            | "flutter_channel"
            | "flutter_version"
            | "source_repo"
            | "agents_path"
            | "claude_md_path"
            | "manul_repo"
            | "manul_install_path"
    )
}
/// Validates a crates.io package name passed to `cargo install` /
/// `cargo install-update` as a single argument: it must start with an ASCII
/// alphanumeric (so it can never be read as an option) and contain only
/// `[A-Za-z0-9_-]`, at most 64 characters (the crates.io limit).
pub fn valid_cargo_crate(s: &str) -> bool {
    s.len() <= 64
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
/// Returns the package name of a registry spec passed to `npm install -g` as
/// a single argument (`name`, `@scope/name`, each optionally followed by
/// `@<version, range or dist-tag>`), or `None` when the spec is invalid.
///
/// Name segments must start with an ASCII alphanumeric (so the spec can never
/// be read as an option, a path, a URL or a git/file specifier) and contain
/// only `[A-Za-z0-9._~-]`. Version specs are limited to
/// `[A-Za-z0-9.+_~^<>=*-]`, which excludes whitespace, control characters and
/// `||` ranges.
pub fn npm_package_name(spec: &str) -> Option<&str> {
    fn segment(s: &str) -> bool {
        s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._~-".contains(c))
    }
    if spec.len() > 256 {
        return None;
    }
    let (name, version) = match spec.strip_prefix('@') {
        Some(rest) => {
            let (scope, tail) = rest.split_once('/')?;
            let pkg_len = tail.find('@').unwrap_or(tail.len());
            if !segment(scope) || !segment(&tail[..pkg_len]) {
                return None;
            }
            let name_len = 1 + scope.len() + 1 + pkg_len;
            (&spec[..name_len], &spec[name_len..])
        }
        None => {
            let name_len = spec.find('@').unwrap_or(spec.len());
            if !segment(&spec[..name_len]) {
                return None;
            }
            (&spec[..name_len], &spec[name_len..])
        }
    };
    if name.len() > 214 {
        return None;
    }
    if let Some(version) = version.strip_prefix('@')
        && (version.is_empty()
            || !version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".+_~^<>=*-".contains(c)))
    {
        return None;
    }
    Some(name)
}
/// Returns the package name of a requirement passed to `uv tool install` as
/// a single argument, or `None` when the spec is invalid.
///
/// Accepted form (a whitespace-free PEP 508 subset):
/// `name[extra,...]<op><version>,<op><version>...` where `name` and extras
/// start and end with an ASCII alphanumeric and contain only
/// `[A-Za-z0-9._-]`, operators are `==`, `!=`, `<=`, `>=`, `<`, `>`, `~=` or
/// `===`, and versions use `[A-Za-z0-9.*+!_-]`. Because the name must start
/// with an alphanumeric and `@`, `/`, `:`, `;`, quotes and whitespace are
/// never accepted, a spec can never be read as an option, a URL, a path or
/// an environment marker.
pub fn uv_tool_name(spec: &str) -> Option<&str> {
    fn identifier(s: &str) -> bool {
        s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && s.chars().last().is_some_and(|c| c.is_ascii_alphanumeric())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    }
    fn clause(s: &str) -> bool {
        let Some(version) = ["===", "==", "!=", "<=", ">=", "~=", "<", ">"]
            .iter()
            .find_map(|op| s.strip_prefix(op))
        else {
            return false;
        };
        !version.is_empty()
            && version
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '*')
            && version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".*+!_-".contains(c))
    }
    if spec.len() > 256 {
        return None;
    }
    let name_len = spec
        .find(|c: char| !(c.is_ascii_alphanumeric() || "._-".contains(c)))
        .unwrap_or(spec.len());
    let (name, mut rest) = spec.split_at(name_len);
    if name.len() > 128 || !identifier(name) {
        return None;
    }
    if let Some(extras) = rest.strip_prefix('[') {
        let (extras, tail) = extras.split_once(']')?;
        if !extras.split(',').all(identifier) {
            return None;
        }
        rest = tail;
    }
    if !rest.is_empty() && !rest.split(',').all(clause) {
        return None;
    }
    Some(name)
}
/// Normalizes a Python package name as in PEP 503 (lowercase, runs of
/// `-`, `_` and `.` collapsed to `-`), matching how uv records tool names.
pub fn normalize_python_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut separator = false;
    for c in name.chars() {
        if "-_.".contains(c) {
            separator = true;
            continue;
        }
        if separator && !out.is_empty() {
            out.push('-');
        }
        separator = false;
        out.push(c.to_ascii_lowercase());
    }
    out
}
pub fn valid_brew_package(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "@+._/:-".contains(c))
}
fn expand_home(value: String) -> PathBuf {
    if value == "~" {
        home_dir().unwrap_or_default()
    } else if let Some(rest) = value.strip_prefix("~/") {
        home_dir().unwrap_or_default().join(rest)
    } else {
        PathBuf::from(value)
    }
}

pub const USER_CONFIG_TEMPLATE: &str = r#"# manul user config (TOML)
# Values here override the embedded defaults.
# Steps listed here run first, in this order.
# Unlisted steps follow in their built-in order.
#steps = [
#  { id = "self", enabled = true },
#  { id = "brew-install", enabled = true },
#  { id = "brew-cleanup", enabled = false },
#]
#enabled_groups = ["base", "kmp", "android", "flutter"]
#extra_skills = ["gh:owner/repo|skills/my-skill", "gh:owner/repo|skills/pinned@v1.2.0"]
#pin_sha256 = ["sdkman|<sha256>"]
# "safe" (default) runs `flutter upgrade`; "force" adds --force and discards
# local Flutter SDK changes.
#flutter_upgrade_mode = "safe"
# Optional Flutter channel (e.g. "stable", "beta") selected via
# `flutter channel` before upgrading; empty (default) keeps the current one.
#flutter_channel = ""
# Optional exact Flutter SDK version `manul init` installs (e.g. "3.24.3");
# empty (default) installs the latest stable. Not used by the `flutter` step.
#flutter_version = ""

#[brew]
#taps = ["tw93/tap"]
#brews = ["jq", "ffmpeg"]
#casks = ["visual-studio-code"]
#mas = ["497799835"]
#vscode = ["editorconfig.editorconfig"]
#whalebrew = ["whalebrew/wget"]

# Cargo-installed binaries managed by the opt-in `cargo-tools` step (enable it
# in `steps`). The `rust` step only runs `rustup update`; rustup components
# (clippy, rustfmt, ...) stay with rustup and do not belong here. Updates use
# cargo-update (`cargo install-update`), which `manul init` installs when this
# table lists tools. update_all = true also updates every other Cargo binary.
#[cargo]
#tools = ["cargo-edit", "cargo-nextest"]
#update_all = false

# Global npm CLIs managed by the `npm-tools` step (and installed by
# `manul init`). Only these packages are installed/updated, one by one, with
# `npm install --global <spec>`; other global npm packages are left alone. Keep
# scoped names and version specs/dist-tags as you want npm to resolve them.
#[npm]
#tools = ["ctx7@latest", "@playwright/cli@latest"]

# Python CLI tools managed by the `uv-tools` step. Missing tools are installed
# with `uv tool install <spec>`; installed ones are upgraded one by one with
# `uv tool upgrade <name>`, which keeps the version constraints recorded at
# install time. Other uv tools and pipx-managed tools are left alone.
#[uv]
#tools = ["ruff", "pre-commit", "mkdocs>=1.6,<2"]

# Exact Xcode version managed with xcodes by the opt-in `xcode` step
# (`manul xcode`) and by `manul init`; never part of the default update run.
# Only exact stable versions (e.g. "26.0", "16.4.1") are accepted. select = true
# runs `xcodes select` (sudo prompt). Runtimes are "<Platform> <version>" with
# Platform one of iOS, watchOS, tvOS, visionOS. A registered project's
# .xcode-version overrides version when manul runs inside it. Apple ID
# credentials are never stored here; xcodes prompts for them.
#[xcode]
#version = "26.0"
#select = false
#runtimes = ["iOS 26.0"]

# Dotfiles managed with chezmoi. `manul init` installs chezmoi (Homebrew) and
# runs `chezmoi init` for repo when no chezmoi source directory exists yet
# (an existing one is never replaced), applies it when apply_on_init = true,
# then reloads this config (it may itself be chezmoi-managed). On a fresh
# machine use `manul init --chezmoi-repo <repo>`. The opt-in `chezmoi` step
# (`manul chezmoi`) runs `chezmoi update`. Scripts from the repository are
# excluded unless run_scripts = true — enabling them trusts the repository to
# run local commands. Keep packages in manul ([brew], ...), not in chezmoi
# run_onchange_ scripts, and never let chezmoi manage paths manul generates
# (agent and skill directories). repo: https://..., ssh://..., user@host:path,
# or GitHub shorthand "owner" / "owner/repo".
#[chezmoi]
#repo = "git@github.com:user/dotfiles.git"
#apply_on_init = true
#run_scripts = false

#[skill_groups]
#web = ["gh:owner/repo|skills/react-skill"]
"#;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_dir_rejects_missing_empty_relative_and_root_home() {
        assert!(validate_home(None).is_err());
        assert!(validate_home(Some(OsString::from(""))).is_err());
        assert!(validate_home(Some(OsString::from("relative/path"))).is_err());
        assert!(validate_home(Some(OsString::from("/"))).is_err());
    }
    #[test]
    fn home_dir_accepts_trustworthy_absolute_path() {
        assert_eq!(
            validate_home(Some(OsString::from("/Users/demo"))).unwrap(),
            PathBuf::from("/Users/demo")
        );
    }
    #[test]
    fn rejects_unknown_key() {
        assert!(Config::default().apply_str("wat = []", "x").is_err());
        assert!(Config::default().apply_str("skip_steps = []", "x").is_err());
    }
    #[test]
    fn flutter_upgrade_mode_defaults_to_safe() {
        let c = Config::default();
        assert_eq!(c.flutter_upgrade_mode, FlutterUpgradeMode::Safe);
        assert_eq!(c.flutter_upgrade_mode.upgrade_args(), ["upgrade"]);
    }
    #[test]
    fn parses_flutter_upgrade_mode() {
        let mut c = Config::default();
        c.apply_str("flutter_upgrade_mode = \"force\"", "x")
            .unwrap();
        assert_eq!(c.flutter_upgrade_mode, FlutterUpgradeMode::Force);
        assert_eq!(
            c.flutter_upgrade_mode.upgrade_args(),
            ["upgrade", "--force"]
        );
        c.apply_str("flutter_upgrade_mode = \"safe\"", "x").unwrap();
        assert_eq!(c.flutter_upgrade_mode, FlutterUpgradeMode::Safe);
    }
    #[test]
    fn rejects_invalid_flutter_upgrade_mode() {
        for bad in ["\"Force\"", "\"\"", "\"unsafe\"", "true", "[\"force\"]"] {
            let err = Config::default()
                .apply_str(&format!("flutter_upgrade_mode = {bad}"), "x")
                .unwrap_err();
            assert!(err.contains("flutter_upgrade_mode"), "{bad}: {err}");
        }
    }
    #[test]
    fn flutter_channel_defaults_to_empty() {
        assert!(Config::default().flutter_channel.is_empty());
    }
    #[test]
    fn parses_flutter_channel() {
        let mut c = Config::default();
        c.apply_str("flutter_channel = \"beta\"", "x").unwrap();
        assert_eq!(c.flutter_channel, "beta");
        c.apply_str("flutter_channel = \"release-3.24_x.y\"", "x")
            .unwrap();
        assert_eq!(c.flutter_channel, "release-3.24_x.y");
        c.apply_str("flutter_channel = \"\"", "x").unwrap();
        assert!(c.flutter_channel.is_empty());
    }
    #[test]
    fn rejects_invalid_flutter_channel() {
        for bad in [
            "\"-beta\"",
            "\"--help\"",
            "\"be ta\"",
            "\" beta\"",
            "\"beta\\n\"",
            "\"beta;rm\"",
            "\"beta/x\"",
            "\"béta\"",
            "true",
            "[\"beta\"]",
        ] {
            let err = Config::default()
                .apply_str(&format!("flutter_channel = {bad}"), "x")
                .unwrap_err();
            assert!(err.contains("flutter_channel"), "{bad}: {err}");
        }
    }
    #[test]
    fn flutter_version_defaults_to_empty() {
        assert!(Config::default().flutter_version.is_empty());
    }
    #[test]
    fn parses_flutter_version() {
        let mut c = Config::default();
        for ok in ["3.24.3", "3.27.0-0.1.pre", "v1.12.13+hotfix.9"] {
            c.apply_str(&format!("flutter_version = \"{ok}\""), "x")
                .unwrap();
            assert_eq!(c.flutter_version, ok);
        }
        c.apply_str("flutter_version = \"\"", "x").unwrap();
        assert!(c.flutter_version.is_empty());
    }
    #[test]
    fn rejects_invalid_flutter_version() {
        let too_long = format!("\"{}\"", "1".repeat(65));
        for bad in [
            "\"-3.24.3\"",
            "\"--help\"",
            "\"3.24 .3\"",
            "\" 3.24.3\"",
            "\"3.24.3\\n\"",
            "\"3.24.3;rm\"",
            "\"3.24/3\"",
            "\"$(id)\"",
            "\"3.24.3é\"",
            too_long.as_str(),
            "3",
            "[\"3.24.3\"]",
        ] {
            let err = Config::default()
                .apply_str(&format!("flutter_version = {bad}"), "x")
                .unwrap_err();
            assert!(err.contains("flutter_version"), "{bad}: {err}");
        }
    }
    #[test]
    fn user_template_documents_flutter_version() {
        assert!(USER_CONFIG_TEMPLATE.contains("#flutter_version = \"\""));
    }
    #[test]
    fn user_template_documents_flutter_channel() {
        assert!(USER_CONFIG_TEMPLATE.contains("#flutter_channel = \"\""));
    }
    #[test]
    fn user_template_documents_flutter_upgrade_mode() {
        assert!(USER_CONFIG_TEMPLATE.contains("#flutter_upgrade_mode = \"safe\""));
    }
    #[test]
    fn cargo_defaults_to_no_tools_and_no_update_all() {
        let c = Config::default();
        assert!(c.cargo_tools.is_empty());
        assert!(!c.cargo_update_all);
        assert!(
            !c.steps
                .iter()
                .find(|step| step.id == "cargo-tools")
                .unwrap()
                .enabled
        );
    }
    #[test]
    fn parses_cargo_table() {
        let mut c = Config::default();
        c.apply_str(
            "[cargo]\ntools = [\"cargo-edit\", \"cargo_nextest\", \"ripgrep\"]\nupdate_all = true",
            "x",
        )
        .unwrap();
        assert_eq!(
            c.cargo_tools,
            vec!["cargo-edit", "cargo_nextest", "ripgrep"]
        );
        assert!(c.cargo_update_all);
        c.apply_str("[cargo]\ntools = []", "x").unwrap();
        assert!(c.cargo_tools.is_empty());
        assert!(c.cargo_update_all, "unset update_all keeps the prior layer");
    }
    #[test]
    fn rejects_invalid_cargo_table() {
        let long = format!("[cargo]\ntools = [\"{}\"]", "a".repeat(65));
        for bad in [
            "cargo = []",
            "[cargo]\nunknown = []",
            "[cargo]\ntools = \"cargo-edit\"",
            "[cargo]\ntools = [1]",
            "[cargo]\nupdate_all = \"yes\"",
            "[cargo]\ntools = [\"--git\"]",
            "[cargo]\ntools = [\"-f\"]",
            "[cargo]\ntools = [\"_x\"]",
            "[cargo]\ntools = [\"\"]",
            "[cargo]\ntools = [\"a b\"]",
            "[cargo]\ntools = [\"a@1.0\"]",
            "[cargo]\ntools = [\"a/b\"]",
            "[cargo]\ntools = [\"a;rm\"]",
            "[cargo]\ntools = [\"é\"]",
            "[cargo]\ntools = [\"dup\", \"dup\"]",
            long.as_str(),
        ] {
            assert!(Config::default().apply_str(bad, "x").is_err(), "{bad}");
        }
    }
    #[test]
    fn validates_cargo_crate_names() {
        for ok in ["cargo-edit", "cargo_nextest", "ripgrep", "0x", "A1"] {
            assert!(valid_cargo_crate(ok), "{ok}");
        }
        for bad in ["", "-x", "_x", "--locked", "a.b", "a+b", "a b"] {
            assert!(!valid_cargo_crate(bad), "{bad}");
        }
    }
    #[test]
    fn npm_defaults_migrate_init_tools() {
        let c = Config::default();
        assert_eq!(c.npm_tools, vec!["ctx7@latest", "@playwright/cli@latest"]);
        assert!(
            c.steps
                .iter()
                .find(|step| step.id == "npm-tools")
                .unwrap()
                .enabled
        );
    }
    #[test]
    fn parses_npm_table_and_replaces_defaults() {
        let mut c = Config::default();
        c.apply_str(
            "[npm]\ntools = [\"typescript@^5.4.0\", \"@scope/pkg\", \"eslint@>=9\"]",
            "x",
        )
        .unwrap();
        assert_eq!(
            c.npm_tools,
            vec!["typescript@^5.4.0", "@scope/pkg", "eslint@>=9"]
        );
        c.apply_str("[npm]\ntools = []", "x").unwrap();
        assert!(c.npm_tools.is_empty());
    }
    #[test]
    fn rejects_invalid_npm_table() {
        let long = format!("[npm]\ntools = [\"{}\"]", "a".repeat(215));
        for bad in [
            "npm = []",
            "[npm]\nunknown = []",
            "[npm]\ntools = \"ctx7\"",
            "[npm]\ntools = [1]",
            "[npm]\ntools = [\"--global\"]",
            "[npm]\ntools = [\"-g\"]",
            "[npm]\ntools = [\"a b\"]",
            "[npm]\ntools = [\"a@1 || 2\"]",
            "[npm]\ntools = [\"a\\tb\"]",
            "[npm]\ntools = [\"a\\u0007\"]",
            "[npm]\ntools = [\"ctx7\", \"ctx7@latest\"]",
            long.as_str(),
        ] {
            assert!(Config::default().apply_str(bad, "x").is_err(), "{bad}");
        }
    }
    #[test]
    fn validates_npm_package_specs() {
        for (spec, name) in [
            ("ctx7", "ctx7"),
            ("ctx7@latest", "ctx7"),
            ("@playwright/cli@latest", "@playwright/cli"),
            ("@scope/pkg", "@scope/pkg"),
            ("typescript@5.4.2", "typescript"),
            ("eslint@^9.0.0", "eslint"),
            ("pkg@>=1.2.0-beta.1", "pkg"),
            ("JSONStream@1.x", "JSONStream"),
        ] {
            assert_eq!(npm_package_name(spec), Some(name), "{spec}");
        }
        for bad in [
            "",
            "-g",
            "--prefix=/tmp",
            "@",
            "@scope",
            "@scope/",
            "@/pkg",
            "@-x/pkg",
            "pkg@",
            ".hidden",
            "_private",
            "../x",
            "a/b",
            "github:user/repo",
            "https://example.com/x.tgz",
            "file:../x",
            "a b",
            "a\tb",
            "a\nb",
            "pkg@1 || 2",
            "pkg@$(id)",
            "é",
        ] {
            assert_eq!(npm_package_name(bad), None, "{bad:?}");
        }
    }
    #[test]
    fn uv_defaults_to_no_tools() {
        let c = Config::default();
        assert!(c.uv_tools.is_empty());
        assert!(
            c.steps
                .iter()
                .find(|step| step.id == "uv-tools")
                .unwrap()
                .enabled
        );
    }
    #[test]
    fn parses_uv_table() {
        let mut c = Config::default();
        c.apply_str(
            "[uv]\ntools = [\"ruff\", \"pre-commit==3.8.0\", \"mkdocs[i18n]>=1.6,<2\"]",
            "x",
        )
        .unwrap();
        assert_eq!(
            c.uv_tools,
            vec!["ruff", "pre-commit==3.8.0", "mkdocs[i18n]>=1.6,<2"]
        );
        c.apply_str("[uv]\ntools = []", "x").unwrap();
        assert!(c.uv_tools.is_empty());
    }
    #[test]
    fn rejects_invalid_uv_table() {
        for bad in [
            "uv = []",
            "[uv]\nunknown = []",
            "[uv]\ntools = \"ruff\"",
            "[uv]\ntools = [1]",
            "[uv]\ntools = [\"--force\"]",
            "[uv]\ntools = [\"-p\"]",
            "[uv]\ntools = [\"ruff --force\"]",
            "[uv]\ntools = [\"ruff\\tx\"]",
            "[uv]\ntools = [\"ruff\", \"Ruff>=0.5\"]",
            "[uv]\ntools = [\"pre_commit\", \"pre-commit\"]",
        ] {
            assert!(Config::default().apply_str(bad, "x").is_err(), "{bad}");
        }
    }
    #[test]
    fn validates_uv_tool_specs() {
        for (spec, name) in [
            ("ruff", "ruff"),
            ("pre-commit", "pre-commit"),
            ("black==24.8.0", "black"),
            ("mkdocs>=1,<2", "mkdocs"),
            ("httpie~=3.2", "httpie"),
            ("pkg!=1.0,>=0.9", "pkg"),
            ("pkg==1.2.*", "pkg"),
            ("pkg===1.0-local", "pkg"),
            ("mkdocs[i18n]", "mkdocs"),
            ("markitdown[all]>=0.1", "markitdown"),
            ("zope.interface", "zope.interface"),
            ("A", "A"),
        ] {
            assert_eq!(uv_tool_name(spec), Some(name), "{spec}");
        }
        for bad in [
            "",
            "-p",
            "--force",
            "--with=evil",
            "_x",
            "x_",
            ".hidden",
            "./tool",
            "../tool",
            "/abs/tool",
            "~/tool",
            "a/b",
            "https://example.com/x.whl",
            "git+https://github.com/a/b",
            "pkg @ https://example.com/x.whl",
            "pkg@https://example.com/x.whl",
            "pkg; python_version>'3'",
            "pkg>=1 ,<2",
            "a b",
            "a\tb",
            "a\nb",
            "a\u{7}",
            "pkg==",
            "pkg=1",
            "pkg>=1,",
            "pkg[",
            "pkg[]",
            "pkg[a b]",
            "pkg[-x]",
            "pkg>=$(id)",
            "é",
        ] {
            assert_eq!(uv_tool_name(bad), None, "{bad:?}");
        }
    }
    #[test]
    fn normalizes_python_names() {
        assert_eq!(normalize_python_name("Pre_Commit"), "pre-commit");
        assert_eq!(normalize_python_name("zope.interface"), "zope-interface");
        assert_eq!(normalize_python_name("a--_b"), "a-b");
    }
    #[test]
    fn xcode_defaults_to_disabled_opt_in_step() {
        let c = Config::default();
        assert!(c.xcode_version.is_empty());
        assert!(!c.xcode_select);
        assert!(c.xcode_runtimes.is_empty());
        assert!(
            !c.steps
                .iter()
                .find(|step| step.id == "xcode")
                .unwrap()
                .enabled
        );
    }
    #[test]
    fn parses_xcode_table() {
        let mut c = Config::default();
        c.apply_str(
            "[xcode]\nversion = \"26.0\"\nselect = true\nruntimes = [\"iOS 26.0\", \"visionOS 26.0\", \"watchOS 26.0.1\"]",
            "x",
        )
        .unwrap();
        assert_eq!(c.xcode_version, "26.0");
        assert!(c.xcode_select);
        assert_eq!(
            c.xcode_runtimes,
            vec!["iOS 26.0", "visionOS 26.0", "watchOS 26.0.1"]
        );
        c.apply_str("[xcode]\nversion = \"16.4.1\"\nruntimes = []", "x")
            .unwrap();
        assert_eq!(c.xcode_version, "16.4.1");
        assert!(c.xcode_runtimes.is_empty());
    }
    #[test]
    fn rejects_invalid_xcode_table() {
        for bad in [
            "[xcode]\nversion = \"26.0 Beta 3\"",
            "[xcode]\nversion = \"26.1-rc\"",
            "[xcode]\nversion = \"26.0b3\"",
            "[xcode]\nversion = \"-26.0\"",
            "[xcode]\nversion = \"--latest\"",
            "[xcode]\nversion = \" 26.0\"",
            "[xcode]\nversion = \"26\"",
            "[xcode]\nversion = \"26.0.0.1\"",
            "[xcode]\nversion = \"26..0\"",
            "[xcode]\nversion = \"26.0\\n\"",
            "[xcode]\nversion = 26.0",
            "[xcode]\nselect = \"yes\"",
            "[xcode]\nruntimes = \"iOS 26.0\"",
            "[xcode]\nruntimes = [\"iOS\"]",
            "[xcode]\nruntimes = [\"ios 26.0\"]",
            "[xcode]\nruntimes = [\"macOS 26.0\"]",
            "[xcode]\nruntimes = [\"iOS  26.0\"]",
            "[xcode]\nruntimes = [\"iOS 26.0-beta1\"]",
            "[xcode]\nruntimes = [\"-iOS 26.0\"]",
            "[xcode]\nruntimes = [\"iOS 26.0\", \"iOS 26.0.0\"]",
            "[xcode]\napple_id = \"me@example.com\"",
            "[xcode]\npassword = \"secret\"",
            "xcode = \"26.0\"",
        ] {
            let err = Config::default().apply_str(bad, "x").unwrap_err();
            assert!(
                err.contains("xcode") || err.contains("Xcode") || err.contains("expects"),
                "{bad}: {err}"
            );
        }
    }
    #[test]
    fn xcode_version_keys_normalize_patch() {
        assert_eq!(xcode_version_key("26.0"), Some([26, 0, 0]));
        assert_eq!(xcode_version_key("26.0.0"), xcode_version_key("26.0"));
        assert_eq!(xcode_version_key("16.4.1"), Some([16, 4, 1]));
        assert_eq!(xcode_version_key("+16.4"), None);
        assert_eq!(xcode_version_key("16.4 "), None);
    }
    #[test]
    fn parses_xcode_version_files_as_data() {
        assert_eq!(parse_xcode_version_file("16.4\n").unwrap(), "16.4");
        assert_eq!(
            parse_xcode_version_file("  26.0.1\r\n\n").unwrap(),
            "26.0.1"
        );
        for bad in ["", "\n", "16.4\n26.0\n", "16.0 Beta 3", "$(id)", "--latest"] {
            assert!(parse_xcode_version_file(bad).is_err(), "{bad:?}");
        }
    }
    #[test]
    fn chezmoi_defaults_to_unconfigured_opt_in_step() {
        let c = Config::default();
        assert!(c.chezmoi_repo.is_empty());
        assert!(c.chezmoi_apply_on_init);
        assert!(!c.chezmoi_run_scripts);
        assert!(
            !c.steps
                .iter()
                .find(|step| step.id == "chezmoi")
                .unwrap()
                .enabled
        );
    }
    #[test]
    fn parses_chezmoi_table() {
        let mut c = Config::default();
        c.apply_str(
            "[chezmoi]\nrepo = \"git@github.com:user/dotfiles.git\"\napply_on_init = false\nrun_scripts = true",
            "x",
        )
        .unwrap();
        assert_eq!(c.chezmoi_repo, "git@github.com:user/dotfiles.git");
        assert!(!c.chezmoi_apply_on_init);
        assert!(c.chezmoi_run_scripts);
        c.apply_str("[chezmoi]\nrepo = \"\"", "x").unwrap();
        assert!(c.chezmoi_repo.is_empty());
        assert!(c.chezmoi_run_scripts, "unset keys keep the prior layer");
    }
    #[test]
    fn rejects_invalid_chezmoi_table() {
        for bad in [
            "chezmoi = \"user\"",
            "[chezmoi]\nargs = [\"--force\"]",
            "[chezmoi]\nsource = \"/tmp\"",
            "[chezmoi]\nrepo = [\"user\"]",
            "[chezmoi]\nrepo = \"--apply\"",
            "[chezmoi]\nrepo = \"user name\"",
            "[chezmoi]\napply_on_init = \"yes\"",
            "[chezmoi]\nrun_scripts = 1",
        ] {
            let err = Config::default().apply_str(bad, "x").unwrap_err();
            assert!(
                err.contains("chezmoi") || err.contains("expects"),
                "{bad}: {err}"
            );
        }
    }
    #[test]
    fn validates_chezmoi_repositories() {
        for ok in [
            "user",
            "user/dotfiles",
            "my.user-1/dot_files",
            "git@github.com:user/dotfiles.git",
            "git@gitlab.example.com:group/sub/dotfiles.git",
            "https://github.com/user/dotfiles.git",
            "https://git.example.com:8443/~user/dotfiles",
            "ssh://git@github.com/user/dotfiles.git",
            "ssh://git.example.com:2222/srv/dotfiles.git",
        ] {
            assert!(validate_chezmoi_repo(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(513);
        for bad in [
            "",
            "-user",
            "--source=/tmp",
            "user repo",
            " user",
            "user\n",
            "user\t/repo",
            "usér",
            "a/b/c",
            "/abs/path",
            "./relative",
            "file:///tmp/repo",
            "http://github.com/user/dotfiles",
            "ext::sh -c touch% /tmp/pwned",
            "ext::sh",
            "fd::3",
            "github.com:user/dotfiles",
            "git@github.com:-oProxyCommand=x",
            "git@-host:repo",
            "git@github.com:",
            "https://github.com",
            "https://-host/repo",
            "https://user@github.com/repo",
            "ssh://-oProxyCommand=x/repo",
            "ssh://git@host:port/repo",
            "$(id)",
            "user;rm",
            long.as_str(),
        ] {
            assert!(validate_chezmoi_repo(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn load_in_reads_user_config_from_given_dir() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("config.toml"),
            "[chezmoi]\nrepo = \"user\"\n",
        )
        .unwrap();
        let c = Config::load_in(dir.path().to_path_buf()).unwrap();
        assert_eq!(c.config_dir, dir.path());
        assert_eq!(c.chezmoi_repo, "user");
    }
    #[test]
    fn user_template_documents_chezmoi_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[chezmoi]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#run_scripts = false"));
    }
    #[test]
    fn user_template_documents_xcode_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[xcode]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#version = \"26.0\""));
    }
    #[test]
    fn user_template_documents_uv_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[uv]"));
    }
    #[test]
    fn user_template_documents_npm_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[npm]"));
    }
    #[test]
    fn user_template_documents_cargo_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[cargo]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#update_all = false"));
    }
    #[test]
    fn layers_groups() {
        let mut c = Config::default();
        c.apply_str("[skill_groups_extra]\nbase=[\"gh:a/b|x\"]", "x")
            .unwrap();
        assert!(c.groups["base"].contains(&"gh:a/b|x".into()));
    }
    #[test]
    fn validates_brew_names() {
        assert!(valid_brew_package("a/b@1"));
        assert!(!valid_brew_package("--oops"));
    }
    #[test]
    fn accepts_known_pin_sha256_labels() {
        let mut c = Config::default();
        c.apply_str(
            "pin_sha256 = [\"android|abc\", \"gen-ai|abc\", \"sdkman|abc\", \"rustup|abc\", \"flutter|abc\"]",
            "x",
        )
        .unwrap();
        assert_eq!(c.pin_sha256.len(), 5);
    }
    #[test]
    fn rejects_unknown_or_malformed_pin_sha256_labels() {
        assert!(
            Config::default()
                .apply_str("pin_sha256 = [\"bogus|abc\"]", "x")
                .is_err()
        );
        assert!(
            Config::default()
                .apply_str("pin_sha256 = [\"no-pipe\"]", "x")
                .is_err()
        );
    }
    #[test]
    fn overrides_scalars_and_expands_home() {
        let mut c = Config::default();
        c.apply_str(
            "source_repo = \"other/repo\"\nflutter_dir = \"~/sdk/flutter\"",
            "x",
        )
        .unwrap();
        assert_eq!(c.source_repo, "other/repo");
        assert!(c.flutter_dir.ends_with("sdk/flutter"));
    }
    #[test]
    fn parses_multiline_arrays_and_hashes_in_strings() {
        let mut c = Config::default();
        c.apply_str(
            "agents = [\n \"one\", # comment\n \"two#literal\",\n]\n",
            "x",
        )
        .unwrap();
        assert_eq!(c.agents, vec!["one", "two#literal"]);
    }
    #[test]
    fn parses_ordered_step_configuration() {
        let mut c = Config::default();
        c.apply_str(
            "steps = [\n  { id = \"pipx\", enabled = true },\n  { id = \"rust\", enabled = false },\n]",
            "x",
        )
        .unwrap();
        assert_eq!(c.steps[0].id, "pipx");
        assert!(c.steps[0].enabled);
        assert_eq!(c.steps[1].id, "rust");
        assert!(!c.steps[1].enabled);
        assert!(
            !c.steps
                .iter()
                .find(|step| step.id == "mo-purge")
                .unwrap()
                .enabled
        );
    }
    #[test]
    fn rejects_invalid_step_configuration_shape() {
        assert!(
            Config::default()
                .apply_str("steps = [{ id = \"rust\", run = true }]", "x")
                .is_err()
        );
        assert!(
            Config::default()
                .apply_str("steps = [{ id = \"rust\", enabled = \"yes\" }]", "x")
                .is_err()
        );
    }
    #[test]
    fn typed_brew_overrides_defaults() {
        let mut c = Config::default();
        c.apply_str(
            "[brew]\ntaps=[]\nbrews=[\"jq\"]\ncasks=[\"visual-studio-code\"]\nmas=[\"497799835\"]\nvscode=[\"editorconfig.editorconfig\"]\nwhalebrew=[\"whalebrew/wget:latest\"]",
            "x",
        )
        .unwrap();
        assert!(c.brew_taps.is_empty());
        assert_eq!(c.brew_brews, vec!["jq"]);
        assert_eq!(c.brew_casks, vec!["visual-studio-code"]);
        assert_eq!(c.brew_mas, vec!["497799835"]);
        assert_eq!(c.brew_vscode, vec!["editorconfig.editorconfig"]);
        assert_eq!(c.brew_whalebrew, vec!["whalebrew/wget:latest"]);
    }
    #[test]
    fn legacy_brew_list_clears_typed_defaults() {
        let mut c = Config::default();
        c.apply_str("[brew]\npackages=[\"jq\"]", "x").unwrap();
        assert!(c.brew_taps.is_empty());
        assert!(c.brew_brews.is_empty());
        assert_eq!(c.legacy_brew_packages, vec!["jq"]);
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
    #[test]
    fn rejects_wrong_types_unknown_sections_and_unsafe_packages() {
        assert!(
            Config::default()
                .apply_str("agents = \"one\"", "x")
                .is_err()
        );
        assert!(Config::default().apply_str("[unknown]\nx=[]", "x").is_err());
        assert!(
            Config::default()
                .apply_str("[brew]\nbrews=[\"--force\"]", "x")
                .is_err()
        );
    }
}
