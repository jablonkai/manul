//! Compiled defaults layered with the user's strict TOML configuration.

mod defaults;
mod legacy;
mod load;
mod sections;
mod template;
mod validate;

pub(crate) use legacy::normalize_legacy_brew_toml;
pub(crate) use load::is_root_key;
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
pub use template::USER_CONFIG_TEMPLATE;
pub use validate::{
    XCODE_RUNTIME_PLATFORMS, cargo_tool_spec, normalize_cargo_name, normalize_python_name,
    npm_package_name, parse_xcode_version_file, uv_tool_name, valid_brew_package, valid_brew_tap,
    valid_cargo_crate, valid_mas_id, valid_sdkman_candidate, valid_vscode_extension,
    valid_whalebrew_image, validate_chezmoi_repo, validate_flutter_channel,
    validate_flutter_version, validate_xcode_version, xcode_runtime_key, xcode_version_key,
};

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
    /// `[brew].cask_upgrade`: which casks `brew-casks` upgrades.
    pub brew_cask_upgrade: CaskUpgradeScope,
    /// `[brew].cask_greedy`: pass `--greedy` to cask upgrades so
    /// self-updating (`auto_updates`) casks are upgraded too.
    pub brew_cask_greedy: bool,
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
    /// SDKMAN candidates (`[sdkman].candidates`) the `sdk` step installs when
    /// missing or upgrades one by one; other installed candidates are left
    /// alone.
    pub sdkman_candidates: Vec<String>,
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
    /// `[cleanup].docker`: let the opt-in `cleanup` step also run
    /// `docker system prune -f` (removes stopped containers, unused networks
    /// and dangling images). Off by default.
    pub cleanup_docker: bool,
    /// `auto_register`: whether a normal run registers the unregistered
    /// `.manul.conf` project containing the current directory.
    pub auto_register: AutoRegister,
    pub config_dir: PathBuf,
}

/// Whether a normal run registers an unregistered `.manul.conf` project found
/// from the current directory. `Ask` (the default) prompts on a terminal and
/// never registers without confirmation; `Always` registers silently;
/// `Never` leaves registration to `manul project add`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AutoRegister {
    #[default]
    Ask,
    Always,
    Never,
}

impl AutoRegister {
    /// Parses an `auto_register` value strictly: only `"ask"`, `"always"`
    /// and `"never"` are accepted.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "ask" => Ok(Self::Ask),
            "always" => Ok(Self::Always),
            "never" => Ok(Self::Never),
            other => Err(format!(
                "invalid auto_register '{other}' (expected \"ask\", \"always\" or \"never\")"
            )),
        }
    }
}

/// How the `flutter` step upgrades the SDK. `Force` (the default) discards
/// local framework/engine changes via `--force`; `Safe` keeps them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FlutterUpgradeMode {
    Safe,
    #[default]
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

/// Which casks the `brew-casks` step upgrades. `All` (the default) upgrades
/// every installed cask; `Configured` only outdated casks in `[brew] casks`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CaskUpgradeScope {
    #[default]
    All,
    Configured,
}

impl CaskUpgradeScope {
    /// Parses a `cask_upgrade` value strictly: only `"all"` and
    /// `"configured"` are accepted.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "all" => Ok(Self::All),
            "configured" => Ok(Self::Configured),
            other => Err(format!(
                "invalid [brew] cask_upgrade '{other}' (expected \"all\" or \"configured\")"
            )),
        }
    }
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

/// Resolves the `MANUL_CONFIG_DIR` override. An unset or empty value means
/// "no override"; a relative value is an error, so the user config, project
/// registry and synced files never resolve against the current directory.
pub fn config_dir_override() -> Result<Option<PathBuf>, String> {
    validate_config_dir_override(env::var_os("MANUL_CONFIG_DIR"))
}

/// Pure validation core of [`config_dir_override`], testable without
/// mutating the process environment.
fn validate_config_dir_override(raw: Option<OsString>) -> Result<Option<PathBuf>, String> {
    let Some(raw) = raw.filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let path = PathBuf::from(raw);
    if !path.is_absolute() {
        return Err(format!(
            "manul: $MANUL_CONFIG_DIR ('{}') must be an absolute path",
            path.display()
        ));
    }
    Ok(Some(path))
}

pub(crate) fn expand_home(value: String) -> PathBuf {
    if value == "~" {
        home_dir().unwrap_or_default()
    } else if let Some(rest) = value.strip_prefix("~/") {
        home_dir().unwrap_or_default().join(rest)
    } else {
        PathBuf::from(value)
    }
}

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
    fn config_dir_override_ignores_unset_and_empty_and_rejects_relative() {
        assert_eq!(validate_config_dir_override(None), Ok(None));
        assert_eq!(
            validate_config_dir_override(Some(OsString::new())),
            Ok(None)
        );
        assert!(validate_config_dir_override(Some(OsString::from("relative/dir"))).is_err());
        assert!(validate_config_dir_override(Some(OsString::from("."))).is_err());
        assert_eq!(
            validate_config_dir_override(Some(OsString::from("/tmp/manul"))),
            Ok(Some(PathBuf::from("/tmp/manul")))
        );
    }

    #[test]
    fn home_dir_accepts_trustworthy_absolute_path() {
        assert_eq!(
            validate_home(Some(OsString::from("/Users/demo"))).unwrap(),
            PathBuf::from("/Users/demo")
        );
    }
}
