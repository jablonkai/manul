use crate::app::commands::drift::drift_command;
use crate::app::paths::write_atomic;
use crate::app::steps::brew::{
    BrewInventory, PackageAction, brew_item_installed, list_stdout, mas_app_installed,
    package_argv, short_lower, tap_installed, valid_whalebrew_command, vscode_extension_id,
    vscode_extension_installed, whalebrew_installed_command,
};
use crate::config::{
    Config, USER_CONFIG_TEMPLATE, is_root_key, normalize_legacy_brew_toml, valid_brew_package,
    valid_brew_tap, valid_mas_id, valid_vscode_extension, valid_whalebrew_image,
};
use crate::projects::acquire_lock;
use crate::runner::have;
use std::fs;
use std::io;
use std::path::Path;
use std::process::Command;
use toml_edit::{Array, DocumentMut, Item, Table, Value};

pub(crate) fn brew_command(config: &mut Config, args: &[String]) -> Result<i32, String> {
    let usage = "usage: manul brew install|update|uninstall [--]TYPE PACKAGE\n\
                 \x20      manul brew drift\n\
                 TYPE: brew|formula|cask|tap|mas|vscode|whalebrew (tap: install|uninstall USER/REPO)\n\
                 the TYPE argument may omit --; formulae and casks also support the legacy PACKAGE-only form\n\
                 drift lists installed packages and taps that are not in the [brew] config";
    if args.first().map(String::as_str) == Some("drift") {
        if args.len() != 1 {
            return Err(usage.into());
        }
        return drift_command(config);
    }
    let (action, kind, package) = match args {
        [action, package] => (action.as_str(), "auto", package),
        [action, kind, package] => {
            let kind = kind.strip_prefix("--").unwrap_or(kind);
            if !matches!(
                kind,
                "brew" | "formula" | "cask" | "tap" | "mas" | "vscode" | "whalebrew"
            ) {
                return Err(usage.into());
            }
            (action.as_str(), kind, package)
        }
        _ => return Err(usage.into()),
    };
    if !matches!(action, "install" | "update" | "uninstall")
        || (kind == "tap" && action == "update")
    {
        return Err(usage.into());
    }
    let valid = match kind {
        // Reported with their own messages below.
        "tap" | "mas" => true,
        "vscode" => valid_vscode_extension(package),
        "whalebrew" => valid_whalebrew_image(package),
        _ => valid_brew_package(package),
    };
    if !valid {
        return Err(format!("error: invalid package name: {package}"));
    }
    if kind == "tap" && !valid_brew_tap(package) {
        return Err(format!(
            "error: invalid tap name: {package} (use USER/REPO)"
        ));
    }
    if kind == "mas" && !valid_mas_id(package) {
        return Err(format!(
            "error: invalid Mac App Store id: {package} (use the numeric id from `mas list`)"
        ));
    }
    let kind = if kind == "formula" { "brew" } else { kind };
    if kind == "whalebrew" && !have("whalebrew") {
        return Err("error: whalebrew is not installed".into());
    }
    let required = match (kind, action) {
        ("auto" | "brew" | "cask" | "tap", _) => "brew",
        ("vscode", _) => "code",
        ("whalebrew", "update") => "docker",
        (other, _) => other,
    };
    if !have(required) {
        return Err(format!("error: {required} is not installed"));
    }
    // An unknown state counts as "not installed" for install (which then just
    // runs the native command), but blocks an uninstall so the config entry of
    // a still-installed item is never dropped (issue #348), and an update so
    // the broken tool is reported instead of "not installed" (issue #403).
    let installed = match managed_item_installed(action, kind, package) {
        Ok(installed) => installed,
        Err(error) if action != "install" => return Err(error),
        Err(_) => false,
    };
    if action == "install" {
        if !installed && !managed_item_command("install", kind, package, config.brew_cask_greedy)? {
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
        if edit_brew_config(config, BrewEdit::Add, saved_kind, package)? {
            println!("added to {}: {package}", config.user_config().display());
        } else {
            println!("already in {}: {package}", config.user_config().display());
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
        if !managed_item_command("update", update_kind, package, config.brew_cask_greedy)? {
            return Ok(1);
        }
    } else if action == "uninstall" {
        if installed && !managed_item_command("uninstall", kind, package, config.brew_cask_greedy)?
        {
            return Ok(1);
        }
        if edit_brew_config(config, BrewEdit::Remove, kind, package)? {
            println!("removed from {}: {package}", config.user_config().display());
        } else {
            println!("not in {}: {package}", config.user_config().display());
        }
    }
    Ok(0)
}

/// Whether `package` is installed; a failed `brew tap`, `mas list`,
/// `code --list-extensions` or `whalebrew list` probe is an error rather than
/// "not installed". For an install, a pinned VS Code extension
/// (`publisher.ext@1.2.3`) counts only in that version (issues #349, #405).
fn managed_item_installed(action: &str, kind: &str, package: &str) -> Result<bool, String> {
    let probe = match kind {
        "auto" => return Ok(brew_item_installed("package", package)),
        "brew" | "cask" => return Ok(brew_item_installed(kind, package)),
        "tap" => (tap_installed(package), "brew tap"),
        "mas" => (mas_app_installed(package), "mas list"),
        "vscode" => (
            vscode_extension_installed(package, action == "install"),
            "code --list-extensions",
        ),
        "whalebrew" => (
            whalebrew_installed_command(package)
                .ok()
                .map(|command| command.is_some()),
            "whalebrew list",
        ),
        _ => return Ok(false),
    };
    probe.0.ok_or_else(|| {
        format!(
            "error: could not determine whether {package} is installed (`{}` failed)",
            probe.1
        )
    })
}

fn managed_item_command(
    action: &str,
    kind: &str,
    package: &str,
    cask_greedy: bool,
) -> Result<bool, String> {
    let action = match action {
        "install" => PackageAction::Install,
        "update" => PackageAction::Update,
        "uninstall" => PackageAction::Uninstall,
        _ => return Err("error: unsupported package operation".into()),
    };
    let whalebrew_command;
    let package = if action == PackageAction::Uninstall && kind == "whalebrew" {
        whalebrew_command = whalebrew_installed_command(package)
            .map_err(|error| format!("error: {error}"))?
            .ok_or_else(|| format!("error: Whalebrew image is not installed: {package}"))?;
        if !valid_whalebrew_command(&whalebrew_command) {
            return Err(format!(
                "error: unexpected command name in `whalebrew list`: {whalebrew_command:?}"
            ));
        }
        whalebrew_command.as_str()
    } else if action == PackageAction::Uninstall && kind == "vscode" {
        vscode_extension_id(package)
    } else {
        package
    };
    let (program, args) = package_argv(action, kind, package, cask_greedy)
        .ok_or_else(|| "error: unsupported package operation".to_owned())?;
    let mut command = Command::new(program);
    command.args(args);
    command
        .status()
        .map(|status| status.success())
        .map_err(|error| error.to_string())
}

/// Whether config entry `item` names the same `kind` package as `package`.
/// Homebrew names are case-insensitive, and a tap-qualified entry
/// (`user/tap/name`) matches its bare name (`name`) and vice versa; two
/// different fully qualified names never match. Taps and VS Code extension ids
/// are case-insensitive (as in the installed checks), and a VS Code entry
/// matches regardless of its `@version` pin; other kinds compare exactly.
fn same_package(kind: &str, item: &str, package: &str) -> bool {
    match kind {
        "brew" | "cask" | "auto" => {
            if item.contains('/') && package.contains('/') {
                return item.eq_ignore_ascii_case(package);
            }
            let short = |name: &str| name.rsplit('/').next().unwrap_or(name).to_owned();
            short(item).eq_ignore_ascii_case(&short(package))
        }
        "tap" => item.eq_ignore_ascii_case(package),
        "vscode" => vscode_extension_id(item).eq_ignore_ascii_case(vscode_extension_id(package)),
        _ => item == package,
    }
}

/// Replaces the configured entry for the same VS Code extension id with
/// `package` (so a new or dropped version pin takes effect) and drops any
/// duplicate entries for that id. Returns whether the config changed; other
/// kinds are never rewritten.
fn config_replace_vscode_pin(config: &mut Config, kind: &str, package: &str) -> bool {
    if kind != "vscode" {
        return false;
    }
    let matching = config
        .brew_vscode
        .iter()
        .filter(|item| same_package(kind, item, package))
        .count();
    let exact = config
        .brew_vscode
        .iter()
        .any(|item| item.eq_ignore_ascii_case(package));
    if exact && matching == 1 {
        return false;
    }
    let mut replaced = false;
    config.brew_vscode.retain_mut(|item| {
        if !same_package(kind, item, package) {
            return true;
        }
        if replaced {
            return false;
        }
        replaced = true;
        package.clone_into(item);
        true
    });
    true
}

fn config_contains(config: &Config, kind: &str, package: &str) -> bool {
    let has = |items: &[String]| items.iter().any(|item| same_package(kind, item, package));
    match kind {
        "tap" => has(&config.brew_taps),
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
        "tap" => config.brew_taps.push(package),
        "brew" => config.brew_brews.push(package),
        "cask" => config.brew_casks.push(package),
        "mas" => config.brew_mas.push(package),
        "vscode" => config.brew_vscode.push(package),
        "whalebrew" => config.brew_whalebrew.push(package),
        _ => {}
    }
}

fn config_remove(config: &mut Config, kind: &str, package: &str) -> bool {
    let before = config.brew_taps.len()
        + config.brew_brews.len()
        + config.brew_casks.len()
        + config.brew_mas.len()
        + config.brew_vscode.len()
        + config.brew_whalebrew.len()
        + config.legacy_brew_packages.len();
    let drop = |items: &mut Vec<String>| items.retain(|item| !same_package(kind, item, package));
    match kind {
        // `config_contains` also matches untyped legacy entries for these
        // kinds; drop them too, or `edit_brew_config` would migrate them back.
        "brew" => {
            drop(&mut config.brew_brews);
            drop(&mut config.legacy_brew_packages);
        }
        "cask" => {
            drop(&mut config.brew_casks);
            drop(&mut config.legacy_brew_packages);
        }
        "tap" => drop(&mut config.brew_taps),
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
        != config.brew_taps.len()
            + config.brew_brews.len()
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

/// Classifies each of `packages` from one batched
/// `brew info --json=v2 PACKAGE...` output: a name is a formula when it
/// matches only formula entries (name, full name, aliases, old names), a cask
/// when it matches only cask entries (token, full token, old tokens), and
/// `None` when it matches neither or both, so the caller can confirm it
/// individually. Returns `None` for JSON that is not the expected shape.
fn brew_info_batch_kinds(json: &str, packages: &[&str]) -> Option<Vec<Option<BrewKind>>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let names = |list: &str, keys: &[&str]| -> Option<Vec<Vec<String>>> {
        Some(
            value
                .get(list)?
                .as_array()?
                .iter()
                .map(|entry| {
                    keys.iter()
                        .flat_map(|key| match entry.get(*key) {
                            Some(serde_json::Value::String(s)) => vec![s.as_str()],
                            Some(serde_json::Value::Array(items)) => {
                                items.iter().filter_map(serde_json::Value::as_str).collect()
                            }
                            _ => Vec::new(),
                        })
                        .map(short_lower)
                        .collect()
                })
                .collect(),
        )
    };
    let formulae = names(
        "formulae",
        &["name", "full_name", "aliases", "oldnames", "oldname"],
    )?;
    let casks = names("casks", &["token", "full_token", "old_tokens"])?;
    let matches = |entries: &[Vec<String>], key: &str| {
        entries.iter().any(|all| all.iter().any(|name| name == key))
    };
    Some(
        packages
            .iter()
            .map(|package| {
                let key = short_lower(package);
                match (matches(&formulae, &key), matches(&casks, &key)) {
                    (true, false) => Some(BrewKind::Formula),
                    (false, true) => Some(BrewKind::Cask),
                    _ => None,
                }
            })
            .collect(),
    )
}

/// Resolves legacy `packages` entries to their real Homebrew types. Trusts
/// the currently-installed inventory first (loaded once, cheap and
/// unambiguous), then classifies the rest with a single batched
/// `brew info --json=v2` so an absent cask is never misclassified as a
/// formula (see GitHub issue #117). Names the batch cannot settle (a failed
/// query, e.g. because one name is unknown, or an ambiguous match) fall back
/// to a per-name lookup. Names that are not valid package names are never
/// passed to `brew` and stay unresolved.
fn classify_legacy_brew_packages(packages: &[String]) -> Vec<BrewKind> {
    if packages.is_empty() {
        return Vec::new();
    }
    let inventory = BrewInventory::load();
    let mut kinds: Vec<Option<BrewKind>> = packages
        .iter()
        .map(|package| {
            if !valid_brew_package(package) {
                Some(BrewKind::Unresolved)
            } else if let Some(inventory) = &inventory {
                if inventory.contains("cask", package) {
                    Some(BrewKind::Cask)
                } else if inventory.contains("brew", package) {
                    Some(BrewKind::Formula)
                } else {
                    None
                }
            } else {
                None
            }
        })
        .collect();
    let pending: Vec<usize> = (0..packages.len())
        .filter(|&i| kinds[i].is_none())
        .collect();
    if !pending.is_empty() {
        let names: Vec<&str> = pending.iter().map(|&i| packages[i].as_str()).collect();
        let mut args = vec!["info", "--json=v2"];
        args.extend(&names);
        if let Some(batch) = list_stdout("brew", &args)
            .as_deref()
            .and_then(|json| brew_info_batch_kinds(json, &names))
        {
            for (&i, kind) in pending.iter().zip(batch) {
                kinds[i] = kind;
            }
        }
    }
    packages
        .iter()
        .zip(kinds)
        .map(|(package, kind)| kind.unwrap_or_else(|| brew_lookup_kind(package)))
        .collect()
}

/// Drains `config.legacy_brew_packages`, classifying all entries with one
/// `classify` call and sorting each into `brew_casks`/`brew_brews`, or leaving
/// it in `legacy_brew_packages` when unresolved so callers never guess. Takes
/// the classifier as a parameter so this migration logic is unit-testable
/// without shelling out to a real `brew` (see the tests module).
fn migrate_legacy_brew_packages(
    config: &mut Config,
    classify: impl FnOnce(&[String]) -> Vec<BrewKind>,
) {
    let packages = std::mem::take(&mut config.legacy_brew_packages);
    let kinds = classify(&packages);
    for (p, kind) in packages.into_iter().zip(kinds) {
        match kind {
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

/// The single `[brew]` list change one `manul brew` command saves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrewEdit {
    Add,
    Remove,
}

/// Applies only this command's add or remove of `package` (of `kind`) to the
/// `[brew]` config as it is on disk at save time, and writes it. The
/// read-modify-write runs under an exclusive `config.toml.lock`, so concurrent
/// `manul brew` runs, or a hand edit made during a long install, are never
/// overwritten by the snapshot loaded at startup. Returns whether the on-disk
/// config changed (`false`: already present for an add, absent for a remove);
/// `config`'s brew lists are refreshed from the saved state either way.
fn edit_brew_config(
    config: &mut Config,
    edit: BrewEdit,
    kind: &str,
    package: &str,
) -> Result<bool, String> {
    edit_brew_config_with(config, edit, kind, package, classify_legacy_brew_packages)
}

fn edit_brew_config_with(
    config: &mut Config,
    edit: BrewEdit,
    kind: &str,
    package: &str,
    classify: impl FnOnce(&[String]) -> Vec<BrewKind>,
) -> Result<bool, String> {
    fs::create_dir_all(&config.config_dir)
        .map_err(|e| format!("{}: {e}", config.config_dir.display()))?;
    let mut lock = config.user_config().into_os_string();
    lock.push(".lock");
    let _guard = acquire_lock(Path::new(&lock))?;
    let mut fresh = Config::load_in(config.config_dir.clone())?;
    let changed = match edit {
        BrewEdit::Add if config_contains(&fresh, kind, package) => {
            config_replace_vscode_pin(&mut fresh, kind, package)
        }
        BrewEdit::Add => {
            config_add(&mut fresh, kind, package.to_owned());
            true
        }
        BrewEdit::Remove => config_remove(&mut fresh, kind, package),
    };
    if changed {
        migrate_legacy_brew_packages(&mut fresh, classify);
        write_brew_config(&mut fresh)?;
    }
    config.brew_taps = fresh.brew_taps;
    config.brew_brews = fresh.brew_brews;
    config.brew_casks = fresh.brew_casks;
    config.brew_mas = fresh.brew_mas;
    config.brew_vscode = fresh.brew_vscode;
    config.brew_whalebrew = fresh.brew_whalebrew;
    config.legacy_brew_packages = fresh.legacy_brew_packages;
    Ok(changed)
}

/// Updates the user's `[brew]` table in place from `config`'s current
/// in-memory state (no classification — that is
/// `migrate_legacy_brew_packages`'s job). Only the user layer is written: a
/// key is updated when the user file already sets it, or added when its new
/// value differs from the embedded default, so untouched defaults are never
/// copied into the user file. Comments, other tables and the rest of the
/// layout are preserved. Split out from `edit_brew_config` so the on-disk
/// rendering/round-trip can be unit tested without invoking a real `brew`.
fn write_brew_config(config: &mut Config) -> Result<(), String> {
    fs::create_dir_all(&config.config_dir).map_err(|e| e.to_string())?;
    let path = config.user_config();
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => USER_CONFIG_TEMPLATE.into(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut doc = match text.parse::<DocumentMut>() {
        Ok(doc) => doc,
        Err(original) => normalize_legacy_brew_toml(&text)
            .and_then(|normalized| normalized.parse::<DocumentMut>().ok())
            .ok_or_else(|| format!("{}: {original}", path.display()))?,
    };
    let defaults = Config::default();
    if doc.get("brew").is_none() {
        let mut table = Table::new();
        if !doc.to_string().trim().is_empty() {
            table.decor_mut().set_prefix("\n");
        }
        doc.insert("brew", Item::Table(table));
    }
    let Some(brew) = doc.get_mut("brew").and_then(Item::as_table_like_mut) else {
        return Err(format!("{}: [brew] must be a table", path.display()));
    };
    // Older manul versions could mis-save root-level settings after [brew];
    // `Config::apply_str` already recovers those into memory. Move them back
    // to the root so they are neither lost nor left inside [brew].
    let misplaced: Vec<String> = brew
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| is_root_key(key))
        .collect();
    let mut recovered = Vec::new();
    for key in misplaced {
        if let Some(item) = brew.remove(&key) {
            recovered.push((key, item));
        }
    }
    // The legacy `packages` key replaced taps/brews/casks; its entries now
    // live in typed keys (or `unresolved_packages`), so those keys are
    // written explicitly to keep overriding the defaults.
    let migrated_legacy = brew.remove("packages").is_some();
    // (key and its aliases, new value, embedded default, always write)
    type BrewList<'a> = (&'a [&'a str], &'a Vec<String>, &'a Vec<String>, bool);
    let lists: [BrewList; 7] = [
        (
            &["taps", "tap"],
            &config.brew_taps,
            &defaults.brew_taps,
            migrated_legacy,
        ),
        (
            &["brews", "formulas"],
            &config.brew_brews,
            &defaults.brew_brews,
            migrated_legacy,
        ),
        (
            &["casks"],
            &config.brew_casks,
            &defaults.brew_casks,
            migrated_legacy,
        ),
        (&["mas"], &config.brew_mas, &defaults.brew_mas, false),
        (
            &["vscode"],
            &config.brew_vscode,
            &defaults.brew_vscode,
            false,
        ),
        (
            &["whalebrew"],
            &config.brew_whalebrew,
            &defaults.brew_whalebrew,
            false,
        ),
        (
            &["unresolved_packages"],
            &config.legacy_brew_packages,
            &defaults.legacy_brew_packages,
            false,
        ),
    ];
    for (keys, values, default, pinned) in lists {
        match keys.iter().find(|key| brew.contains_key(key)) {
            Some(&key) if key == "unresolved_packages" && values.is_empty() => {
                brew.remove(key);
            }
            Some(&key) => {
                let item = brew.get_mut(key).expect("key was just found");
                set_string_array(item, values);
            }
            None if pinned || values != default => {
                brew.insert(keys[0], Item::Value(multiline_array(values)));
            }
            None => {}
        }
    }
    for (key, item) in recovered {
        if !doc.contains_key(&key) {
            doc.insert(&key, item);
        }
    }
    let rendered = doc.to_string();
    let parsed = toml::from_str::<toml::Table>(&rendered)
        .map_err(|e| format!("refusing to write invalid Homebrew configuration: {e}"))?;
    // Valid TOML can still lack an entry (e.g. one swallowed by a comment).
    for (keys, values, default, _) in lists {
        let saved = keys.iter().find_map(|key| parsed.get("brew")?.get(key));
        let complete = match saved {
            Some(saved) => saved.as_array().is_some_and(|saved| {
                saved
                    .iter()
                    .map(toml::Value::as_str)
                    .eq(values.iter().map(|value| Some(value.as_str())))
            }),
            None => values == default,
        };
        if !complete {
            return Err(format!(
                "refusing to write Homebrew configuration: [brew].{} would not match the requested entries",
                keys[0]
            ));
        }
    }
    write_atomic(&path, rendered.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

/// A multi-line `[\n  "a",\n  "b",\n]` string array.
fn multiline_array(values: &[String]) -> Value {
    let mut array = Array::new();
    for value in values {
        array.push_formatted(Value::from(value.as_str()).decorated("\n  ", ""));
    }
    if !values.is_empty() {
        array.set_trailing_comma(true);
        array.set_trailing("\n");
    }
    Value::Array(array).decorated(" ", "")
}

/// Sets `item` to the string array `values`. When the change only removes
/// and appends entries, the existing array is edited in place so its
/// remaining elements, their comments and its layout survive; otherwise
/// (or for a non-array value) it is rebuilt.
fn set_string_array(item: &mut Item, values: &[String]) {
    let Some(value) = item.as_value_mut() else {
        *item = Item::Value(multiline_array(values));
        return;
    };
    let decor = value.decor().clone();
    if let Some(array) = value.as_array_mut() {
        let current: Option<Vec<String>> = array
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect();
        if let Some(current) = current {
            if current == values {
                return;
            }
            let kept: Vec<&String> = current.iter().filter(|v| values.contains(v)).collect();
            if !kept.is_empty()
                && kept.len() <= values.len()
                && kept.iter().zip(values).all(|(a, b)| *a == b)
            {
                remove_unlisted(array, values);
                let last_prefix = array
                    .iter()
                    .last()
                    .and_then(|last| last.decor().prefix())
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_owned();
                // A lone first element usually has no leading space.
                let prefix = if last_prefix.is_empty() {
                    " ".to_owned()
                } else {
                    last_prefix
                };
                // A comment after the last element's comma lives in the
                // array's trailing decor; keep it on that element's line.
                let trailing = array.trailing().as_str().unwrap_or("").to_owned();
                let mut first_prefix = prefix.clone();
                if values.len() > kept.len()
                    && trailing.contains('#')
                    && let Some(cut) = trailing.rfind('\n')
                {
                    // Never continue the comment's line: the new entry
                    // would become part of the comment.
                    let separator = if prefix.starts_with('\n') {
                        prefix.as_str()
                    } else {
                        "\n  "
                    };
                    first_prefix = format!("{}{separator}", &trailing[..cut]);
                    array.set_trailing(&trailing[cut..]);
                }
                for (i, value) in values[kept.len()..].iter().enumerate() {
                    let prefix = if i == 0 { &first_prefix } else { &prefix };
                    array
                        .push_formatted(Value::from(value.as_str()).decorated(prefix.as_str(), ""));
                }
                return;
            }
        }
    }
    let mut rebuilt = multiline_array(values);
    *rebuilt.decor_mut() = decor;
    *value = rebuilt;
}

/// Removes the elements of `array` not in `values`. A comment after the
/// previous element's comma is stored at the start of the removed element's
/// prefix; it is handed on to whatever now follows that element.
fn remove_unlisted(array: &mut Array, values: &[String]) {
    // Splits a prefix into the end of the previous line and the rest.
    fn split(prefix: &str) -> (&str, &str) {
        prefix
            .find('\n')
            .map_or(("", prefix), |at| prefix.split_at(at))
    }
    let mut i = 0;
    while i < array.len() {
        let keep = array
            .get(i)
            .and_then(Value::as_str)
            .is_some_and(|s| values.iter().any(|v| v == s));
        if keep {
            i += 1;
            continue;
        }
        let removed = array.remove(i);
        let prefix = removed.decor().prefix().and_then(|p| p.as_str());
        let (head, _) = split(prefix.unwrap_or(""));
        if head.trim().is_empty() {
            continue;
        }
        let head = head.to_owned();
        match array.get_mut(i) {
            Some(next) => {
                let next_prefix = next.decor().prefix().and_then(|p| p.as_str());
                let (_, rest) = split(next_prefix.unwrap_or(""));
                let joined = format!("{head}{rest}");
                next.decor_mut().set_prefix(joined);
            }
            None => {
                let trailing = array.trailing().as_str().unwrap_or("");
                let (_, rest) = split(trailing);
                let joined = format!("{head}{rest}");
                array.set_trailing(joined);
            }
        }
    }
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
    fn vscode_ids_match_regardless_of_version_pin() {
        // GitHub issue #349.
        assert!(same_package("vscode", "pub.ext", "Pub.Ext@1.2.3"));
        assert!(same_package("vscode", "pub.ext@1.0.0", "pub.ext@1.2.3"));
        assert!(!same_package("vscode", "pub.ext", "pub.other@1.2.3"));
        let mut config = Config {
            brew_vscode: vec!["pub.ext@1.2.3".to_string(), "other.ext".to_string()],
            ..Config::default()
        };
        assert!(config_remove(&mut config, "vscode", "pub.ext@1.0.0"));
        assert_eq!(config.brew_vscode, ["other.ext"]);
    }

    #[test]
    fn edit_brew_config_add_replaces_vscode_entry_with_new_pin() {
        // GitHub issue #349: the pin replaces the unpinned entry in place
        // and duplicates of the same id are dropped.
        let on_disk = "[brew]\nvscode = [\"pub.ext\", \"a.b\", \"PUB.EXT@0.9\"]\n";
        let (_dir, config, changed, _saved) =
            edit_after_concurrent_write("", on_disk, BrewEdit::Add, "vscode", "pub.ext@1.2.3");
        assert!(changed);
        assert_eq!(config.brew_vscode, ["pub.ext@1.2.3", "a.b"]);

        let on_disk = "[brew]\nvscode = [\"pub.ext@1.2.3\"]\n";
        let (_dir, config, changed, saved) =
            edit_after_concurrent_write("", on_disk, BrewEdit::Add, "vscode", "pub.ext@1.2.3");
        assert!(!changed);
        assert_eq!(saved, on_disk);
        assert_eq!(config.brew_vscode, ["pub.ext@1.2.3"]);

        // Installing without a pin drops a configured pin.
        let (_dir, config, changed, _saved) =
            edit_after_concurrent_write("", on_disk, BrewEdit::Add, "vscode", "pub.ext");
        assert!(changed);
        assert_eq!(config.brew_vscode, ["pub.ext"]);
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
        migrate_legacy_brew_packages(&mut config, |packages| {
            packages
                .iter()
                .map(|p| match p.as_str() {
                    "docker" => BrewKind::Cask,
                    "jq" => BrewKind::Formula,
                    _ => BrewKind::Unresolved,
                })
                .collect()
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

    // GitHub issue #363: one `brew info` over every remaining legacy name.
    #[test]
    fn brew_info_batch_kinds_classifies_each_requested_name() {
        let json = r#"{
            "formulae": [
                {"name": "jq", "full_name": "jq", "aliases": [], "oldnames": []},
                {"name": "python@3.13", "full_name": "python@3.13", "aliases": ["python3"]},
                {"name": "ambiguous", "full_name": "ambiguous"}
            ],
            "casks": [
                {"token": "docker", "full_token": "docker", "old_tokens": []},
                {"token": "ambiguous", "full_token": "ambiguous"},
                {"token": "font-x", "full_token": "homebrew/cask-fonts/font-x"}
            ]
        }"#;
        let packages = [
            "jq",
            "Docker",
            "python3",
            "ambiguous",
            "homebrew/cask-fonts/font-x",
            "missing",
        ];
        assert_eq!(
            brew_info_batch_kinds(json, &packages),
            Some(vec![
                Some(BrewKind::Formula),
                Some(BrewKind::Cask),
                Some(BrewKind::Formula),
                None,
                Some(BrewKind::Cask),
                None,
            ])
        );
    }

    #[test]
    fn brew_info_batch_kinds_rejects_unexpected_json() {
        assert_eq!(brew_info_batch_kinds("not json", &["jq"]), None);
        assert_eq!(brew_info_batch_kinds(r#"{"formulae": []}"#, &["jq"]), None);
        assert_eq!(brew_info_batch_kinds("[]", &["jq"]), None);
    }

    #[test]
    fn classify_legacy_brew_packages_skips_brew_without_legacy_entries() {
        assert!(classify_legacy_brew_packages(&[]).is_empty());
    }

    #[test]
    fn migrate_legacy_brew_packages_classifies_all_entries_in_one_call() {
        let mut config = Config {
            legacy_brew_packages: vec!["docker".to_string(), "jq".to_string()],
            ..Config::default()
        };
        let calls = std::cell::Cell::new(0);
        migrate_legacy_brew_packages(&mut config, |packages| {
            calls.set(calls.get() + 1);
            assert_eq!(packages, ["docker".to_string(), "jq".to_string()]);
            vec![BrewKind::Cask, BrewKind::Formula]
        });
        assert_eq!(calls.get(), 1);
        assert!(config.brew_casks.contains(&"docker".to_string()));
        assert!(config.brew_brews.contains(&"jq".to_string()));
        assert!(config.legacy_brew_packages.is_empty());
    }

    #[test]
    fn migrate_legacy_brew_packages_does_not_duplicate_existing_entries() {
        let mut config = Config {
            brew_casks: vec!["docker".to_string()],
            legacy_brew_packages: vec!["docker".to_string()],
            ..Config::default()
        };
        migrate_legacy_brew_packages(&mut config, |p| vec![BrewKind::Cask; p.len()]);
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
    fn write_brew_config_preserves_root_settings_misplaced_after_brew_table() {
        // Reproduces GitHub issue #113: an older manul version wrote a root
        // key after [brew]; apply_file recovers it into memory, but saving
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

        write_brew_config(&mut config).unwrap();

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

        write_brew_config(&mut reloaded).unwrap();
        let resaved = fs::read_to_string(&path).unwrap();
        assert!(resaved.contains("source_repo"));
    }

    #[test]
    fn write_brew_config_keeps_effective_value_of_root_key_duplicated_in_brew() {
        // GitHub issue #356: a root key set both at the root and (misplaced)
        // under [brew] must resolve the same way at load and after a save.
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        let path = config.user_config();
        fs::write(
            &path,
            "source_repo = \"root/repo\"\n\n[brew]\nbrews = [\"jq\"]\nsource_repo = \"other/repo\"\n",
        )
        .unwrap();
        config.apply_file(&path).unwrap();
        assert_eq!(config.source_repo, "root/repo");

        write_brew_config(&mut config).unwrap();

        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("other/repo"), "{saved}");
        let mut reloaded = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        reloaded.apply_file(&path).unwrap();
        assert_eq!(reloaded.source_repo, "root/repo");
        assert_eq!(reloaded.brew_brews, vec!["jq".to_string()]);
    }

    /// Loads `text` as the user config, applies `change`, saves, and returns
    /// the saved file.
    fn save_with(text: &str, change: impl Fn(&mut Config)) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        let path = config.user_config();
        fs::write(&path, text).unwrap();
        config.apply_file(&path).unwrap();
        change(&mut config);
        write_brew_config(&mut config).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        (dir, saved)
    }

    #[test]
    fn write_brew_config_writes_only_the_user_layer() {
        // GitHub issue #247: the first save copied every embedded default
        // tap/brew into the user file and dropped the template's comments.
        let (dir, saved) = save_with(USER_CONFIG_TEMPLATE, |c| {
            c.brew_casks.push("docker".to_string());
        });
        let parsed: toml::Table = toml::from_str(&saved).unwrap();
        let brew = parsed["brew"].as_table().unwrap();
        assert_eq!(brew.keys().collect::<Vec<_>>(), ["casks"], "{saved}");
        assert_eq!(brew["casks"][0].as_str(), Some("docker"));
        assert!(saved.contains("#brews = [\"jq\", \"ffmpeg\"]"), "{saved}");
        assert!(saved.contains("#[cargo]"), "{saved}");
        let mut reloaded = Config {
            config_dir: dir.path().to_path_buf(),
            ..Config::default()
        };
        reloaded.apply_file(&reloaded.user_config()).unwrap();
        assert_eq!(reloaded.brew_brews, Config::default().brew_brews);
        assert_eq!(reloaded.brew_taps, Config::default().brew_taps);
    }

    #[test]
    fn write_brew_config_is_idempotent() {
        let text = "source_repo = \"me/x\"\n\n[brew]\n# my tools\nbrews = [\n  \"jq\", # json\n]\n\n# trailing note\n";
        let (_dir, first) = save_with(text, |c| c.brew_brews.push("gh".to_string()));
        assert!(first.contains("\"jq\", # json"), "{first}");
        assert!(first.contains("# my tools"), "{first}");
        assert!(first.contains("# trailing note"), "{first}");
        let (_dir, second) = save_with(&first, |_| {});
        assert_eq!(first, second);
        let (_dir, removed) = save_with(&first, |c| c.brew_brews.retain(|b| b != "gh"));
        assert_eq!(removed, text);
    }

    #[test]
    fn write_brew_config_appends_after_a_comment_on_a_single_line_array() {
        // GitHub issue #394: the new entry landed on the comment's line.
        for text in [
            "[brew]\nbrews = [\"jq\", # json\n]\n",
            "[brew]\nbrews = [\"jq\" # json\n]\n",
            "[brew]\nbrews = [\"git\", \"jq\", # json\n]\n",
            "[brew]\nbrews = [\"git\", # vcs\n  \"jq\", # json\n]\n",
        ] {
            let (_dir, saved) = save_with(text, |c| {
                c.brew_brews.extend(["fd".to_string(), "gh".to_string()]);
            });
            let parsed: toml::Table = toml::from_str(&saved).unwrap();
            let brews: Vec<_> = parsed["brew"]["brews"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(toml::Value::as_str)
                .filter(|name| *name != "git")
                .collect();
            assert_eq!(brews, ["jq", "fd", "gh"], "{saved}");
            assert!(saved.contains("# json\n"), "{saved}");
        }
    }

    #[test]
    fn write_brew_config_edits_inline_and_dotted_brew_tables() {
        // GitHub issue #247 (BUG-20): appending a second [brew] table to an
        // inline or dotted one produced a duplicate key and the save failed.
        for text in ["brew = { brews = [\"jq\"] }\n", "brew.brews = [\"jq\"]\n"] {
            let (_dir, saved) = save_with(text, |c| c.brew_brews.push("gh".to_string()));
            let parsed: toml::Table = toml::from_str(&saved).unwrap();
            let brews = parsed["brew"]["brews"].as_array().unwrap();
            assert_eq!(brews.len(), 2, "{saved}");
            assert_eq!(brews[1].as_str(), Some("gh"), "{saved}");
        }
    }

    #[test]
    fn write_brew_config_appends_brew_table_after_a_blank_line() {
        let (_dir, saved) = save_with("source_repo = \"me/x\"\n", |c| {
            c.brew_mas.push("497799835".to_string());
        });
        assert_eq!(
            saved,
            "source_repo = \"me/x\"\n\n[brew]\nmas = [\n  \"497799835\",\n]\n"
        );
    }

    /// Loads `text` as a stale startup snapshot, then replaces the file with
    /// `on_disk` (a concurrent save or hand edit) before applying `edit`.
    fn edit_after_concurrent_write(
        text: &str,
        on_disk: &str,
        edit: BrewEdit,
        kind: &str,
        package: &str,
    ) -> (tempfile::TempDir, Config, bool, String) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.toml"), text).unwrap();
        let mut config = Config::load_in(dir.path().to_path_buf()).unwrap();
        fs::write(config.user_config(), on_disk).unwrap();
        let changed = edit_brew_config_with(&mut config, edit, kind, package, |p| {
            vec![BrewKind::Unresolved; p.len()]
        })
        .unwrap();
        let saved = fs::read_to_string(config.user_config()).unwrap();
        (dir, config, changed, saved)
    }

    #[test]
    fn edit_brew_config_add_keeps_entries_saved_after_startup() {
        // GitHub issue #346: a concurrent `manul brew install cask bar`
        // finished while this run was installing `foo`; saving the stale
        // snapshot plus `foo` must not drop `bar`.
        let (_dir, config, changed, saved) = edit_after_concurrent_write(
            "[brew]\ncasks = []\n",
            "[brew]\ncasks = [\"bar\"]\n",
            BrewEdit::Add,
            "cask",
            "foo",
        );
        assert!(changed);
        let parsed: toml::Table = toml::from_str(&saved).unwrap();
        let casks: Vec<_> = parsed["brew"]["casks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(casks, ["bar", "foo"], "{saved}");
        assert_eq!(config.brew_casks, ["bar", "foo"]);
    }

    #[test]
    fn edit_brew_config_add_is_a_no_op_when_already_on_disk() {
        let on_disk = "[brew]\n# hand edit\ncasks = [\"foo\"]\n";
        let (_dir, _config, changed, saved) =
            edit_after_concurrent_write("", on_disk, BrewEdit::Add, "cask", "foo");
        assert!(!changed);
        assert_eq!(saved, on_disk);
    }

    #[test]
    fn edit_brew_config_remove_applies_only_this_removal_to_disk() {
        let (_dir, config, changed, saved) = edit_after_concurrent_write(
            "[brew]\nbrews = [\"jq\", \"gh\"]\n",
            "[brew]\nbrews = [\"jq\", \"gh\", \"fd\"]\nmas = [\"1\"]\n",
            BrewEdit::Remove,
            "brew",
            "gh",
        );
        assert!(changed);
        let parsed: toml::Table = toml::from_str(&saved).unwrap();
        assert_eq!(
            parsed["brew"]["brews"].as_array().unwrap().len(),
            2,
            "{saved}"
        );
        assert!(
            saved.contains("\"fd\"") && saved.contains("\"jq\""),
            "{saved}"
        );
        assert!(!saved.contains("\"gh\""), "{saved}");
        assert_eq!(config.brew_mas, ["1"]);
    }

    #[test]
    fn edit_brew_config_remove_reports_entry_already_removed_on_disk() {
        let on_disk = "[brew]\nbrews = [\"jq\"]\n";
        let (_dir, _config, changed, saved) = edit_after_concurrent_write(
            "[brew]\nbrews = [\"jq\", \"gh\"]\n",
            on_disk,
            BrewEdit::Remove,
            "brew",
            "gh",
        );
        assert!(!changed);
        assert_eq!(saved, on_disk);
    }

    #[test]
    fn edit_brew_config_waits_for_the_config_lock() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::load_in(dir.path().to_path_buf()).unwrap();
        let lock = dir.path().join("config.toml.lock");
        let held = acquire_lock(&lock).unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(held);
        });
        let start = std::time::Instant::now();
        let changed = edit_brew_config_with(&mut config, BrewEdit::Add, "mas", "42", |p| {
            vec![BrewKind::Unresolved; p.len()]
        })
        .unwrap();
        assert!(start.elapsed() >= std::time::Duration::from_millis(150));
        releaser.join().unwrap();
        assert!(changed);
        assert!(
            fs::read_to_string(config.user_config())
                .unwrap()
                .contains("\"42\"")
        );
    }
}
