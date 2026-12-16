use crate::config::load::{string, strings};
use crate::config::validate::{
    XCODE_RUNTIME_PLATFORMS, cargo_tool_spec, normalize_cargo_name, normalize_python_name,
    npm_package_name, uv_tool_name, valid_brew_package, valid_brew_tap, valid_mas_id,
    valid_sdkman_candidate, valid_vscode_extension, valid_whalebrew_image, validate_chezmoi_repo,
    validate_xcode_version, xcode_runtime_key,
};
use crate::config::{CaskUpgradeScope, Config};

impl Config {
    pub(crate) fn apply_brew(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [brew] must be a table"))?;
        // Keys are applied in alphabetical order, so aliases or a legacy
        // `packages` next to typed keys would silently override each other.
        for (a, b) in [
            ("tap", "taps"),
            ("brews", "formulas"),
            ("packages", "brews"),
            ("packages", "formulas"),
            ("packages", "casks"),
            ("packages", "unresolved_packages"),
        ] {
            if table.contains_key(a) && table.contains_key(b) {
                return Err(format!(
                    "manul: {source}: [brew] keys '{a}' and '{b}' conflict; use only one"
                ));
            }
        }
        for (key, value) in table {
            // Scalar settings, not package lists: they never clear lists.
            match key.as_str() {
                "cask_upgrade" => {
                    self.brew_cask_upgrade =
                        CaskUpgradeScope::parse(&string(value.clone(), source, key)?)
                            .map_err(|e| format!("manul: {source}: {e}"))?;
                    continue;
                }
                "cask_greedy" => {
                    self.brew_cask_greedy = value.as_bool().ok_or_else(|| {
                        format!("manul: {source}: 'cask_greedy' in [brew] expects a bool")
                    })?;
                    continue;
                }
                _ => {}
            }
            let values = strings(value.clone(), source, key)?;
            let (valid, hint): (fn(&str) -> bool, &str) = match key.as_str() {
                "tap" | "taps" => (valid_brew_tap, "USER/REPO"),
                "mas" => (valid_mas_id, "the numeric App Store id"),
                "vscode" => (valid_vscode_extension, "publisher.name[@version]"),
                "whalebrew" => (valid_whalebrew_image, "a Docker image reference"),
                _ => (valid_brew_package, ""),
            };
            if let Some(bad) = values.iter().find(|v| !valid(v)) {
                return Err(if hint.is_empty() {
                    format!("manul: {source}: invalid Homebrew package name '{bad}'")
                } else {
                    format!("manul: {source}: invalid [brew] {key} entry '{bad}'; use {hint}")
                });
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
                // Written by `write_brew_config` (src/app/commands/brew.rs) for legacy `packages`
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
    pub(crate) fn apply_cargo(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [cargo] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "tools" => {
                    let tools = strings(value.clone(), source, key)?;
                    let mut seen = std::collections::BTreeSet::new();
                    for tool in &tools {
                        let Some((name, _)) = cargo_tool_spec(tool) else {
                            return Err(format!(
                                "manul: {source}: invalid Cargo crate name '{tool}' in [cargo].tools (must start with A-Z a-z 0-9; allowed characters: A-Z a-z 0-9 _ -; max 64; optionally pinned as name@MAJOR.MINOR.PATCH)"
                            ));
                        };
                        if !seen.insert(normalize_cargo_name(name)) {
                            return Err(format!(
                                "manul: {source}: duplicate Cargo crate '{name}' in [cargo].tools"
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
    pub(crate) fn apply_npm(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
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
    pub(crate) fn apply_uv(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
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
    /// Applies the strictly validated `[sdkman]` table.
    pub(crate) fn apply_sdkman(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [sdkman] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "candidates" => {
                    let candidates = strings(value.clone(), source, key)?;
                    let mut seen = std::collections::BTreeSet::new();
                    for candidate in &candidates {
                        if !valid_sdkman_candidate(candidate) {
                            return Err(format!(
                                "manul: {source}: invalid SDKMAN candidate '{candidate}' in [sdkman].candidates (must start with a-z or 0-9; allowed characters: a-z 0-9 _ -; max 64)"
                            ));
                        }
                        if !seen.insert(candidate.as_str()) {
                            return Err(format!(
                                "manul: {source}: duplicate SDKMAN candidate '{candidate}' in [sdkman].candidates"
                            ));
                        }
                    }
                    self.sdkman_candidates = candidates;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [sdkman]")),
            }
        }
        Ok(())
    }
    /// Applies the strictly validated `[xcode]` table. Apple credentials are
    /// deliberately not configurable here; xcodes prompts for them itself.
    pub(crate) fn apply_xcode(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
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
    pub(crate) fn apply_chezmoi(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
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
    /// Applies the strictly validated `[cleanup]` table. Only the broad,
    /// non-path-scoped docker prune is configurable; cache paths are a
    /// curated compiled-in list.
    pub(crate) fn apply_cleanup(&mut self, value: toml::Value, source: &str) -> Result<(), String> {
        let table = value
            .as_table()
            .ok_or_else(|| format!("manul: {source}: [cleanup] must be a table"))?;
        for (key, value) in table {
            match key.as_str() {
                "docker" => {
                    self.cleanup_docker = value.as_bool().ok_or_else(|| {
                        format!("manul: {source}: 'docker' in [cleanup] expects a bool")
                    })?;
                }
                _ => return Err(format!("manul: {source}: unknown key '{key}' in [cleanup]")),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicting_brew_keys_are_rejected() {
        // GitHub issue #180: the alphabetically last key used to win.
        for toml in [
            "[brew]\nbrews = [\"jq\"]\npackages = [\"gh\"]",
            "[brew]\ncasks = [\"docker\"]\npackages = [\"gh\"]",
            "[brew]\nformulas = [\"jq\"]\npackages = [\"gh\"]",
            "[brew]\nunresolved_packages = [\"x\"]\npackages = [\"gh\"]",
            "[brew]\ntap = [\"a/b\"]\ntaps = [\"c/d\"]",
            "[brew]\nbrews = [\"jq\"]\nformulas = [\"gh\"]",
        ] {
            let err = Config::default().apply_str(toml, "x").unwrap_err();
            assert!(err.contains("conflict"), "{toml}: {err}");
        }
    }

    #[test]
    fn legacy_packages_with_tap_still_loads() {
        let mut c = Config::default();
        c.apply_str("[brew]\ntap = [\"a/b\"]\npackages = [\"gh\"]", "x")
            .unwrap();
        assert_eq!(c.brew_taps, vec!["a/b"]);
        assert_eq!(c.legacy_brew_packages, vec!["gh"]);
    }

    #[test]
    fn cask_settings_default_parse_and_layer() {
        let mut c = Config::default();
        assert_eq!(c.brew_cask_upgrade, CaskUpgradeScope::All);
        assert!(!c.brew_cask_greedy);
        c.apply_str("[brew]\ncasks = [\"docker\"]", "x").unwrap();
        c.apply_str(
            "[brew]\ncask_upgrade = \"configured\"\ncask_greedy = true",
            "x",
        )
        .unwrap();
        assert_eq!(c.brew_cask_upgrade, CaskUpgradeScope::Configured);
        assert!(c.brew_cask_greedy);
        assert_eq!(c.brew_casks, vec!["docker"], "settings keep package lists");
        c.apply_str("[brew]\nbrews = [\"jq\"]", "x").unwrap();
        assert_eq!(c.brew_cask_upgrade, CaskUpgradeScope::Configured);
        assert!(c.brew_cask_greedy, "unset keys keep the prior layer");
        c.apply_str("[brew]\ncask_upgrade = \"all\"", "x").unwrap();
        assert_eq!(c.brew_cask_upgrade, CaskUpgradeScope::All);
    }

    #[test]
    fn rejects_invalid_cask_settings() {
        for (toml, key) in [
            ("[brew]\ncask_upgrade = \"some\"", "cask_upgrade"),
            ("[brew]\ncask_upgrade = true", "cask_upgrade"),
            ("[brew]\ncask_greedy = \"yes\"", "cask_greedy"),
        ] {
            let err = Config::default().apply_str(toml, "x").unwrap_err();
            assert!(err.contains(key), "{toml}: {err}");
        }
        let err = Config::default()
            .apply_str("[brew]\ncask_upgrade = \"some\"", "x")
            .unwrap_err();
        assert!(err.contains("\"configured\""), "{err}");
    }

    #[test]
    fn cleanup_docker_defaults_off_and_parses_bool() {
        let mut c = Config::default();
        assert!(!c.cleanup_docker);
        c.apply_str("[cleanup]\ndocker = true", "x").unwrap();
        assert!(c.cleanup_docker);
        c.apply_str("[cleanup]\n", "x").unwrap();
        assert!(c.cleanup_docker, "unset docker keeps the prior layer");
        c.apply_str("[cleanup]\ndocker = false", "x").unwrap();
        assert!(!c.cleanup_docker);
    }

    #[test]
    fn rejects_invalid_cleanup_table() {
        for bad in [
            "cleanup = true",
            "[cleanup]\ndocker = \"yes\"",
            "[cleanup]\ndocker = 1",
            "[cleanup]\npaths = [\"Library/Caches\"]",
        ] {
            assert!(Config::default().apply_str(bad, "x").is_err(), "{bad}");
        }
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
            "[cargo]\ntools = [\"cargo-edit\", \"cargo_nextest\", \"ripgrep@14.1.0\"]\nupdate_all = true",
            "x",
        )
        .unwrap();
        assert_eq!(
            c.cargo_tools,
            vec!["cargo-edit", "cargo_nextest", "ripgrep@14.1.0"]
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
            "[cargo]\ntools = [\"a@^1.0.0\"]",
            "[cargo]\ntools = [\"a@1.0.0\", \"a\"]",
            "[cargo]\ntools = [\"a/b\"]",
            "[cargo]\ntools = [\"a;rm\"]",
            "[cargo]\ntools = [\"é\"]",
            "[cargo]\ntools = [\"dup\", \"dup\"]",
            "[cargo]\ntools = [\"cargo-nextest\", \"cargo_nextest\"]",
            "[cargo]\ntools = [\"Cargo-Nextest@0.9.72\", \"cargo_nextest\"]",
            long.as_str(),
        ] {
            assert!(Config::default().apply_str(bad, "x").is_err(), "{bad}");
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
    fn sdkman_defaults_to_kotlintoolchain() {
        let c = Config::default();
        assert_eq!(c.sdkman_candidates, vec!["kotlintoolchain"]);
    }

    #[test]
    fn parses_sdkman_table() {
        let mut c = Config::default();
        c.apply_str(
            "[sdkman]\ncandidates = [\"java\", \"kotlin\", \"spring-boot\"]",
            "x",
        )
        .unwrap();
        assert_eq!(c.sdkman_candidates, vec!["java", "kotlin", "spring-boot"]);
        c.apply_str("[sdkman]", "x").unwrap();
        assert_eq!(
            c.sdkman_candidates,
            vec!["java", "kotlin", "spring-boot"],
            "unset candidates keeps the prior layer"
        );
        c.apply_str("[sdkman]\ncandidates = []", "x").unwrap();
        assert!(c.sdkman_candidates.is_empty());
    }

    #[test]
    fn rejects_invalid_sdkman_table() {
        for bad in [
            "sdkman = []",
            "[sdkman]\nunknown = []",
            "[sdkman]\ncandidates = \"java\"",
            "[sdkman]\ncandidates = [1]",
            "[sdkman]\ncandidates = [\"\"]",
            "[sdkman]\ncandidates = [\"--help\"]",
            "[sdkman]\ncandidates = [\"-y\"]",
            "[sdkman]\ncandidates = [\"java 21\"]",
            "[sdkman]\ncandidates = [\"java;rm\"]",
            "[sdkman]\ncandidates = [\"Java\"]",
            "[sdkman]\ncandidates = [\"java\", \"java\"]",
        ] {
            assert!(Config::default().apply_str(bad, "x").is_err(), "{bad}");
        }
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
}
