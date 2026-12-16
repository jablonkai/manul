use crate::app::App;
use crate::config::{CaskUpgradeScope, valid_brew_package};
use crate::runner::{BrewSummaryKind, have, query};
use std::collections::HashSet;
use std::ffi::OsString;
use std::process::{Command, Stdio};

/// A snapshot of everything Homebrew currently has installed, loaded once so
/// that checking many configured taps/formulae/casks against it costs no
/// additional `brew` subprocesses (see GitHub issue #123).
pub(crate) struct BrewInventory {
    taps: HashSet<String>,
    formulae: HashSet<String>,
    casks: HashSet<String>,
}

impl BrewInventory {
    /// Loads the full inventory via three `brew` invocations total,
    /// regardless of how many packages are configured. Returns `None` if any
    /// of them fails, so callers can fall back to the old per-item checks.
    pub(crate) fn load() -> Option<Self> {
        Some(Self {
            // `brew tap` prints lowercase names; configured taps may not be.
            taps: brew_list_lines(&["tap"])?
                .into_iter()
                .map(|tap| tap.to_ascii_lowercase())
                .collect(),
            formulae: with_short_formula_names(brew_list_lines(&[
                "list",
                "--formula",
                "--full-name",
            ])?),
            casks: brew_list_lines(&["list", "--cask"])?,
        })
    }
    /// In-memory approximation of `brew_item_installed`'s per-kind lookup.
    /// A miss is not authoritative for formulae/casks: listings omit aliases
    /// (`python3`, `gnupg2`) and tap-qualified cask names, so callers confirm
    /// misses with `installed` (GitHub issue #244).
    pub(crate) fn contains(&self, kind: &str, package: &str) -> bool {
        match kind {
            "tap" => self.taps.contains(&package.to_ascii_lowercase()),
            "cask" => self.casks.contains(package),
            "brew" => self.formulae.contains(package),
            _ => self.formulae.contains(package) || self.casks.contains(package),
        }
    }
    /// Fast in-memory check, falling back to the per-item `brew list` check
    /// on a formula/cask miss so aliases and tap-qualified casks count as
    /// installed. `brew tap` output is exactly what the inventory holds, so
    /// a tap miss is final.
    fn installed(&self, kind: &str, package: &str) -> bool {
        self.contains(kind, package) || (kind != "tap" && brew_item_installed(kind, package))
    }
}

/// `brew list --formula --full-name` prints tap formulae as `user/tap/foo`,
/// while configured entries may use either that or the short `foo` (both of
/// which `brew list --formula <name>` accepts), so keep both spellings.
fn with_short_formula_names(formulae: HashSet<String>) -> HashSet<String> {
    let short: Vec<String> = formulae
        .iter()
        .filter_map(|name| name.rsplit_once('/').map(|(_, short)| short.to_owned()))
        .collect();
    formulae.into_iter().chain(short).collect()
}

fn brew_list_lines(args: &[&str]) -> Option<HashSet<String>> {
    Some(
        list_stdout("brew", args)?
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// `None` when `brew tap` cannot run or fails, so callers can tell an unknown
/// state apart from "not tapped".
pub(crate) fn tap_installed(tap: &str) -> Option<bool> {
    list_stdout("brew", &["tap"])
        .map(|stdout| stdout.lines().any(|x| x.trim().eq_ignore_ascii_case(tap)))
}

pub(crate) fn brew_item_installed(kind: &str, package: &str) -> bool {
    match kind {
        "tap" => tap_installed(package).unwrap_or(false),
        "cask" => brew_list_succeeds(&["list", "--cask", package]),
        "brew" => brew_list_succeeds(&["list", "--formula", package]),
        _ => {
            brew_list_succeeds(&["list", "--formula", package])
                || brew_list_succeeds(&["list", "--cask", package])
        }
    }
}

/// Runs `program args` through [`query`] (stdin closed, so a prompting tool
/// cannot block an unattended run) and returns its stdout, or `None` if it
/// could not be spawned or exited unsuccessfully.
pub(crate) fn list_stdout(program: &str, args: &[&str]) -> Option<String> {
    query(program, args).ok()
}

/// App Store ids from `mas list`, whose lines look like
/// `497799835  Xcode  (15.0)`. The whole list is read and matched by id,
/// rather than passing the id to `mas list`, so the answer does not depend on
/// whether a given `mas` version filters by a positional id (issue #266).
fn parse_mas_ids(stdout: &str) -> HashSet<String> {
    stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
        .collect()
}

fn mas_installed_ids() -> Option<HashSet<String>> {
    list_stdout("mas", &["list"]).map(|stdout| parse_mas_ids(&stdout))
}

/// Lower-cased extension ids from `code --list-extensions`.
pub(crate) fn parse_vscode_extensions(stdout: &str) -> HashSet<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// Lower-cased `publisher.name@version` entries of the installed extensions.
fn vscode_installed_extensions() -> Option<HashSet<String>> {
    list_stdout("code", &["--list-extensions", "--show-versions"])
        .map(|stdout| parse_vscode_extensions(&stdout))
}

/// A VS Code extension spec without its optional `@version` pin.
pub(crate) fn vscode_extension_id(extension: &str) -> &str {
    extension.split_once('@').map_or(extension, |(id, _)| id)
}

/// Whether any version of `extension` is in the `id@version` listing.
fn vscode_extension_listed(installed: &HashSet<String>, extension: &str) -> bool {
    let id = vscode_extension_id(extension);
    installed
        .iter()
        .any(|entry| vscode_extension_id(entry).eq_ignore_ascii_case(id))
}

/// Like [`vscode_extension_listed`], but an entry pinned to a version
/// (`publisher.name@1.2.3`) needs exactly that version. `@prerelease` names a
/// channel the listing does not show, so it matches any version.
fn vscode_extension_satisfied(installed: &HashSet<String>, extension: &str) -> bool {
    match extension.split_once('@') {
        Some((_, version)) if !version.eq_ignore_ascii_case("prerelease") => {
            installed.contains(&extension.to_ascii_lowercase())
        }
        _ => vscode_extension_listed(installed, extension),
    }
}

/// `(command, image)` pairs from `whalebrew list`.
pub(crate) fn parse_whalebrew_list(stdout: &str) -> Vec<(String, String)> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.to_owned(), fields.next()?.to_owned()))
        })
        .collect()
}

fn whalebrew_installed_images() -> Option<Vec<(String, String)>> {
    list_stdout("whalebrew", &["list"]).map(|stdout| parse_whalebrew_list(&stdout))
}

fn whalebrew_command_for(installed: &[(String, String)], image: &str) -> Option<String> {
    installed
        .iter()
        .find(|(_, installed_image)| installed_image == image)
        .map(|(command, _)| command.clone())
}

/// Whether a command name read from `whalebrew list` may be passed to
/// `whalebrew uninstall`: a plain file name that cannot be taken for an option
/// or a path.
pub(crate) fn valid_whalebrew_command(command: &str) -> bool {
    !command.is_empty()
        && !command.starts_with(['-', '.'])
        && !command.contains(['/', '\\'])
        && !command.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// What one `mas list`, `code --list-extensions` or `whalebrew list` reports
/// as installed, so all configured items are checked with a single listing
/// instead of one subprocess per item (issue #266).
pub(crate) enum ExtraInventory {
    Mas(HashSet<String>),
    Vscode(HashSet<String>),
    Whalebrew(Vec<(String, String)>),
}

impl ExtraInventory {
    /// `None` when the listing cannot run or fails.
    fn load(kind: &str) -> Option<Self> {
        match kind {
            "mas" => mas_installed_ids().map(Self::Mas),
            "vscode" => vscode_installed_extensions().map(Self::Vscode),
            "whalebrew" => whalebrew_installed_images().map(Self::Whalebrew),
            _ => None,
        }
    }

    fn installed(&self, package: &str) -> bool {
        match self {
            Self::Mas(ids) => ids.contains(package),
            Self::Vscode(extensions) => vscode_extension_listed(extensions, package),
            Self::Whalebrew(images) => whalebrew_command_for(images, package).is_some(),
        }
    }

    /// Whether `brew-install` has nothing to do for `package`: like
    /// `installed`, but a pinned VS Code extension needs its exact version.
    fn satisfied(&self, package: &str) -> bool {
        match self {
            Self::Vscode(extensions) => vscode_extension_satisfied(extensions, package),
            _ => self.installed(package),
        }
    }
}

/// `None` when `mas list` cannot run or fails, so callers can tell an unknown
/// state apart from "not installed".
pub(crate) fn mas_app_installed(package: &str) -> Option<bool> {
    mas_installed_ids().map(|ids| ids.contains(package))
}

/// Whether `extension` is installed, in exactly its pinned version when
/// `exact` is set. `None` when `code --list-extensions` cannot run or fails.
pub(crate) fn vscode_extension_installed(extension: &str, exact: bool) -> Option<bool> {
    vscode_installed_extensions().map(|installed| {
        if exact {
            vscode_extension_satisfied(&installed, extension)
        } else {
            vscode_extension_listed(&installed, extension)
        }
    })
}

/// The installed command name of `image`, `Ok(None)` when it is not
/// installed, or an error when `whalebrew list` cannot run or fails.
pub(crate) fn whalebrew_installed_command(image: &str) -> Result<Option<String>, String> {
    whalebrew_installed_images()
        .map(|images| whalebrew_command_for(&images, image))
        .ok_or_else(|| "`whalebrew list` failed".to_owned())
}

/// A per-package operation shared by the brew steps and `manul brew`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PackageAction {
    Install,
    Update,
    Uninstall,
}

/// `brew upgrade` arguments (without a package list) shared by the bulk
/// upgrade steps and per-package `manul brew update`. `cask_greedy`
/// (`[brew].cask_greedy`) adds `--greedy` to cask upgrades only.
pub(crate) fn brew_upgrade_args(casks: bool, cask_greedy: bool) -> Vec<&'static str> {
    if casks {
        let mut args = vec!["upgrade", "--cask", "--yes", "--no-quit"];
        if cask_greedy {
            args.push("--greedy");
        }
        args
    } else {
        vec!["upgrade", "--formula", "--yes"]
    }
}

/// The single program/argv table for managed package kinds. `kind` is one of
/// `tap`, `brew` (formula), `cask`, `package`/`auto` (untyped Homebrew entry),
/// `mas`, `vscode` or `whalebrew`. For a Whalebrew uninstall, `package` must
/// be the installed command name, not the image. `cask_greedy` only affects
/// cask updates. Returns `None` for an unsupported combination.
pub(crate) fn package_argv<'a>(
    action: PackageAction,
    kind: &str,
    package: &'a str,
    cask_greedy: bool,
) -> Option<(&'static str, Vec<&'a str>)> {
    use PackageAction::{Install, Uninstall, Update};
    let (program, args): (&'static str, Vec<&'a str>) = match (action, kind) {
        (Install, "tap") => ("brew", vec!["tap", package]),
        (Uninstall, "tap") => ("brew", vec!["untap", package]),
        (Install, "brew") => ("brew", vec!["install", "--formula", package]),
        (Install, "cask") => ("brew", vec!["install", "--cask", package]),
        (Install, "package" | "auto") => ("brew", vec!["install", package]),
        (Install, "mas") => ("mas", vec!["install", package]),
        (Install, "vscode") => ("code", vec!["--install-extension", package]),
        (Install, "whalebrew") => ("whalebrew", vec!["install", package]),
        (Update, "brew" | "package" | "auto") => {
            let mut args = brew_upgrade_args(false, false);
            args.push(package);
            ("brew", args)
        }
        (Update, "cask") => {
            let mut args = brew_upgrade_args(true, cask_greedy);
            args.push(package);
            ("brew", args)
        }
        (Update, "mas") => ("mas", vec!["update", package]),
        (Update, "vscode") => ("code", vec!["--install-extension", package, "--force"]),
        (Update, "whalebrew") => ("docker", vec!["pull", package]),
        (Uninstall, "brew") => ("brew", vec!["uninstall", "--formula", package]),
        (Uninstall, "cask") => ("brew", vec!["uninstall", "--cask", package]),
        (Uninstall, "package" | "auto") => ("brew", vec!["uninstall", package]),
        (Uninstall, "mas") => ("mas", vec!["uninstall", package]),
        (Uninstall, "vscode") => ("code", vec!["--uninstall-extension", package]),
        (Uninstall, "whalebrew") => ("whalebrew", vec!["uninstall", package]),
        _ => return None,
    };
    Some((program, args))
}

/// `code` arguments updating several extensions in one invocation.
fn vscode_update_args(extensions: &[String]) -> Vec<&str> {
    extensions
        .iter()
        .flat_map(|ext| ["--install-extension", ext.as_str()])
        .chain(["--force"])
        .collect()
}

/// Whether `docker info` reaches a daemon; `docker pull` fails otherwise.
fn docker_daemon_running() -> bool {
    Command::new("docker")
        .arg("info")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn brew_summary_item(kind: &str, package: &str) -> String {
    let kind = match kind {
        "tap" => "tap",
        "cask" => "cask",
        "mas" => "mas",
        "vscode" => "vscode",
        "whalebrew" => "whalebrew",
        _ => "formula",
    };
    format!("{package} ({kind})")
}

/// One outdated package from `brew outdated --json=v2`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OutdatedPackage {
    name: String,
    installed: String,
    current: String,
    pinned: bool,
}

/// Outdated formulae and casks, queried once per run (see `App::brew_outdated`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BrewOutdated {
    formulae: Vec<OutdatedPackage>,
    casks: Vec<OutdatedPackage>,
}

/// Parses `brew outdated --json=v2`. Returns `None` when the top-level shape
/// is not the expected `{formulae: [...], casks: [...]}`; entries without a
/// name are ignored, and versions may be a string or a list.
fn parse_brew_outdated(json: &str) -> Option<BrewOutdated> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let version = |entry: &serde_json::Value, key: &str| match entry.get(key) {
        Some(serde_json::Value::String(v)) => v.clone(),
        Some(serde_json::Value::Array(vs)) => vs
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
        _ => String::new(),
    };
    let packages = |key: &str| -> Option<Vec<OutdatedPackage>> {
        Some(
            value
                .get(key)?
                .as_array()?
                .iter()
                .filter_map(|entry| {
                    Some(OutdatedPackage {
                        name: entry.get("name")?.as_str()?.to_owned(),
                        installed: version(entry, "installed_versions"),
                        current: version(entry, "current_version"),
                        pinned: entry
                            .get("pinned")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                    })
                })
                .collect(),
        )
    };
    Some(BrewOutdated {
        formulae: packages("formulae")?,
        casks: packages("casks")?,
    })
}

/// `brew outdated` arguments. `cask_greedy` (`[brew].cask_greedy`) adds
/// `--greedy`: without it Homebrew omits the self-updating casks that
/// `brew upgrade --cask --greedy` would upgrade.
fn brew_outdated_args(cask_greedy: bool) -> Vec<&'static str> {
    let mut args = vec!["outdated", "--json=v2"];
    if cask_greedy {
        args.push("--greedy");
    }
    args
}

/// Runs `brew outdated --json=v2`, reading stdout only so warnings on stderr
/// cannot corrupt the JSON.
fn load_brew_outdated(cask_greedy: bool) -> Option<BrewOutdated> {
    let output = Command::new("brew")
        .args(brew_outdated_args(cask_greedy))
        .stderr(Stdio::inherit())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_brew_outdated(&String::from_utf8_lossy(&output.stdout))
}

impl BrewOutdated {
    /// `name installed -> current [pinned]` lines for the `brew-update` step.
    fn lines(&self) -> Vec<String> {
        self.formulae
            .iter()
            .chain(&self.casks)
            .map(|p| {
                format!(
                    "{} {} -> {}{}",
                    p.name,
                    p.installed,
                    p.current,
                    if p.pinned { " [pinned]" } else { "" }
                )
            })
            .collect()
    }

    /// (would be upgraded, pinned) names for one upgrade step.
    fn upgrade_items(&self, casks: bool) -> (Vec<String>, Vec<String>) {
        let packages = if casks { &self.casks } else { &self.formulae };
        let (pinned, upgraded): (Vec<_>, Vec<_>) = packages.iter().partition(|p| p.pinned);
        let names = |ps: Vec<&OutdatedPackage>| ps.into_iter().map(|p| p.name.clone()).collect();
        (names(upgraded), names(pinned))
    }
    /// `upgrade_items(true)` restricted to `configured` casks
    /// (`cask_upgrade = "configured"`), matched by short, case-insensitive
    /// name so tap-qualified config entries count. The names become `brew`
    /// arguments, so anything that is not a plain package name is dropped.
    fn configured_cask_items(&self, configured: &[String]) -> (Vec<String>, Vec<String>) {
        let wanted: HashSet<String> = configured.iter().map(|c| short_lower(c)).collect();
        let (pinned, upgraded): (Vec<_>, Vec<_>) = self
            .casks
            .iter()
            .filter(|p| valid_brew_package(&p.name) && wanted.contains(&short_lower(&p.name)))
            .partition(|p| p.pinned);
        let names = |ps: Vec<&OutdatedPackage>| ps.into_iter().map(|p| p.name.clone()).collect();
        (names(upgraded), names(pinned))
    }
}

/// The names of one package in `brew info --json=v2`, all `short_lower`ed.
pub(crate) struct BrewInfoNames {
    /// The installed name: `name` of a formula, `token` of a cask.
    pub(crate) name: String,
    /// Every name Homebrew knows it by: full name, aliases and old names too.
    pub(crate) all: Vec<String>,
}

pub(crate) struct BrewInfo {
    pub(crate) formulae: Vec<BrewInfoNames>,
    pub(crate) casks: Vec<BrewInfoNames>,
}

/// Parses `brew info --json=v2` output. Entries without a name are ignored;
/// `None` for JSON that is not the expected `{formulae: [...], casks: [...]}`.
pub(crate) fn brew_info_names(json: &str) -> Option<BrewInfo> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let names = |list: &str, primary: &str, others: &[&str]| -> Option<Vec<BrewInfoNames>> {
        let entries = value.get(list)?.as_array()?;
        Some(
            entries
                .iter()
                .filter_map(|entry| {
                    let name = short_lower(entry.get(primary)?.as_str()?);
                    let mut all = vec![name.clone()];
                    for key in others {
                        match entry.get(*key) {
                            Some(serde_json::Value::String(s)) => all.push(short_lower(s)),
                            Some(serde_json::Value::Array(items)) => all.extend(
                                items
                                    .iter()
                                    .filter_map(serde_json::Value::as_str)
                                    .map(short_lower),
                            ),
                            _ => {}
                        }
                    }
                    Some(BrewInfoNames { name, all })
                })
                .collect(),
        )
    };
    Some(BrewInfo {
        formulae: names(
            "formulae",
            "name",
            &["full_name", "aliases", "oldnames", "oldname"],
        )?,
        casks: names("casks", "token", &["full_token", "old_tokens"])?,
    })
}

/// Lower-cased last `/` segment: how Homebrew names are compared across
/// tap-qualified and short spellings.
pub(crate) fn short_lower(name: &str) -> String {
    name.rsplit('/').next().unwrap_or(name).to_ascii_lowercase()
}

fn brew_list_succeeds(args: &[&str]) -> bool {
    list_stdout("brew", args).is_some()
}

impl App {
    pub(crate) fn brew_install(&mut self) {
        if self.brew_checked {
            return;
        }
        self.brew_checked = true;
        let mut configured: Vec<(&str, String)> = Vec::new();
        configured.extend(self.config.brew_taps.iter().cloned().map(|x| ("tap", x)));
        configured.extend(self.config.brew_brews.iter().cloned().map(|x| ("brew", x)));
        configured.extend(self.config.brew_casks.iter().cloned().map(|x| ("cask", x)));
        configured.extend(
            self.config
                .legacy_brew_packages
                .iter()
                .cloned()
                .map(|x| ("package", x)),
        );
        if !configured.is_empty() && !have("brew") {
            self.runner.skip("brew install", "Homebrew not installed");
        } else {
            // Load the tap/formula/cask inventory once and check every
            // configured entry against it in memory, instead of shelling out
            // to `brew` per item (see GitHub issue #123); only misses are
            // re-checked per item (issue #244). If the inventory
            // itself fails to load, fall back to the old per-item subprocess
            // checks so behavior/output is unchanged on error.
            let inventory = if configured.is_empty() {
                None
            } else {
                BrewInventory::load()
            };
            for (kind, package) in configured {
                let installed = match &inventory {
                    Some(inventory) => inventory.installed(kind, &package),
                    None => brew_item_installed(kind, &package),
                };
                if installed {
                    self.runner
                        .skip(format!("brew {kind} {package}"), "already installed");
                    self.runner.group_last_brew_result(
                        BrewSummaryKind::AlreadyInstalled,
                        [brew_summary_item(kind, &package)],
                    );
                    continue;
                }
                let (program, args) = package_argv(PackageAction::Install, kind, &package, false)
                    .expect("brew install kinds are in the package table");
                self.runner
                    .command(format!("brew {kind} {package}"), program, args);
                self.runner.group_last_brew_result(
                    BrewSummaryKind::Installed,
                    [brew_summary_item(kind, &package)],
                );
            }
        }
        self.install_mas_apps();
        self.install_vscode_extensions();
        self.install_whalebrew_images();
    }
    fn install_mas_apps(&mut self) {
        if self.config.brew_mas.is_empty() {
            return;
        }
        if !have("mas") {
            self.runner.skip("mas apps", "mas CLI not installed");
            return;
        }
        self.install_extra_items("mas", self.config.brew_mas.clone());
    }
    fn install_vscode_extensions(&mut self) {
        if self.config.brew_vscode.is_empty() {
            return;
        }
        if !have("code") {
            self.runner
                .skip("VS Code extensions", "code CLI not installed");
            return;
        }
        self.install_extra_items("vscode", self.config.brew_vscode.clone());
    }
    fn install_whalebrew_images(&mut self) {
        if self.config.brew_whalebrew.is_empty() {
            return;
        }
        if !have("whalebrew") {
            self.runner
                .skip("Whalebrew images", "whalebrew CLI not installed");
            return;
        }
        self.install_extra_items("whalebrew", self.config.brew_whalebrew.clone());
    }
    /// The listing of `kind`, loaded once per run. A failed listing is not
    /// kept, so the next step asks again.
    fn brew_extra_inventory(&mut self, kind: &str) -> Option<&ExtraInventory> {
        if !self.brew_extras.contains_key(kind) {
            let inventory = ExtraInventory::load(kind)?;
            self.brew_extras.insert(kind.to_owned(), inventory);
        }
        self.brew_extras.get(kind)
    }
    fn install_extra_items(&mut self, kind: &str, packages: Vec<String>) {
        // A failed listing counts every item as not installed.
        let installed: Vec<bool> = match self.brew_extra_inventory(kind) {
            Some(inventory) => packages.iter().map(|p| inventory.satisfied(p)).collect(),
            None => vec![false; packages.len()],
        };
        for (package, installed) in packages.iter().zip(installed) {
            self.install_extra_item(kind, package, installed);
        }
    }
    fn install_extra_item(&mut self, kind: &str, package: &str, installed: bool) {
        if installed {
            self.runner
                .skip(format!("{kind} {package}"), "already installed");
            self.runner.group_last_brew_result(
                BrewSummaryKind::AlreadyInstalled,
                [brew_summary_item(kind, package)],
            );
        } else {
            let (program, args) = package_argv(PackageAction::Install, kind, package, false)
                .expect("extra install kinds are in the package table");
            self.runner
                .command(format!("{kind} {package}"), program, args);
            if !self.runner.dry_run {
                self.brew_extras.remove(kind);
            }
            self.runner.group_last_brew_result(
                BrewSummaryKind::Installed,
                [brew_summary_item(kind, package)],
            );
        }
    }
    pub(crate) fn brew_upgrade(&mut self, casks: bool) {
        if !have("brew") {
            self.runner.skip(
                if casks { "brew casks" } else { "brew upgrade" },
                "Homebrew not installed",
            );
            return;
        }
        let configured_only =
            casks && self.config.brew_cask_upgrade == CaskUpgradeScope::Configured;
        let greedy = casks && self.config.brew_cask_greedy;
        let mut args = brew_upgrade_args(casks, greedy);
        args.push("--verbose");
        let (outdated, pinned) = if self.runner.dry_run {
            let scope = match (casks, configured_only) {
                (false, _) => "installed formulae",
                (true, false) => "installed casks",
                (true, true) => "configured casks",
            };
            let label = if greedy {
                format!("{scope} (greedy)")
            } else {
                scope.to_owned()
            };
            (vec![label], Vec::new())
        } else if configured_only {
            let configured = self.config.brew_casks.clone();
            match self.brew_outdated() {
                Some(snapshot) => snapshot.configured_cask_items(&configured),
                // No snapshot: name every installed configured cask so the
                // scope still holds; Homebrew skips the current ones.
                None => {
                    let inventory = BrewInventory::load();
                    let installed = configured
                        .into_iter()
                        .filter(|cask| match &inventory {
                            Some(inventory) => inventory.installed("cask", cask),
                            None => brew_item_installed("cask", cask),
                        })
                        .collect();
                    (installed, Vec::new())
                }
            }
        } else {
            match self.brew_outdated() {
                Some(snapshot) => snapshot.upgrade_items(casks),
                None => (
                    vec![if casks {
                        "casks (package list unavailable)".to_owned()
                    } else {
                        "formulae (package list unavailable)".to_owned()
                    }],
                    Vec::new(),
                ),
            }
        };
        if configured_only && !self.runner.dry_run {
            if outdated.is_empty() {
                // Nothing in scope: no `brew upgrade --cask` without names,
                // which would upgrade every installed cask.
                self.runner.ok("brew casks", "no outdated configured casks");
                self.runner.group_last_brew_result(
                    BrewSummaryKind::Upgraded,
                    ["no outdated casks".to_owned()],
                );
            } else {
                args.extend(outdated.iter().map(String::as_str));
                let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
                self.run_brew_upgrade(casks, args, outdated);
            }
            if !pinned.is_empty() {
                self.runner
                    .group_last_brew_result(BrewSummaryKind::Pinned, pinned);
            }
            return;
        }
        if outdated.is_empty() {
            // The snapshot reports nothing to do: skip the slow no-op
            // `brew upgrade` (issue #415).
            let (label, detail) = if casks {
                ("brew casks", "no outdated casks")
            } else {
                ("brew upgrade", "no outdated formulae")
            };
            self.runner.ok(label, detail);
            self.runner
                .group_last_brew_result(BrewSummaryKind::Upgraded, [detail]);
            if !pinned.is_empty() {
                self.runner
                    .group_last_brew_result(BrewSummaryKind::Pinned, pinned);
            }
            return;
        }
        let mut args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        if configured_only {
            // Dry run: show the same name scoping the real run applies, so
            // the printed command never reads as a bare `--cask` upgrade.
            if self.config.brew_casks.is_empty() {
                args.push("<configured casks>".to_owned());
            } else {
                args.extend(self.config.brew_casks.iter().cloned());
            }
        }
        self.run_brew_upgrade(casks, args, outdated);
        if !pinned.is_empty() {
            self.runner
                .group_last_brew_result(BrewSummaryKind::Pinned, pinned);
        }
    }

    /// Runs one bulk `brew upgrade` (implicit cleanup suppressed) and groups
    /// `items` under it in the summary.
    fn run_brew_upgrade(&mut self, casks: bool, args: Vec<String>, items: Vec<String>) {
        self.runner.command_env(
            if casks { "brew casks" } else { "brew upgrade" },
            "brew",
            args,
            &[(
                OsString::from("HOMEBREW_NO_INSTALL_CLEANUP"),
                OsString::from("1"),
            )],
        );
        self.runner
            .group_last_brew_result(BrewSummaryKind::Upgraded, items);
    }

    /// The run's `brew outdated` snapshot, queried on first use only.
    fn brew_outdated(&mut self) -> Option<&BrewOutdated> {
        let greedy = self.config.brew_cask_greedy;
        self.brew_outdated
            .get_or_insert_with(|| load_brew_outdated(greedy))
            .as_ref()
    }

    /// `brew-update`: refreshes metadata, then lists outdated packages from
    /// the shared snapshot (so the upgrade steps need no second query).
    pub(crate) fn brew_update(&mut self) {
        if !have("brew") {
            self.runner.skip("brew update", "Homebrew not installed");
            return;
        }
        self.runner
            .command("brew update", "brew", ["update", "--verbose"]);
        self.runner
            .group_last_brew_result(BrewSummaryKind::Update, ["metadata"]);
        if self.runner.dry_run {
            let args = brew_outdated_args(self.config.brew_cask_greedy);
            self.runner.command("brew outdated", "brew", args);
        } else {
            match self.brew_outdated().map(BrewOutdated::lines) {
                Some(lines) => {
                    for line in &lines {
                        println!("  {line}");
                    }
                    let detail = match lines.len() {
                        0 => "nothing outdated".to_owned(),
                        1 => "1 outdated package".to_owned(),
                        n => format!("{n} outdated packages"),
                    };
                    self.runner.ok("brew outdated", detail);
                }
                None => self
                    .runner
                    .fail("brew outdated", "could not list outdated packages"),
            }
        }
        self.runner
            .group_last_brew_result(BrewSummaryKind::Update, ["outdated packages checked"]);
    }
    pub(crate) fn brew_extra_update(&mut self, kind: &str) {
        let packages = match kind {
            "mas" => self.config.brew_mas.clone(),
            "vscode" => self.config.brew_vscode.clone(),
            "whalebrew" => self.config.brew_whalebrew.clone(),
            _ => return,
        };
        if packages.is_empty() {
            self.runner
                .skip_without_summary(format!("{kind} update"), "no packages configured");
            return;
        }
        let required = if kind == "vscode" { "code" } else { kind };
        if !have(required) {
            self.runner.skip(
                format!("{kind} update"),
                format!("{required} CLI not installed"),
            );
            return;
        }
        if kind == "whalebrew" && !have("docker") {
            self.runner
                .skip("whalebrew update", "docker CLI not installed");
            return;
        }
        if kind == "whalebrew" && !docker_daemon_running() {
            self.runner
                .skip("whalebrew update", "Docker daemon not running");
            return;
        }
        let Some(inventory) = self.brew_extra_inventory(kind) else {
            let listing = match kind {
                "vscode" => "code --list-extensions",
                "whalebrew" => "whalebrew list",
                _ => "mas list",
            };
            self.runner.fail(
                format!("{kind} update"),
                format!("could not list installed packages (`{listing}` failed)"),
            );
            return;
        };
        let (installed, missing): (Vec<String>, Vec<String>) =
            packages.into_iter().partition(|p| inventory.installed(p));
        for package in missing {
            self.runner.skip(
                format!("{kind} {package}"),
                "not installed (run brew-install)",
            );
        }
        if kind == "vscode" {
            // One `code` process for every extension instead of one each.
            if !installed.is_empty() {
                self.runner
                    .command("vscode update", "code", vscode_update_args(&installed));
                self.runner.group_last_brew_result(
                    BrewSummaryKind::Upgraded,
                    installed.iter().map(|ext| brew_summary_item(kind, ext)),
                );
            }
            return;
        }
        for package in installed {
            let (program, args) = package_argv(PackageAction::Update, kind, &package, false)
                .expect("extra update kinds are in the package table");
            self.runner
                .command(format!("{kind} update {package}"), program, args);
            self.runner.group_last_brew_result(
                BrewSummaryKind::Upgraded,
                [brew_summary_item(kind, &package)],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::{EnvVarGuard, lock_path_env, prepend_to_path};
    use crate::config::Config;
    use crate::runner::{ResultKind, Runner};
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    #[cfg(unix)]
    #[test]
    fn list_stdout_closes_stdin_and_reports_failure_as_none() {
        // A prompting tool must see EOF rather than wait on the terminal.
        let script = "if read -r line; then echo got; else echo eof; fi";
        assert_eq!(
            list_stdout("/bin/sh", &["-c", script]).as_deref(),
            Some("eof\n")
        );
        assert_eq!(list_stdout("/bin/sh", &["-c", "exit 1"]), None);
        assert_eq!(list_stdout("/nonexistent/manul-test-tool", &[]), None);
    }

    #[test]
    fn package_argv_covers_every_kind_and_action() {
        use PackageAction::{Install, Uninstall, Update};
        let argv = |action, kind| package_argv(action, kind, "pkg", false).unwrap();
        assert_eq!(argv(Install, "tap"), ("brew", vec!["tap", "pkg"]));
        assert_eq!(argv(Install, "auto"), argv(Install, "package"));
        assert_eq!(
            argv(Update, "brew"),
            ("brew", vec!["upgrade", "--formula", "--yes", "pkg"])
        );
        assert_eq!(
            argv(Update, "cask"),
            (
                "brew",
                vec!["upgrade", "--cask", "--yes", "--no-quit", "pkg"]
            )
        );
        assert_eq!(
            argv(Update, "vscode"),
            ("code", vec!["--install-extension", "pkg", "--force"])
        );
        assert_eq!(
            argv(Uninstall, "whalebrew"),
            ("whalebrew", vec!["uninstall", "pkg"])
        );
        assert_eq!(argv(Uninstall, "tap"), ("brew", vec!["untap", "pkg"]));
        assert_eq!(
            package_argv(Update, "cask", "pkg", true).unwrap(),
            (
                "brew",
                vec!["upgrade", "--cask", "--yes", "--no-quit", "--greedy", "pkg"]
            )
        );
        assert_eq!(
            package_argv(Update, "brew", "pkg", true).unwrap(),
            argv(Update, "brew"),
            "greedy only applies to casks"
        );
        assert!(package_argv(Update, "tap", "pkg", false).is_none());
        for action in [Install, Update, Uninstall] {
            for kind in ["brew", "cask", "auto", "mas", "vscode", "whalebrew"] {
                let (_, args) = argv(action, kind);
                assert!(args.contains(&"pkg"), "{action:?} {kind}");
            }
        }
    }

    #[test]
    fn vscode_update_args_batch_every_extension_with_one_force() {
        let extensions = ["a.one".to_owned(), "b.two@1.2.3".to_owned()];
        assert_eq!(
            vscode_update_args(&extensions),
            [
                "--install-extension",
                "a.one",
                "--install-extension",
                "b.two@1.2.3",
                "--force"
            ]
        );
    }

    #[test]
    fn parses_brew_outdated_json() {
        let snapshot = parse_brew_outdated(
            r#"{"formulae":[
                {"name":"jq","installed_versions":["1.6"],"current_version":"1.7","pinned":true},
                {"name":"ffmpeg","installed_versions":["6.0","6.1"],"current_version":"7.0","pinned":false},
                {"installed_versions":["0"]}
              ],
              "casks":[{"name":"docker","installed_versions":"4.0","current_version":"4.1"}]}"#,
        )
        .unwrap();
        assert_eq!(
            snapshot.lines(),
            [
                "jq 1.6 -> 1.7 [pinned]",
                "ffmpeg 6.0, 6.1 -> 7.0",
                "docker 4.0 -> 4.1"
            ]
        );
        assert_eq!(
            snapshot.upgrade_items(false),
            (vec!["ffmpeg".to_owned()], vec!["jq".to_owned()])
        );
        assert_eq!(
            snapshot.upgrade_items(true),
            (vec!["docker".to_owned()], Vec::new())
        );
    }

    #[test]
    fn configured_cask_scope_filters_outdated_casks() {
        let snapshot = parse_brew_outdated(
            r#"{"formulae":[],"casks":[
                {"name":"docker","installed_versions":"4.0","current_version":"4.1"},
                {"name":"iterm2","installed_versions":"3.4","current_version":"3.5"},
                {"name":"held","installed_versions":"1","current_version":"2","pinned":true}
              ]}"#,
        )
        .unwrap();
        let configured = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            snapshot.configured_cask_items(&configured(&["Docker", "user/tap/held"])),
            (vec!["docker".to_owned()], vec!["held".to_owned()])
        );
        assert_eq!(
            snapshot.configured_cask_items(&configured(&["firefox"])),
            (Vec::new(), Vec::new())
        );
    }

    #[test]
    fn tool_output_names_cannot_become_options() {
        // GitHub issue #423: short names match, but `--x/docker` would be
        // passed to `brew upgrade` as an option.
        let snapshot = parse_brew_outdated(
            r#"{"formulae":[],"casks":[{"name":"--x/docker"},{"name":"docker"}]}"#,
        )
        .unwrap();
        assert_eq!(
            snapshot.configured_cask_items(&["docker".to_owned()]),
            (vec!["docker".to_owned()], Vec::new())
        );
        for ok in ["wget", "aws-cli", "node_14", "g++"] {
            assert!(valid_whalebrew_command(ok), "{ok}");
        }
        for bad in ["", "-f", "--all", "../x", "a/b", ".", "a\u{7}", "a b"] {
            assert!(!valid_whalebrew_command(bad), "{bad:?}");
        }
    }

    #[test]
    fn brew_upgrade_args_add_greedy_to_casks_only() {
        assert_eq!(
            brew_upgrade_args(true, true),
            ["upgrade", "--cask", "--yes", "--no-quit", "--greedy"]
        );
        assert_eq!(
            brew_upgrade_args(true, false),
            ["upgrade", "--cask", "--yes", "--no-quit"]
        );
        assert_eq!(
            brew_upgrade_args(false, true),
            ["upgrade", "--formula", "--yes"]
        );
    }

    #[test]
    fn malformed_brew_outdated_json_is_unavailable() {
        for bad in [
            "",
            "not json",
            "[]",
            r#"{"formulae":[]}"#,
            r#"{"formulae":{},"casks":[]}"#,
        ] {
            assert!(parse_brew_outdated(bad).is_none(), "{bad}");
        }
        assert_eq!(
            parse_brew_outdated(r#"{"formulae":[],"casks":[]}"#),
            Some(BrewOutdated::default())
        );
    }

    #[cfg(unix)]
    const FAKE_BREW_SCRIPT: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE_BREW_LOG"
case "$1" in
  tap)
    if [ -z "$2" ]; then
      if [ "$FAKE_BREW_FAIL_TAP" = "1" ]; then exit 1; fi
      printf '%s\n' $FAKE_BREW_TAPS
      exit 0
    fi
    exit 0
    ;;
  list)
    if [ "$2" = "--formula" ]; then
      if [ -z "$3" ] || [ "$3" = "--full-name" ]; then
        if [ "$FAKE_BREW_FAIL_FORMULA" = "1" ]; then exit 1; fi
        printf '%s\n' $FAKE_BREW_FORMULAE
        exit 0
      fi
      case " $FAKE_BREW_FORMULAE $FAKE_BREW_ALIASES " in
        *" $3 "*) exit 0 ;;
        *) exit 1 ;;
      esac
    elif [ "$2" = "--cask" ]; then
      if [ -z "$3" ]; then
        if [ "$FAKE_BREW_FAIL_CASK" = "1" ]; then exit 1; fi
        printf '%s\n' $FAKE_BREW_CASKS
        exit 0
      fi
      case " $FAKE_BREW_CASKS $FAKE_BREW_ALIASES " in
        *" $3 "*) exit 0 ;;
        *) exit 1 ;;
      esac
    fi
    exit 0
    ;;
  *)
    exit 0
    ;;
esac
"#;

    #[cfg(unix)]
    fn write_fake_brew(bin_dir: &Path) -> PathBuf {
        fs::create_dir_all(bin_dir).unwrap();
        let brew_path = bin_dir.join("brew");
        fs::write(&brew_path, FAKE_BREW_SCRIPT).unwrap();
        fs::set_permissions(&brew_path, fs::Permissions::from_mode(0o755)).unwrap();
        brew_path
    }

    #[test]
    fn inventory_matches_fully_qualified_and_short_tap_formula_names() {
        // GitHub issue #210: configured `user/tap/foo` must match the
        // inventory just like the per-item `brew list --formula` fallback.
        let inventory = BrewInventory {
            taps: HashSet::new(),
            formulae: with_short_formula_names(
                ["jq".to_owned(), "tw93/tap/mole".to_owned()].into(),
            ),
            casks: HashSet::new(),
        };
        assert!(inventory.contains("brew", "jq"));
        assert!(inventory.contains("brew", "tw93/tap/mole"));
        assert!(inventory.contains("brew", "mole"));
        assert!(inventory.contains("package", "tw93/tap/mole"));
        assert!(!inventory.contains("brew", "other/tap/mole"));
        assert!(!inventory.contains("brew", "tap/mole"));
    }

    #[cfg(unix)]
    #[test]
    fn tap_checks_ignore_letter_case() {
        let _lock = lock_path_env();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_brew(&bin_dir);
        let log_path = dir.path().join("brew.log");
        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_BREW_LOG", log_path.into());
        let _taps = EnvVarGuard::set("FAKE_BREW_TAPS", "user/tap".into());

        let inventory = BrewInventory::load().unwrap();
        assert!(inventory.installed("tap", "User/Tap"));
        assert!(!inventory.installed("tap", "User/Other"));
        assert!(brew_item_installed("tap", "User/Tap"));
    }

    #[cfg(unix)]
    #[test]
    fn brew_install_loads_inventory_once_regardless_of_package_count() {
        let _lock = lock_path_env();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_brew(&bin_dir);
        let log_path = dir.path().join("brew.log");
        fs::write(&log_path, "").unwrap();

        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_BREW_LOG", log_path.clone().into());
        let _taps = EnvVarGuard::set("FAKE_BREW_TAPS", "user/tap-a user/tap-b".into());
        let _formulae = EnvVarGuard::set("FAKE_BREW_FORMULAE", "already-formula".into());
        let _casks = EnvVarGuard::set("FAKE_BREW_CASKS", "already-cask".into());

        // Seven configured entries across all four kinds; a per-item
        // subprocess design would issue at least that many `brew` calls.
        let mut app = App {
            config: Config {
                brew_taps: vec![
                    "user/tap-a".into(),
                    "user/tap-b".into(),
                    "user/tap-c".into(),
                ],
                brew_brews: vec!["already-formula".into(), "missing-formula".into()],
                brew_casks: vec!["already-cask".into(), "missing-cask".into()],
                legacy_brew_packages: vec!["missing-legacy".into()],
                ..Config::default()
            },
            // dry_run: an actual install/tap for a missing item is only
            // recorded, never executed, so the log reflects only the
            // inventory-loading calls.
            runner: Runner::new(true),
            brew_checked: false,
            self_updated: false,
            xcode_done: false,
            chezmoi_done: false,
            global_skill_issues_reported: false,
            brew_outdated: None,
            brew_extras: Default::default(),
            remote_skill_trees: Default::default(),
        };
        app.brew_install();

        // 3 inventory calls (tap, list --formula, list --cask), then one
        // confirming `brew list` per formula/cask miss (two for the legacy
        // entry); inventory hits and tap misses cost nothing extra.
        let log = fs::read_to_string(&log_path).unwrap();
        let invocations: Vec<&str> = log.lines().collect();
        assert_eq!(
            invocations,
            [
                "tap",
                "list --formula --full-name",
                "list --cask",
                "list --formula missing-formula",
                "list --cask missing-cask",
                "list --formula missing-legacy",
                "list --cask missing-legacy",
            ],
            "unexpected brew invocations:\n{log}"
        );

        let skipped: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::Skipped)
            .map(|r| r.label.as_str())
            .collect();
        assert!(skipped.iter().any(|l| l.contains("user/tap-a")));
        assert!(skipped.iter().any(|l| l.contains("user/tap-b")));
        assert!(skipped.iter().any(|l| l.contains("already-formula")));
        assert!(skipped.iter().any(|l| l.contains("already-cask")));

        let attempted: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::DryRun)
            .map(|r| r.label.as_str())
            .collect();
        assert!(attempted.iter().any(|l| l.contains("user/tap-c")));
        assert!(attempted.iter().any(|l| l.contains("missing-formula")));
        assert!(attempted.iter().any(|l| l.contains("missing-cask")));
        assert!(attempted.iter().any(|l| l.contains("missing-legacy")));
    }

    #[cfg(unix)]
    #[test]
    fn brew_install_falls_back_to_per_item_checks_when_inventory_load_fails() {
        let _lock = lock_path_env();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_brew(&bin_dir);
        let log_path = dir.path().join("brew.log");
        fs::write(&log_path, "").unwrap();

        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_BREW_LOG", log_path.clone().into());
        let _taps = EnvVarGuard::set("FAKE_BREW_TAPS", "user/tap-a".into());
        let _formulae = EnvVarGuard::set("FAKE_BREW_FORMULAE", "already-formula".into());
        let _casks = EnvVarGuard::set("FAKE_BREW_CASKS", "already-cask".into());
        // Simulate the inventory's formula listing failing; behavior must
        // still be correct via the old per-item fallback, just at the cost
        // of one subprocess call per configured item.
        let _fail = EnvVarGuard::set("FAKE_BREW_FAIL_FORMULA", "1".into());

        let mut app = App {
            config: Config {
                brew_taps: vec!["user/tap-a".into()],
                brew_brews: vec!["already-formula".into(), "missing-formula".into()],
                brew_casks: vec!["already-cask".into()],
                ..Config::default()
            },
            runner: Runner::new(true),
            brew_checked: false,
            self_updated: false,
            xcode_done: false,
            chezmoi_done: false,
            global_skill_issues_reported: false,
            brew_outdated: None,
            brew_extras: Default::default(),
            remote_skill_trees: Default::default(),
        };
        app.brew_install();

        // 2 calls for the failed inventory-load attempt (tap, then the
        // failing formula listing short-circuits before the cask listing)
        // + 4 per-item fallback calls (one per configured entry) = 6.
        let log = fs::read_to_string(&log_path).unwrap();
        let invocations = log.lines().count();
        assert_eq!(
            invocations, 6,
            "expected the failed inventory load plus one fallback call per item, got:\n{log}"
        );

        let skipped: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::Skipped)
            .map(|r| r.label.as_str())
            .collect();
        assert!(skipped.iter().any(|l| l.contains("user/tap-a")));
        assert!(skipped.iter().any(|l| l.contains("already-formula")));
        assert!(skipped.iter().any(|l| l.contains("already-cask")));

        let attempted: Vec<&str> = app
            .runner
            .results
            .iter()
            .filter(|r| r.kind == ResultKind::DryRun)
            .map(|r| r.label.as_str())
            .collect();
        assert!(attempted.iter().any(|l| l.contains("missing-formula")));
    }

    #[cfg(unix)]
    #[test]
    fn brew_install_treats_aliases_and_tap_qualified_casks_as_installed() {
        // GitHub issue #244: `brew list` output omits formula aliases and
        // tap-qualified cask names, but `brew list --formula python3` and
        // `brew list --cask user/tap/foo` succeed.
        let _lock = lock_path_env();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_brew(&bin_dir);
        let log_path = dir.path().join("brew.log");
        fs::write(&log_path, "").unwrap();

        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_BREW_LOG", log_path.clone().into());
        let _taps = EnvVarGuard::set("FAKE_BREW_TAPS", "".into());
        let _formulae = EnvVarGuard::set("FAKE_BREW_FORMULAE", "python@3.14".into());
        let _casks = EnvVarGuard::set("FAKE_BREW_CASKS", "foo".into());
        let _aliases = EnvVarGuard::set("FAKE_BREW_ALIASES", "python3 user/tap/foo".into());

        let mut app = App {
            config: Config {
                brew_taps: Vec::new(),
                brew_brews: vec!["python3".into(), "missing-formula".into()],
                brew_casks: vec!["user/tap/foo".into()],
                ..Config::default()
            },
            runner: Runner::new(true),
            brew_checked: false,
            self_updated: false,
            xcode_done: false,
            chezmoi_done: false,
            global_skill_issues_reported: false,
            brew_outdated: None,
            brew_extras: Default::default(),
            remote_skill_trees: Default::default(),
        };
        app.brew_install();

        let labels = |kind: ResultKind| -> Vec<String> {
            app.runner
                .results
                .iter()
                .filter(|r| r.kind == kind)
                .map(|r| r.label.clone())
                .collect()
        };
        let skipped = labels(ResultKind::Skipped);
        assert!(skipped.iter().any(|l| l.contains("python3")));
        assert!(skipped.iter().any(|l| l.contains("user/tap/foo")));
        let attempted = labels(ResultKind::DryRun);
        assert_eq!(attempted.len(), 1, "{attempted:?}");
        assert!(attempted[0].contains("missing-formula"));
    }

    #[test]
    fn extra_listings_parse_installed_items() {
        let mas = parse_mas_ids(
            "497799835  Xcode         (15.0)\n  409183694 Keynote (14.1)\nNo installed apps found\n",
        );
        assert_eq!(
            mas,
            HashSet::from(["497799835".to_owned(), "409183694".to_owned()])
        );

        let vscode = parse_vscode_extensions(
            "Rust-Lang.rust-analyzer@0.3.1\n\nesbenp.prettier-vscode@10.1.0\n",
        );
        assert!(vscode_extension_listed(&vscode, "rust-lang.rust-analyzer"));
        assert!(vscode_extension_listed(
            &vscode,
            "esbenp.prettier-vscode@10.1.0"
        ));
        assert!(!vscode_extension_listed(&vscode, "ms-python.python"));
        // GitHub issue #405: a pin needs exactly that installed version.
        for (extension, satisfied) in [
            ("Esbenp.prettier-vscode", true),
            ("Esbenp.prettier-vscode@10.1.0", true),
            ("esbenp.prettier-vscode@prerelease", true),
            ("esbenp.prettier-vscode@10.1", false),
            ("esbenp.prettier-vscode@9.0.0", false),
            ("ms-python.python", false),
        ] {
            assert_eq!(
                vscode_extension_satisfied(&vscode, extension),
                satisfied,
                "{extension}"
            );
        }
        assert!(vscode_extension_listed(
            &vscode,
            "esbenp.prettier-vscode@9.0.0"
        ));

        let whalebrew = parse_whalebrew_list("COMMAND  IMAGE\nwget  whalebrew/wget\n");
        assert_eq!(
            whalebrew_command_for(&whalebrew, "whalebrew/wget").as_deref(),
            Some("wget")
        );
        assert_eq!(whalebrew_command_for(&whalebrew, "whalebrew/curl"), None);
    }

    #[cfg(unix)]
    fn write_fake_lister(bin_dir: &Path, name: &str, listing: &str) {
        fs::create_dir_all(bin_dir).unwrap();
        let path = bin_dir.join(name);
        let script =
            format!("#!/bin/sh\necho \"{name} $*\" >> \"$FAKE_EXTRA_LOG\"\nprintf '{listing}'\n");
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn extra_items_are_listed_once_per_run() {
        // GitHub issues #266, #415: one listing per run, however many items.
        let _lock = lock_path_env();
        let dir = tempfile::tempdir().unwrap();
        let bin_dir = dir.path().join("bin");
        write_fake_lister(&bin_dir, "mas", "111  One  (1.0)\\n222  Two  (2.0)\\n");
        write_fake_lister(&bin_dir, "code", "pub.one@2.0\\npub.two@1.0\\n");
        write_fake_lister(&bin_dir, "whalebrew", "COMMAND  IMAGE\\none  img/one\\n");
        write_fake_lister(&bin_dir, "docker", "");
        let log_path = dir.path().join("extra.log");
        fs::write(&log_path, "").unwrap();
        let _path = EnvVarGuard::set("PATH", prepend_to_path(&bin_dir));
        let _log = EnvVarGuard::set("FAKE_EXTRA_LOG", log_path.clone().into());

        let mut app = App {
            config: Config {
                brew_mas: vec!["111".into(), "222".into(), "333".into()],
                brew_vscode: vec!["pub.one".into(), "Pub.Two@1.0".into(), "pub.three".into()],
                brew_whalebrew: vec!["img/one".into(), "img/two".into()],
                brew_taps: Vec::new(),
                brew_brews: Vec::new(),
                brew_casks: Vec::new(),
                legacy_brew_packages: Vec::new(),
                ..Config::default()
            },
            runner: Runner::new(true),
            brew_checked: false,
            self_updated: false,
            xcode_done: false,
            chezmoi_done: false,
            global_skill_issues_reported: false,
            brew_outdated: None,
            brew_extras: Default::default(),
            remote_skill_trees: Default::default(),
        };
        app.brew_install();
        app.brew_extra_update("mas");
        app.brew_extra_update("vscode");
        app.brew_extra_update("whalebrew");

        let log = fs::read_to_string(&log_path).unwrap();
        assert_eq!(
            log.lines().collect::<Vec<_>>(),
            [
                "mas list",
                "code --list-extensions --show-versions",
                "whalebrew list",
                "docker info",
            ],
            "unexpected invocations:\n{log}"
        );

        let labels = |kind: ResultKind| -> Vec<String> {
            app.runner
                .results
                .iter()
                .filter(|r| r.kind == kind)
                .map(|r| r.label.clone())
                .collect()
        };
        let skipped = labels(ResultKind::Skipped);
        for label in [
            "mas 111",
            "mas 222",
            "vscode pub.one",
            "vscode Pub.Two@1.0",
            "whalebrew img/one",
            "mas 333",
            "vscode pub.three",
            "whalebrew img/two",
        ] {
            assert!(skipped.iter().any(|l| l == label), "{label}: {skipped:?}");
        }
        let attempted = labels(ResultKind::DryRun);
        for label in [
            "mas 333",
            "vscode pub.three",
            "whalebrew img/two",
            "mas update 111",
            "mas update 222",
            // One batched `code` call for both installed extensions.
            "vscode update",
            "whalebrew update img/one",
        ] {
            assert!(
                attempted.iter().any(|l| l == label),
                "{label}: {attempted:?}"
            );
        }
        assert_eq!(attempted.len(), 7, "{attempted:?}");
    }
}
