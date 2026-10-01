use crate::app::paths::write_atomic;
use crate::app::steps::brew::{
    brew_item_installed, mas_app_installed, vscode_extension_installed, whalebrew_installed_command,
};
use crate::config::{Config, USER_CONFIG_TEMPLATE, table_header, valid_brew_package};
use crate::runner::have;
use std::fs;
use std::io;
use std::process::Command;

pub(crate) fn brew_command(config: &mut Config, args: &[String]) -> Result<i32, String> {
    let usage = "usage: manul brew install|update|uninstall [--]TYPE PACKAGE\n\
                 TYPE: brew|formula|cask|mas|vscode|whalebrew\n\
                 the TYPE argument may omit --; formulae and casks also support the legacy PACKAGE-only form";
    let (action, kind, package) = match args {
        [action, package] => (action.as_str(), "auto", package),
        [action, kind, package] => {
            let kind = kind.strip_prefix("--").unwrap_or(kind);
            if !matches!(
                kind,
                "brew" | "formula" | "cask" | "mas" | "vscode" | "whalebrew"
            ) {
                return Err(usage.into());
            }
            (action.as_str(), kind, package)
        }
        _ => return Err(usage.into()),
    };
    if !matches!(action, "install" | "update" | "uninstall") {
        return Err(usage.into());
    }
    if !valid_brew_package(package) {
        return Err(format!("error: invalid package name: {package}"));
    }
    let kind = if kind == "formula" { "brew" } else { kind };
    if kind == "whalebrew" && !have("whalebrew") {
        return Err("error: whalebrew is not installed".into());
    }
    let required = match (kind, action) {
        ("auto" | "brew" | "cask", _) => "brew",
        ("vscode", _) => "code",
        ("whalebrew", "update") => "docker",
        (other, _) => other,
    };
    if !have(required) {
        return Err(format!("error: {required} is not installed"));
    }
    let installed = managed_item_installed(kind, package);
    if action == "install" {
        if !installed && !managed_item_command("install", kind, package)? {
            return Ok(1);
        }
        let saved_kind = if kind == "auto" {
            if brew_item_installed("cask", package) {
                "cask"
            } else {
                "brew"
            }
        } else {
            kind
        };
        if config_contains(config, saved_kind, package) {
            println!("already in {}: {package}", config.user_config().display());
        } else {
            config_add(config, saved_kind, package.clone());
            save_brew(config)?;
            println!("added to {}: {package}", config.user_config().display());
        }
    } else if action == "update" {
        if !installed {
            return Err(format!("error: {package} is not installed"));
        }
        let update_kind = if kind == "auto" && brew_item_installed("cask", package) {
            "cask"
        } else {
            kind
        };
        if !managed_item_command("update", update_kind, package)? {
            return Ok(1);
        }
    } else if action == "uninstall" {
        if installed && !managed_item_command("uninstall", kind, package)? {
            return Ok(1);
        }
        if config_remove(config, kind, package) {
            save_brew(config)?;
            println!("removed from {}: {package}", config.user_config().display());
        } else {
            println!("not in {}: {package}", config.user_config().display());
        }
    }
    Ok(0)
}

fn managed_item_installed(kind: &str, package: &str) -> bool {
    match kind {
        "auto" => brew_item_installed("package", package),
        "brew" | "cask" => brew_item_installed(kind, package),
        "mas" => mas_app_installed(package),
        "vscode" => vscode_extension_installed(package),
        "whalebrew" => whalebrew_installed_command(package).is_some(),
        _ => false,
    }
}

fn managed_item_command(action: &str, kind: &str, package: &str) -> Result<bool, String> {
    let mut command = match (action, kind) {
        ("install", "auto") => {
            let mut command = Command::new("brew");
            command.args(["install", package]);
            command
        }
        ("install", "brew") => {
            let mut command = Command::new("brew");
            command.args(["install", "--formula", package]);
            command
        }
        ("install", "cask") => {
            let mut command = Command::new("brew");
            command.args(["install", "--cask", package]);
            command
        }
        ("install", "mas") => {
            let mut command = Command::new("mas");
            command.args(["install", package]);
            command
        }
        ("install", "vscode") => {
            let mut command = Command::new("code");
            command.args(["--install-extension", package]);
            command
        }
        ("install", "whalebrew") => {
            let mut command = Command::new("whalebrew");
            command.args(["install", package]);
            command
        }
        ("update", "auto" | "brew") => {
            let mut command = Command::new("brew");
            command.args(["upgrade", "--formula", package]);
            command
        }
        ("update", "cask") => {
            let mut command = Command::new("brew");
            command.args(["upgrade", "--cask", "--yes", "--no-quit", package]);
            command
        }
        ("update", "mas") => {
            let mut command = Command::new("mas");
            command.args(["update", package]);
            command
        }
        ("update", "vscode") => {
            let mut command = Command::new("code");
            command.args(["--install-extension", package, "--force"]);
            command
        }
        ("update", "whalebrew") => {
            let mut command = Command::new("docker");
            command.args(["pull", package]);
            command
        }
        ("uninstall", "auto") => {
            let mut command = Command::new("brew");
            command.args(["uninstall", package]);
            command
        }
        ("uninstall", "brew") => {
            let mut command = Command::new("brew");
            command.args(["uninstall", "--formula", package]);
            command
        }
        ("uninstall", "cask") => {
            let mut command = Command::new("brew");
            command.args(["uninstall", "--cask", package]);
            command
        }
        ("uninstall", "mas") => {
            let mut command = Command::new("mas");
            command.args(["uninstall", package]);
            command
        }
        ("uninstall", "vscode") => {
            let mut command = Command::new("code");
            command.args(["--uninstall-extension", package]);
            command
        }
        ("uninstall", "whalebrew") => {
            let installed_command = whalebrew_installed_command(package)
                .ok_or_else(|| format!("error: Whalebrew image is not installed: {package}"))?;
            let mut command = Command::new("whalebrew");
            command.args(["uninstall", &installed_command]);
            command
        }
        _ => return Err("error: unsupported package operation".into()),
    };
    command
        .status()
        .map(|status| status.success())
        .map_err(|error| error.to_string())
}

/// Whether config entry `item` names the same `kind` package as `package`.
/// Homebrew names are case-insensitive, and a tap-qualified entry
/// (`user/tap/name`) matches its bare name (`name`) and vice versa; two
/// different fully qualified names never match. VS Code extension ids are
/// case-insensitive (as in the installed check); other kinds compare exactly.
fn same_package(kind: &str, item: &str, package: &str) -> bool {
    match kind {
        "brew" | "cask" | "auto" => {
            if item.contains('/') && package.contains('/') {
                return item.eq_ignore_ascii_case(package);
            }
            let short = |name: &str| name.rsplit('/').next().unwrap_or(name).to_owned();
            short(item).eq_ignore_ascii_case(&short(package))
        }
        "vscode" => item.eq_ignore_ascii_case(package),
        _ => item == package,
    }
}

fn config_contains(config: &Config, kind: &str, package: &str) -> bool {
    let has = |items: &[String]| items.iter().any(|item| same_package(kind, item, package));
    match kind {
        "brew" => has(&config.brew_brews) || has(&config.legacy_brew_packages),
        "cask" => has(&config.brew_casks) || has(&config.legacy_brew_packages),
        "mas" => has(&config.brew_mas),
        "vscode" => has(&config.brew_vscode),
        "whalebrew" => has(&config.brew_whalebrew),
        _ => false,
    }
}

fn config_add(config: &mut Config, kind: &str, package: String) {
    match kind {
        "brew" => config.brew_brews.push(package),
        "cask" => config.brew_casks.push(package),
        "mas" => config.brew_mas.push(package),
        "vscode" => config.brew_vscode.push(package),
        "whalebrew" => config.brew_whalebrew.push(package),
        _ => {}
    }
}

fn config_remove(config: &mut Config, kind: &str, package: &str) -> bool {
    let before = config.brew_brews.len()
        + config.brew_casks.len()
        + config.brew_mas.len()
        + config.brew_vscode.len()
        + config.brew_whalebrew.len()
        + config.legacy_brew_packages.len();
    let drop = |items: &mut Vec<String>| items.retain(|item| !same_package(kind, item, package));
    match kind {
        // `config_contains` also matches untyped legacy entries for these
        // kinds; drop them too, or `save_brew` would migrate them back.
        "brew" => {
            drop(&mut config.brew_brews);
            drop(&mut config.legacy_brew_packages);
        }
        "cask" => {
            drop(&mut config.brew_casks);
            drop(&mut config.legacy_brew_packages);
        }
        "mas" => drop(&mut config.brew_mas),
        "vscode" => drop(&mut config.brew_vscode),
        "whalebrew" => drop(&mut config.brew_whalebrew),
        "auto" => {
            drop(&mut config.brew_brews);
            drop(&mut config.brew_casks);
            drop(&mut config.legacy_brew_packages);
        }
        _ => {}
    }
    before
        != config.brew_brews.len()
            + config.brew_casks.len()
            + config.brew_mas.len()
            + config.brew_vscode.len()
            + config.brew_whalebrew.len()
            + config.legacy_brew_packages.len()
}

/// Homebrew's own classification of a package name, independent of whether
/// it happens to be installed right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrewKind {
    Formula,
    Cask,
    /// Homebrew has no formula or cask by this name, claims both (a
    /// same-named formula+cask pair), or could not be queried at all
    /// (offline, `brew` missing, malformed output). The caller must not
    /// guess in this case.
    Unresolved,
}

/// Classifies `brew info --json=v2 PACKAGE`-shaped JSON: a legacy package
/// name is a formula when only `formulae` is non-empty, a cask when only
/// `casks` is non-empty, and unresolved otherwise (neither present, both
/// present, or the JSON itself is not the expected shape).
fn brew_info_kind(json: &str) -> BrewKind {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
        return BrewKind::Unresolved;
    };
    let is_non_empty_array = |key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_array)
            .is_some_and(|a| !a.is_empty())
    };
    match (is_non_empty_array("formulae"), is_non_empty_array("casks")) {
        (true, false) => BrewKind::Formula,
        (false, true) => BrewKind::Cask,
        _ => BrewKind::Unresolved,
    }
}

/// Queries Homebrew metadata for `package`'s real type, regardless of
/// whether it is currently installed.
fn brew_lookup_kind(package: &str) -> BrewKind {
    let Ok(output) = Command::new("brew")
        .args(["info", "--json=v2", package])
        .output()
    else {
        return BrewKind::Unresolved;
    };
    brew_info_kind(&String::from_utf8_lossy(&output.stdout))
}

/// Resolves a legacy `packages` entry to its real Homebrew type. Trusts a
/// currently-installed state first (cheap and unambiguous), then falls back
/// to querying Homebrew metadata so an absent cask is never misclassified as
/// a formula (see GitHub issue #117).
fn classify_legacy_brew_package(package: &str) -> BrewKind {
    if brew_item_installed("cask", package) {
        BrewKind::Cask
    } else if brew_item_installed("brew", package) {
        BrewKind::Formula
    } else {
        brew_lookup_kind(package)
    }
}

/// Drains `config.legacy_brew_packages`, classifying each entry with
/// `classify` and sorting it into `brew_casks`/`brew_brews`, or leaving it in
/// `legacy_brew_packages` when unresolved so callers never guess. Takes the
/// classifier as a parameter so this migration logic is unit-testable
/// without shelling out to a real `brew` (see the tests module).
fn migrate_legacy_brew_packages(config: &mut Config, classify: impl Fn(&str) -> BrewKind) {
    for p in std::mem::take(&mut config.legacy_brew_packages) {
        match classify(&p) {
            BrewKind::Cask => {
                if !config.brew_casks.contains(&p) {
                    config.brew_casks.push(p);
                }
            }
            BrewKind::Formula => {
                if !config.brew_brews.contains(&p) {
                    config.brew_brews.push(p);
                }
            }
            BrewKind::Unresolved => {
                // Don't guess: keep it as an unresolved legacy entry (see
                // the "unresolved_packages" key below) rather than writing
                // it into `brews`/`casks` under an assumed type.
                if !config.legacy_brew_packages.contains(&p) {
                    config.legacy_brew_packages.push(p);
                }
            }
        }
    }
}

fn save_brew(config: &mut Config) -> Result<(), String> {
    migrate_legacy_brew_packages(config, classify_legacy_brew_package);
    write_brew_config(config)
}

/// Rewrites the user's `[brew]` table from `config`'s current in-memory
/// state (no classification — that is `migrate_legacy_brew_packages`'s job).
/// Split out from `save_brew` so the on-disk rendering/round-trip can be unit
/// tested without invoking a real `brew` process.
fn write_brew_config(config: &mut Config) -> Result<(), String> {
    fs::create_dir_all(&config.config_dir).map_err(|e| e.to_string())?;
    let path = config.user_config();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => USER_CONFIG_TEMPLATE.into(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    // Older manul versions could mis-save root-level settings after [brew];
    // `Config::apply_str` already recovers those into memory. Since the
    // rewrite below discards every physical line inside [brew], capture the
    // recognized ones here so they get written back at the root instead of
    // being silently dropped.
    let recovered = crate::config::misplaced_root_settings(&text)?;
    let mut out = Vec::new();
    let mut in_brew = false;
    for line in text.lines() {
        if let Some(name) = table_header(line) {
            in_brew = name == "brew";
            if in_brew {
                continue;
            }
        }
        if !in_brew {
            out.push(line.to_owned());
        }
    }
    if !recovered.is_empty() {
        let mut table = toml::Table::new();
        for (key, value) in recovered {
            table.insert(key, value);
        }
        let rendered = toml::to_string(&table)
            .map_err(|e| format!("failed to render recovered settings: {e}"))?
            .trim_end()
            .to_owned();
        // Root keys must precede the first table header, or they would
        // silently land inside whichever table happens to come last.
        let at = out
            .iter()
            .position(|line| table_header(line).is_some())
            .unwrap_or(0);
        out.splice(at..at, [rendered, String::new()]);
    }
    out.push(String::new());
    out.push("[brew]".into());
    for (key, values) in [
        ("taps", &config.brew_taps),
        ("brews", &config.brew_brews),
        ("casks", &config.brew_casks),
        ("mas", &config.brew_mas),
        ("vscode", &config.brew_vscode),
        ("whalebrew", &config.brew_whalebrew),
        ("unresolved_packages", &config.legacy_brew_packages),
    ] {
        out.push(format!("{key} = ["));
        out.extend(values.iter().map(|v| format!("  \"{v}\",")));
        out.push("]".into());
    }
    let rendered = format!("{}\n", out.join("\n"));
    toml::from_str::<toml::Table>(&rendered)
        .map_err(|e| format!("refusing to write invalid Homebrew configuration: {e}"))?;
    write_atomic(&path, rendered.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // GitHub issue #117: an absent cask must never be classified as a
    // formula. `brew_info_kind` parses `brew info --json=v2`-shaped JSON
    // directly, so these cases run without invoking the real `brew` binary.
    #[test]
    fn brew_info_kind_recognizes_a_cask_only_package() {
        let json = r#"{
            "formulae": [],
            "casks": [{"token": "visual-studio-code", "name": ["Visual Studio Code"]}]
        }"#;
        assert_eq!(brew_info_kind(json), BrewKind::Cask);
    }

    #[test]
    fn brew_info_kind_recognizes_a_formula_only_package() {
        let json = r#"{
            "formulae": [{"name": "jq", "full_name": "jq"}],
            "casks": []
        }"#;
        assert_eq!(brew_info_kind(json), BrewKind::Formula);
    }

    #[test]
    fn brew_info_kind_is_unresolved_for_an_unknown_package() {
        let json = r#"{"formulae": [], "casks": []}"#;
        assert_eq!(brew_info_kind(json), BrewKind::Unresolved);
    }

    #[test]
    fn brew_info_kind_is_unresolved_when_formula_and_cask_both_match() {
        // A same-named formula+cask pair (e.g. some `brew tap` collisions):
        // ambiguous, so the caller must not guess.
        let json = r#"{
            "formulae": [{"name": "ambiguous"}],
            "casks": [{"token": "ambiguous"}]
        }"#;
        assert_eq!(brew_info_kind(json), BrewKind::Unresolved);
    }

    #[test]
    fn brew_info_kind_is_unresolved_for_malformed_or_unexpected_json() {
        assert_eq!(brew_info_kind("not json"), BrewKind::Unresolved);
        assert_eq!(brew_info_kind(""), BrewKind::Unresolved);
        assert_eq!(brew_info_kind("[]"), BrewKind::Unresolved);
        assert_eq!(
            brew_info_kind(r#"{"unrelated": true}"#),
            BrewKind::Unresolved
        );
    }

    #[test]
    fn explicit_type_uninstall_removes_legacy_entry() {
        // GitHub issue #181: the leftover legacy entry was migrated back into
        // `brews` on save and reinstalled on the next run.
        for kind in ["brew", "cask"] {
            let mut config = Config {
                legacy_brew_packages: vec!["foo".to_string(), "bar".to_string()],
                ..Config::default()
            };
            assert!(config_contains(&config, kind, "foo"));
            assert!(config_remove(&mut config, kind, "foo"));
            assert_eq!(config.legacy_brew_packages, vec!["bar".to_string()]);
            assert!(!config_contains(&config, kind, "foo"));
        }
    }

    #[test]
    fn short_and_tap_qualified_names_match_each_other() {
        // GitHub issue #245: `manul brew uninstall mole` left the
        // `tw93/tap/mole` entry behind, so the next run reinstalled it.
        for kind in ["brew", "cask", "auto"] {
            let mut config = Config {
                brew_brews: vec!["tw93/tap/mole".to_string(), "jq".to_string()],
                brew_casks: vec!["tw93/tap/mole".to_string()],
                ..Config::default()
            };
            let probe = if kind == "auto" { "brew" } else { kind };
            assert!(config_contains(&config, probe, "mole"));
            assert!(config_contains(&config, probe, "Tw93/Tap/Mole"));
            assert!(!config_contains(&config, probe, "other/tap/mole"));
            assert!(config_remove(&mut config, kind, "mole"));
            assert!(!config_contains(&config, probe, "mole"));
        }
        let config = Config {
            brew_brews: vec!["mole".to_string()],
            ..Config::default()
        };
        assert!(config_contains(&config, "brew", "tw93/tap/mole"));
    }

    #[test]
    fn vscode_ids_match_case_insensitively() {
        let mut config = Config {
            brew_vscode: vec!["MS-Python.Python".to_string()],
            brew_mas: vec!["497799835".to_string()],
            ..Config::default()
        };
        assert!(config_contains(&config, "vscode", "ms-python.python"));
        assert!(config_remove(&mut config, "vscode", "ms-python.python"));
        assert!(config.brew_vscode.is_empty());
        assert!(!config_contains(&config, "mas", "49779983"));
    }

    #[test]
    fn migrate_legacy_brew_packages_sorts_by_classification() {
        // Reproduces GitHub issue #117 at the migration-logic level, with a
        // fake classifier standing in for a real `brew info` query so this
        // test is hermetic and needs no `brew` binary.
        let mut config = Config {
            brew_brews: Vec::new(),
            legacy_brew_packages: vec![
                "docker".to_string(),
                "jq".to_string(),
                "totally-unknown-package-xyz".to_string(),
            ],
            ..Config::default()
        };
        migrate_legacy_brew_packages(&mut config, |p| match p {
            "docker" => BrewKind::Cask,
            "jq" => BrewKind::Formula,
            _ => BrewKind::Unresolved,
        });
        assert_eq!(config.brew_casks, vec!["docker".to_string()]);
        assert_eq!(config.brew_brews, vec!["jq".to_string()]);
        // An absent cask must never end up in `brews` (the bug in #117), nor
        // must an unresolved entry be silently dropped.
        assert_eq!(
            config.legacy_brew_packages,
            vec!["totally-unknown-package-xyz".to_string()]
        );
    }

    #[test]
    fn migrate_legacy_brew_packages_does_not_duplicate_existing_entries() {
        let mut config = Config {
            brew_casks: vec!["docker".to_string()],
            legacy_brew_packages: vec!["docker".to_string()],
            ..Config::default()
        };
        migrate_legacy_brew_packages(&mut config, |_| BrewKind::Cask);
        assert_eq!(config.brew_casks, vec!["docker".to_string()]);
    }

    #[test]
    fn write_brew_config_retains_unresolved_packages_alongside_typed_entries() {
        // The rewritten file must round-trip an unresolved legacy entry
        // together with already-typed brews/casks — and, critically, a
        // reload must not let `unresolved_packages` clobber them (unlike
        // the legacy full-override `packages` key; see src/config/sections.rs
        // apply_brew).
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            brew_brews: vec!["jq".to_string()],
            brew_casks: vec!["docker".to_string()],
            legacy_brew_packages: vec!["totally-unknown-package-xyz".to_string()],
            ..Config::default()
        };
        write_brew_config(&mut config).unwrap();

        let mut reloaded = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        reloaded.apply_file(&reloaded.user_config()).unwrap();
        assert_eq!(reloaded.brew_brews, vec!["jq".to_string()]);
        assert_eq!(reloaded.brew_casks, vec!["docker".to_string()]);
        assert_eq!(
            reloaded.legacy_brew_packages,
            vec!["totally-unknown-package-xyz".to_string()]
        );
    }

    fn write_and_reload(text: &str) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        let path = config.user_config();
        fs::write(&path, text).unwrap();
        config.apply_file(&path).unwrap();
        config.brew_brews.push("gh".to_string());
        write_brew_config(&mut config).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        (dir, saved)
    }

    #[test]
    fn write_brew_config_keeps_table_after_commented_header() {
        // GitHub issue #173: `[npm] # js tools` was not seen as a header, so
        // it and its keys were dropped along with [brew].
        let (_dir, saved) = write_and_reload(
            "[brew]\nbrews = [\"jq\"]\n\n[npm] # js tools\ntools = [\"typescript\"]\n",
        );
        assert!(saved.contains("[npm] # js tools"), "{saved}");
        let parsed: toml::Table = toml::from_str(&saved).unwrap();
        assert_eq!(parsed["npm"]["tools"][0].as_str(), Some("typescript"));
        assert_eq!(parsed["brew"]["brews"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn write_brew_config_replaces_commented_brew_header() {
        let (_dir, saved) = write_and_reload("[brew] # packages\nbrews = [\"jq\"]\n");
        assert_eq!(saved.matches("[brew]").count(), 1, "{saved}");
        let parsed: toml::Table = toml::from_str(&saved).unwrap();
        assert_eq!(parsed["brew"]["brews"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn write_brew_config_refuses_to_overwrite_an_unreadable_config() {
        // GitHub issue #174: any read error used to fall back to the template.
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        fs::write(config.user_config(), b"\xff\xfe not utf-8").unwrap();
        assert!(write_brew_config(&mut config).is_err());
        assert_eq!(
            fs::read(config.user_config()).unwrap(),
            b"\xff\xfe not utf-8"
        );
    }

    #[cfg(unix)]
    #[test]
    fn write_brew_config_follows_symlink_and_keeps_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("dotfiles.toml");
        let config_dir = dir.path().join("manul");
        fs::create_dir(&config_dir).unwrap();
        fs::write(&real, "[brew]\nbrews = [\"jq\"]\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        let mut config = Config {
            config_dir,
            ..Config::default()
        };
        let link = config.user_config();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        config.brew_brews = vec!["gh".to_string()];
        write_brew_config(&mut config).unwrap();
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(fs::read_to_string(&real).unwrap().contains("\"gh\""));
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn write_brew_config_keeps_recovered_root_settings_before_first_table() {
        // GitHub issue #199: recovered root keys were appended after the last
        // kept table, so `source_repo` ended up inside [npm].
        let (dir, saved) = write_and_reload(
            "[uv]\ntools = [\"ruff\"]\n\n[brew]\nbrews = [\"jq\"]\nsource_repo = \"me/x\"\n\n[npm]\ntools = [\"typescript\"]\n",
        );
        let parsed: toml::Table = toml::from_str(&saved).unwrap();
        assert_eq!(parsed["source_repo"].as_str(), Some("me/x"), "{saved}");
        assert!(parsed["uv"].get("source_repo").is_none(), "{saved}");
        assert!(parsed["npm"].get("source_repo").is_none(), "{saved}");
        assert_eq!(parsed["uv"]["tools"][0].as_str(), Some("ruff"));
        assert_eq!(parsed["npm"]["tools"][0].as_str(), Some("typescript"));
        let mut reloaded = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        reloaded.apply_file(&reloaded.user_config()).unwrap();
        assert_eq!(reloaded.source_repo, "me/x");
        assert_eq!(
            reloaded.brew_brews,
            vec!["jq".to_string(), "gh".to_string()]
        );
    }

    #[test]
    fn save_brew_preserves_root_settings_misplaced_after_brew_table() {
        // Reproduces GitHub issue #113: an older manul version wrote a root
        // key after [brew]; apply_file recovers it into memory, but save_brew
        // must not drop it from disk when it rewrites [brew].
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        let path = config.user_config();
        fs::write(
            &path,
            "[brew]\nbrews = [\"jq\"]\nsource_repo = \"other/repo\"\n",
        )
        .unwrap();
        config.apply_file(&path).unwrap();
        assert_eq!(config.source_repo, "other/repo");
        assert_eq!(config.brew_brews, vec!["jq".to_string()]);

        save_brew(&mut config).unwrap();

        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            !saved
                .lines()
                .skip_while(|l| l.trim() != "[brew]")
                .skip(1)
                .any(|l| l.trim_start().starts_with("source_repo")),
            "source_repo must not remain inside [brew]:\n{saved}"
        );
        assert!(
            saved.contains("source_repo"),
            "source_repo must be preserved at the root:\n{saved}"
        );

        // The rewritten file must itself load cleanly and keep both settings,
        // proving they round-trip through a second save without loss.
        let mut reloaded = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        reloaded.apply_file(&path).unwrap();
        assert_eq!(reloaded.source_repo, "other/repo");
        assert_eq!(reloaded.brew_brews, vec!["jq".to_string()]);

        save_brew(&mut reloaded).unwrap();
        let resaved = fs::read_to_string(&path).unwrap();
        assert!(resaved.contains("source_repo"));
    }
}
