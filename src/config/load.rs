use crate::app::download::is_sha256_hex;
use crate::app::pins::pin_labels;
use crate::config::legacy::parse_recovering;
use crate::config::validate::{
    valid_agent_name, valid_android_sdk_package, valid_init_brew_entry, valid_repo_content_path,
    valid_rtk_agent, validate_flutter_channel, validate_flutter_dir, validate_flutter_version,
    validate_manul_install_path,
};
use crate::config::{
    AutoRegister, Config, FlutterUpgradeMode, StepConfig, config_dir_override, expand_home,
    home_dir,
};
use crate::skills::{self, valid_repo};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn pin_sha256_entries(value: toml::Value, source: &str, key: &str) -> Result<Vec<String>, String> {
    let entries = strings(value, source, key)?;
    let mut pins = Vec::with_capacity(entries.len());
    let mut seen = std::collections::BTreeSet::new();
    for entry in &entries {
        match entry.split_once('|') {
            Some((label, hash))
                if pin_labels().any(|known| known == label) && is_sha256_hex(hash) =>
            {
                if !seen.insert(label) {
                    return Err(format!(
                        "manul: {source}: duplicate '{key}' entry for installer '{label}'; keep only one"
                    ));
                }
                pins.push(format!("{label}|{}", hash.to_ascii_lowercase()));
            }
            _ => {
                return Err(format!(
                    "manul: {source}: '{key}' entry '{entry}' must be 'label|sha256' with a 64-character hex SHA-256 and label one of: {}",
                    pin_labels().collect::<Vec<_>>().join(", ")
                ));
            }
        }
    }
    Ok(pins)
}

pub(crate) fn strings(value: toml::Value, source: &str, key: &str) -> Result<Vec<String>, String> {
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

pub(crate) fn steps(value: toml::Value, source: &str) -> Result<Vec<StepConfig>, String> {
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

pub(crate) fn string(value: toml::Value, source: &str, key: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("manul: {source}: '{key}' expects a string"))
}

/// `strings`, rejecting any entry for which `valid` is false.
fn checked_strings(
    value: toml::Value,
    source: &str,
    key: &str,
    valid: fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let values = strings(value, source, key)?;
    match values.iter().find(|v| !valid(v)) {
        Some(bad) => Err(format!("manul: {source}: invalid '{key}' entry '{bad}'")),
        None => Ok(values),
    }
}

/// `string`, rejecting a value for which `valid` is false.
fn checked_string(
    value: toml::Value,
    source: &str,
    key: &str,
    valid: fn(&str) -> bool,
) -> Result<String, String> {
    let value = string(value, source, key)?;
    if valid(&value) {
        Ok(value)
    } else {
        Err(format!("manul: {source}: invalid '{key}' value '{value}'"))
    }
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
        if let Some(bad) = entries.iter().find(|e| !skills::valid_skill_entry(e)) {
            return Err(format!(
                "manul: {source}: invalid skill entry '{}' in group '{name}' (expected 'owner/repo|path[@pin]' or 'android:path')",
                skills::escape_control(bad)
            ));
        }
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

pub(crate) fn is_root_key(key: &str) -> bool {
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
            | "auto_register"
    )
}

impl Config {
    pub fn load() -> Result<Self, String> {
        // Refuses a relative MANUL_CONFIG_DIR and, without an override, an
        // unresolved home directory instead of silently falling back to the
        // current directory or a path under `/`.
        Self::load_in(Self::resolve_config_dir()?)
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
        // An existing entry that is not a regular file once symlinks are
        // followed (a dangling symlink, a directory) is an error, never a
        // silent fallback to the embedded defaults.
        let present = match fs::symlink_metadata(&path) {
            Ok(_) => match fs::metadata(&path) {
                Ok(meta) if meta.is_file() => {
                    c.apply_file(&path)?;
                    true
                }
                Ok(_) => {
                    return Err(format!("manul: {}: not a regular file", path.display()));
                }
                Err(e) => return Err(format!("manul: {}: {e}", path.display())),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(format!("manul: {}: {e}", path.display())),
        };
        if !present && c.config_dir.join("config.sh").is_file() {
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
        match config_dir_override()? {
            Some(dir) => Ok(dir),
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
        // A root-level copy wins over a misplaced `[brew]` copy, matching
        // `write_brew_config`, which keeps the root value and drops the
        // misplaced one when it rewrites the file.
        for (key, value) in misplaced {
            root.entry(key).or_insert(value);
        }
        for (key, value) in root {
            match key.as_str() {
                "steps" => {
                    let configured = steps(value, source)?;
                    self.steps = merge_steps(configured, &self.steps);
                }
                "skill_targets" => {
                    let targets = strings(value, source, &key)?;
                    if let Some(bad) = targets.iter().find(|t| !skills::valid_skill_target(t)) {
                        return Err(format!(
                            "manul: {source}: invalid 'skill_targets' entry '{}' (expected a gh skill agent name)",
                            skills::escape_control(bad)
                        ));
                    }
                    self.skill_targets = targets;
                }
                "agents" => self.agents = checked_strings(value, source, &key, valid_agent_name)?,
                "enabled_groups" => {
                    self.enabled_groups = checked_strings(value, source, &key, valid_group)?
                }
                "extra_skills" => {
                    self.extra_skills =
                        checked_strings(value, source, &key, skills::valid_skill_entry)?
                }
                "android_sdk_packages" => {
                    self.android_sdk_packages =
                        checked_strings(value, source, &key, valid_android_sdk_package)?
                }
                "init_brew_formulas" => {
                    self.init_brew_formulas =
                        checked_strings(value, source, &key, valid_init_brew_entry)?
                }
                "init_brew_casks" => {
                    self.init_brew_casks =
                        checked_strings(value, source, &key, valid_init_brew_entry)?
                }
                "rtk_agents" => {
                    self.rtk_agents = checked_strings(value, source, &key, valid_rtk_agent)?
                }
                "pin_sha256" => self.pin_sha256 = pin_sha256_entries(value, source, &key)?,
                "flutter_dir" => {
                    let dir = expand_home(string(value, source, &key)?);
                    validate_flutter_dir(&dir).map_err(|e| format!("manul: {source}: {e}"))?;
                    self.flutter_dir = dir;
                }
                "flutter_upgrade_mode" => {
                    self.flutter_upgrade_mode =
                        FlutterUpgradeMode::parse(&string(value, source, &key)?)
                            .map_err(|e| format!("manul: {source}: {e}"))?
                }
                "auto_register" => {
                    self.auto_register = AutoRegister::parse(&string(value, source, &key)?)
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
                "source_repo" => {
                    self.source_repo = checked_string(value, source, &key, valid_repo)?
                }
                "agents_path" => {
                    self.agents_path = checked_string(value, source, &key, valid_repo_content_path)?
                }
                "claude_md_path" => {
                    self.claude_md_path =
                        checked_string(value, source, &key, valid_repo_content_path)?
                }
                "manul_repo" => self.manul_repo = checked_string(value, source, &key, valid_repo)?,
                "manul_install_path" => {
                    let path = expand_home(string(value, source, &key)?);
                    validate_manul_install_path(&path)
                        .map_err(|e| format!("manul: {source}: {e}"))?;
                    self.manul_install_path = path;
                }
                "skill_groups" => apply_groups(&mut self.groups, value, false, source)?,
                "skill_groups_extra" => apply_groups(&mut self.groups, value, true, source)?,
                "brew" => self.apply_brew(value, source)?,
                "cargo" => self.apply_cargo(value, source)?,
                "npm" => self.apply_npm(value, source)?,
                "uv" => self.apply_uv(value, source)?,
                "sdkman" => self.apply_sdkman(value, source)?,
                "xcode" => self.apply_xcode(value, source)?,
                "chezmoi" => self.apply_chezmoi(value, source)?,
                "cleanup" => self.apply_cleanup(value, source)?,
                _ => return Err(format!("manul: {source}: unknown key '{key}'")),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brew_mas_entries_must_be_numeric_ids() {
        let err = Config::default()
            .apply_str("[brew]\nmas = [\"Xcode\"]", "x")
            .unwrap_err();
        assert!(err.contains("invalid [brew] mas entry 'Xcode'"), "{err}");
        let mut c = Config::default();
        c.apply_str("[brew]\nmas = [\"497799835\"]", "x").unwrap();
        assert_eq!(c.brew_mas, ["497799835"]);
    }

    #[test]
    fn rejects_unknown_key() {
        assert!(Config::default().apply_str("wat = []", "x").is_err());
        assert!(Config::default().apply_str("skip_steps = []", "x").is_err());
    }

    #[test]
    fn flutter_upgrade_mode_defaults_to_force() {
        let c = Config::default();
        assert_eq!(c.flutter_upgrade_mode, FlutterUpgradeMode::Force);
        assert_eq!(
            c.flutter_upgrade_mode.upgrade_args(),
            ["upgrade", "--force"]
        );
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
    fn auto_register_defaults_to_ask_and_parses_strictly() {
        let mut c = Config::default();
        assert_eq!(c.auto_register, AutoRegister::Ask);
        c.apply_str("auto_register = \"always\"", "x").unwrap();
        assert_eq!(c.auto_register, AutoRegister::Always);
        c.apply_str("auto_register = \"never\"", "x").unwrap();
        assert_eq!(c.auto_register, AutoRegister::Never);
        c.apply_str("auto_register = \"ask\"", "x").unwrap();
        assert_eq!(c.auto_register, AutoRegister::Ask);
        for bad in ["\"Ask\"", "\"\"", "\"yes\"", "true", "[\"ask\"]"] {
            let err = Config::default()
                .apply_str(&format!("auto_register = {bad}"), "x")
                .unwrap_err();
            assert!(err.contains("auto_register"), "{bad}: {err}");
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
    fn layers_groups() {
        let mut c = Config::default();
        c.apply_str("[skill_groups_extra]\nbase=[\"gh:a/b|x\"]", "x")
            .unwrap();
        assert!(c.groups["base"].contains(&"gh:a/b|x".into()));
    }

    #[test]
    fn accepts_known_pin_sha256_labels() {
        let mut c = Config::default();
        let h = "a".repeat(64);
        c.apply_str(
            &format!(
                "pin_sha256 = [\"android|{h}\", \"gen-ai|{h}\", \"sdkman|{h}\", \"rustup|{h}\", \"flutter|{h}\"]"
            ),
            "x",
        )
        .unwrap();
        assert_eq!(c.pin_sha256.len(), 5);
    }

    #[test]
    fn pin_sha256_requires_hex_and_is_lowercased() {
        // GitHub issue #211.
        let mut c = Config::default();
        let upper = "AB".repeat(32);
        c.apply_str(&format!("pin_sha256 = [\"rustup|{upper}\"]"), "x")
            .unwrap();
        assert_eq!(c.pin_sha256, vec![format!("rustup|{}", "ab".repeat(32))]);
        for bad in [
            "abc".to_string(),
            "g".repeat(64),
            "a".repeat(63),
            String::new(),
        ] {
            let toml = format!("pin_sha256 = [\"sdkman|{bad}\"]");
            assert!(Config::default().apply_str(&toml, "x").is_err(), "{toml}");
        }
    }

    #[test]
    fn rejects_duplicate_pin_sha256_labels() {
        let (old, new) = ("a".repeat(64), "b".repeat(64));
        let error = Config::default()
            .apply_str(
                &format!("pin_sha256 = [\"sdkman|{old}\", \"rustup|{old}\", \"sdkman|{new}\"]"),
                "x",
            )
            .unwrap_err();
        assert!(
            error.contains("duplicate 'pin_sha256' entry for installer 'sdkman'"),
            "{error}"
        );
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

    /// A formula both `manul init` and `brew-install` manage must have one
    /// spelling, or init installs it twice from different taps.
    #[test]
    fn init_formulas_match_the_embedded_brew_formulas() {
        let leaf = |formula: &str| formula.rsplit('/').next().unwrap().to_owned();
        let c = Config::default();
        for entry in &c.init_brew_formulas {
            let (_, formula) = entry.split_once('|').unwrap();
            for brew in c.brew_brews.iter().filter(|b| leaf(b) == leaf(formula)) {
                assert_eq!(brew, formula);
            }
        }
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
    fn rejects_relative_manul_install_path() {
        for bad in ["manul", "bin/manul", "./manul", "/"] {
            let mut c = Config::default();
            let before = c.manul_install_path.clone();
            let err = c
                .apply_str(&format!("manul_install_path = \"{bad}\""), "x")
                .unwrap_err();
            assert!(err.contains("invalid manul_install_path"), "{bad}: {err}");
            assert_eq!(c.manul_install_path, before, "{bad}");
        }
        let mut c = Config::default();
        c.apply_str("manul_install_path = \"/opt/bin/manul\"", "x")
            .unwrap();
        assert_eq!(c.manul_install_path, PathBuf::from("/opt/bin/manul"));
    }

    #[test]
    fn rejects_relative_or_shell_active_flutter_dir() {
        for bad in [
            "flutter",
            "sdk/flutter",
            "/",
            "/tmp/a\\\"b/flutter",
            "/tmp/a\\\\b/flutter",
            "/tmp/$(id)/flutter",
            "/tmp/`id`/flutter",
            "/tmp/a\\nb/flutter",
        ] {
            let mut c = Config::default();
            let before = c.flutter_dir.clone();
            let err = c
                .apply_str(&format!("flutter_dir = \"{bad}\""), "x")
                .unwrap_err();
            assert!(err.contains("invalid flutter_dir"), "{bad}: {err}");
            assert_eq!(c.flutter_dir, before, "{bad}");
        }
        let mut c = Config::default();
        c.apply_str("flutter_dir = \"/opt/sdk/flutter-sdk\"", "x")
            .unwrap();
        assert_eq!(c.flutter_dir, PathBuf::from("/opt/sdk/flutter-sdk"));
    }

    #[test]
    fn rejects_invalid_skill_targets_groups_and_entries() {
        // GitHub issue #263.
        for (toml, needle) in [
            (
                "skill_targets = [\"--dir\"]",
                "invalid 'skill_targets' entry '--dir'",
            ),
            (
                "enabled_groups = [\"Bad Group\"]",
                "invalid 'enabled_groups' entry",
            ),
            (
                "extra_skills = [\"gh:o/r\"]",
                "invalid 'extra_skills' entry",
            ),
            (
                "extra_skills = [\"other:x\"]",
                "invalid 'extra_skills' entry",
            ),
            (
                "[skill_groups]\nweb = [\"android:-rf\"]",
                "invalid skill entry 'android:-rf' in group 'web'",
            ),
            (
                "[skill_groups_extra]\nbase = [\"gh:-x/r|a\"]",
                "in group 'base'",
            ),
        ] {
            let err = Config::default().apply_str(toml, "x").unwrap_err();
            assert!(err.contains(needle), "{toml}: {err}");
        }
        let mut c = Config::default();
        c.apply_str(
            "skill_targets = [\"claude-code\", \"agents\"]\nenabled_groups = [\"web\"]\nextra_skills = [\"o/r|skills/a@v1\", \"android:b\"]\n[skill_groups]\nweb = [\"gh:o/r|skills/w\"]",
            "x",
        )
        .unwrap();
        assert_eq!(c.skill_targets, vec!["claude-code", "agents"]);
        c.apply_str(
            "skill_targets = [\"claude-code\", \"antigravity-cli\", \"antigravity2.0\", \"opencode\", \"amp\"]",
            "x",
        )
        .unwrap();
        assert_eq!(c.skill_targets.len(), 5);
        let d = Config::default();
        assert!(
            d.skill_targets
                .iter()
                .all(|t| skills::valid_skill_target(t))
        );
        assert!(
            d.groups
                .values()
                .flatten()
                .all(|e| skills::valid_skill_entry(e))
        );
    }

    #[test]
    fn rejects_unsafe_agent_and_source_settings() {
        // GitHub issue #177.
        for toml in [
            "agents = [\"../../.config/foo\"]",
            "source_repo = \"-x/repo\"",
            "manul_repo = \"a/b/../../x\"",
            "manul_repo = \"a/b?x=1\"",
            "agents_path = \"../secrets\"",
            "claude_md_path = \"CLAUDE.md?ref=evil\"",
            "init_brew_formulas = [\"gh|--force\"]",
            "init_brew_casks = [\"gh\"]",
            "android_sdk_packages = [\"--licenses\"]",
            "rtk_agents = [\"Claude|-x|--global\"]",
        ] {
            let err = Config::default().apply_str(toml, "x").unwrap_err();
            assert!(err.contains("invalid"), "{toml}: {err}");
        }
        let d = Config::default();
        assert!(d.agents.iter().all(|a| valid_agent_name(a)));
        assert!(
            d.init_brew_formulas
                .iter()
                .all(|e| valid_init_brew_entry(e))
        );
        assert!(d.init_brew_casks.iter().all(|e| valid_init_brew_entry(e)));
        assert!(
            d.android_sdk_packages
                .iter()
                .all(|p| valid_android_sdk_package(p))
        );
        assert!(d.rtk_agents.iter().all(|e| valid_rtk_agent(e)));
        assert!(valid_repo(&d.source_repo));
        assert!(valid_repo(&d.manul_repo));
        assert!(valid_repo_content_path(&d.agents_path));
        assert!(valid_repo_content_path(&d.claude_md_path));
    }

    #[test]
    fn parses_multiline_arrays_and_hashes_in_strings() {
        let mut c = Config::default();
        c.apply_str(
            "enabled_groups = [\n \"one\", # comment\n \"two\",\n]\n",
            "x",
        )
        .unwrap();
        assert_eq!(c.enabled_groups, vec!["one", "two"]);
        // A `#` inside a string is literal, not a comment: the whole value
        // reaches (and is rejected by) group-name validation.
        let err = c
            .apply_str("enabled_groups = [\"two#literal\"]\n", "x")
            .unwrap_err();
        assert!(err.contains("'two#literal'"), "{err}");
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
