use crate::app::App;
use crate::app::steps::validate_step_config;
use crate::config::{Config, home_dir, validate_chezmoi_repo};
use crate::runner::have;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

/// `chezmoi init` arguments. `--` ends option parsing before the
/// (already validated) repository; scripts are excluded from the initial
/// apply unless explicitly enabled.
fn chezmoi_init_args(repo: &str, apply: bool, run_scripts: bool) -> Vec<String> {
    let mut args = vec!["init".to_owned()];
    if apply {
        args.push("--apply".into());
        if !run_scripts {
            args.push("--exclude=scripts".into());
        }
    }
    args.push("--".into());
    args.push(repo.to_owned());
    args
}

/// `chezmoi update` arguments; never `--force`.
fn chezmoi_update_args(run_scripts: bool) -> Vec<String> {
    let mut args = vec!["update".to_owned()];
    if !run_scripts {
        args.push("--exclude=scripts".into());
    }
    args
}

/// The chezmoi source directory: `chezmoi source-path` when chezmoi is
/// installed (honours a custom `sourceDir`), otherwise chezmoi's default
/// `$XDG_DATA_HOME/chezmoi` (`~/.local/share/chezmoi`).
fn chezmoi_source_dir() -> Result<PathBuf, String> {
    if have("chezmoi") {
        let output = Command::new("chezmoi")
            .arg("source-path")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if !output.status.success() {
            return Err(format!("exited with {}", output.status));
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if path.is_empty() || !Path::new(&path).is_absolute() {
            return Err(format!("unexpected source path '{path}'"));
        }
        return Ok(PathBuf::from(path));
    }
    match env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(data) if data.is_absolute() => Ok(data.join("chezmoi")),
        _ => Ok(home_dir()?.join(".local/share/chezmoi")),
    }
}

/// Whether a chezmoi source directory is present. Only a missing path or an
/// empty directory counts as absent; anything else (including an unreadable
/// path or a non-directory) is treated as existing so it is never replaced.
fn chezmoi_source_exists(path: &Path) -> bool {
    match fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_some(),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

impl App {
    /// `manul init` dotfile bootstrap: when a repository is configured (or
    /// given with `--chezmoi-repo`), installs chezmoi with Homebrew if it is
    /// missing and runs `chezmoi init` unless a chezmoi source directory
    /// already exists (it is never replaced). With `apply_on_init` the
    /// managed state is applied in the same call and the manul configuration
    /// is reloaded, so a chezmoi-managed config.toml affects the rest of the
    /// run. Scripts are excluded unless `run_scripts` is set.
    pub(crate) fn chezmoi_init(&mut self, repo_override: Option<&str>) {
        let repo = repo_override.map_or_else(|| self.config.chezmoi_repo.clone(), str::to_owned);
        if repo.is_empty() {
            return;
        }
        if let Err(e) = validate_chezmoi_repo(&repo) {
            self.runner.fail("chezmoi init", e);
            return;
        }
        if have("chezmoi") {
            self.runner.skip("install chezmoi", "already installed");
        } else if !have("brew") && !self.runner.dry_run {
            self.runner.fail(
                "install chezmoi",
                "chezmoi not installed and Homebrew unavailable",
            );
            return;
        } else if !self
            .runner
            .command("brew install chezmoi", "brew", ["install", "chezmoi"])
        {
            self.runner
                .skip("chezmoi init", "chezmoi installation failed");
            return;
        } else if !self.runner.dry_run && !have("chezmoi") {
            self.runner.fail(
                "chezmoi init",
                "chezmoi not found on PATH after installation",
            );
            return;
        }
        let source = match chezmoi_source_dir() {
            Ok(source) => source,
            Err(e) => {
                self.runner.fail("chezmoi source-path", e);
                return;
            }
        };
        if chezmoi_source_exists(&source) {
            self.runner.skip(
                "chezmoi init",
                format!(
                    "source directory {} already exists; not reinitialized (run `manul chezmoi` to update)",
                    source.display()
                ),
            );
            return;
        }
        let apply = self.config.chezmoi_apply_on_init;
        if !self.runner.command(
            format!("chezmoi init {repo}"),
            "chezmoi",
            chezmoi_init_args(&repo, apply, self.config.chezmoi_run_scripts),
        ) || !apply
        {
            return;
        }
        self.chezmoi_done = true;
        if self.runner.dry_run {
            println!(
                "[dry-run] would reload manul configuration from {}",
                self.config.user_config().display()
            );
        } else {
            self.reload_config();
        }
    }
    /// Reloads the user configuration from the current config directory
    /// after chezmoi applied dotfiles. On error the failure is recorded and
    /// the previous configuration stays in effect for the remaining steps.
    fn reload_config(&mut self) {
        let reloaded = Config::load_in(self.config.config_dir.clone())
            .and_then(|config| validate_step_config(&config).map(|()| config));
        match reloaded {
            Ok(config) => {
                println!(
                    "reloaded manul configuration from {}",
                    config.user_config().display()
                );
                self.config = config;
            }
            Err(e) => self.runner.fail(
                "reload manul configuration",
                format!("{e} (continuing with the previous configuration)"),
            ),
        }
    }
    /// Opt-in `chezmoi` step: `chezmoi update` (git pull + apply) for an
    /// initialized source directory, excluding scripts unless `run_scripts`
    /// is set. `--force` is never passed, so chezmoi keeps its normal
    /// conflict handling.
    pub(crate) fn chezmoi_update(&mut self) {
        if self.chezmoi_done {
            self.runner
                .skip("chezmoi update", "initialized and applied by init");
            return;
        }
        if !have("chezmoi") {
            self.runner.skip(
                "chezmoi update",
                "chezmoi not installed (set [chezmoi].repo or use `manul init --chezmoi-repo <repo>`)",
            );
            return;
        }
        let source = match chezmoi_source_dir() {
            Ok(source) => source,
            Err(e) => {
                self.runner.fail("chezmoi source-path", e);
                return;
            }
        };
        if !chezmoi_source_exists(&source) {
            self.runner.skip(
                "chezmoi update",
                format!(
                    "not initialized: no chezmoi source directory at {} (run `manul init --chezmoi-repo <repo>`)",
                    source.display()
                ),
            );
            return;
        }
        self.runner.command(
            "chezmoi update",
            "chezmoi",
            chezmoi_update_args(self.config.chezmoi_run_scripts),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::{EnvVarGuard, PATH_ENV_LOCK};
    use crate::runner::{ResultKind, Runner};

    #[test]
    fn chezmoi_init_args_exclude_scripts_unless_enabled() {
        assert_eq!(
            chezmoi_init_args("user", true, false),
            ["init", "--apply", "--exclude=scripts", "--", "user"]
        );
        assert_eq!(
            chezmoi_init_args("user", true, true),
            ["init", "--apply", "--", "user"]
        );
        assert_eq!(
            chezmoi_init_args("user", false, false),
            ["init", "--", "user"]
        );
    }

    #[test]
    fn chezmoi_update_args_never_force() {
        assert_eq!(chezmoi_update_args(false), ["update", "--exclude=scripts"]);
        assert_eq!(chezmoi_update_args(true), ["update"]);
    }

    #[test]
    fn chezmoi_source_exists_only_for_non_empty_or_non_directory_paths() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("chezmoi");
        assert!(!chezmoi_source_exists(&source));
        fs::create_dir(&source).unwrap();
        assert!(!chezmoi_source_exists(&source));
        fs::write(source.join("dot_zshrc"), "").unwrap();
        assert!(chezmoi_source_exists(&source));
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(chezmoi_source_exists(&file));
    }

    #[cfg(unix)]
    mod chezmoi {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        const REPO: &str = "git@github.com:user/dotfiles.git";

        struct Fixture {
            _dir: tempfile::TempDir,
            bin: PathBuf,
            config_dir: PathBuf,
            source: PathBuf,
            log: PathBuf,
        }
        fn executable(path: &Path, contents: &str) {
            fs::write(path, contents).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        /// Fake `chezmoi` (optionally installed up front) and `brew` whose
        /// `install chezmoi` installs it. `chezmoi source-path` prints the
        /// fixture source; `chezmoi init` populates it and writes a manul
        /// config.toml, as a dotfiles repository managing it would.
        fn fixture(with_chezmoi: bool) -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            let config_dir = dir.path().join("config");
            let source = dir.path().join("source");
            let log = dir.path().join("commands.log");
            fs::create_dir_all(&bin).unwrap();
            fs::create_dir_all(&config_dir).unwrap();
            let managed = dir.path().join("managed.toml");
            fs::write(&managed, "[chezmoi]\nrepo = \"reloaded/dotfiles\"\n").unwrap();
            let template = dir.path().join("chezmoi.template");
            let chezmoi = format!(
                "#!/bin/sh\nprintf 'chezmoi %s\\n' \"$*\" >> '{log}'\n\
                 if [ \"$1\" = source-path ]; then printf '%s\\n' '{source}'; exit 0; fi\n\
                 if [ \"$1\" = init ]; then /bin/mkdir -p '{source}'; /bin/cp '{managed}' '{source}/dot_manul'; /bin/cp '{managed}' '{config}/config.toml'; fi\n",
                log = log.display(),
                source = source.display(),
                managed = managed.display(),
                config = config_dir.display(),
            );
            fs::write(&template, &chezmoi).unwrap();
            if with_chezmoi {
                executable(&bin.join("chezmoi"), &chezmoi);
            }
            executable(
                &bin.join("brew"),
                &format!(
                    "#!/bin/sh\nprintf 'brew %s\\n' \"$*\" >> '{log}'\n\
                     if [ \"$1 $2\" = 'install chezmoi' ]; then /bin/cp '{template}' '{target}'; /bin/chmod 755 '{target}'; fi\n",
                    log = log.display(),
                    template = template.display(),
                    target = bin.join("chezmoi").display(),
                ),
            );
            Fixture {
                _dir: dir,
                bin,
                config_dir,
                source,
                log,
            }
        }
        fn app(f: &Fixture, dry_run: bool, config: Config) -> App {
            App {
                config: Config {
                    config_dir: f.config_dir.clone(),
                    ..config
                },
                runner: Runner::new(dry_run),
                brew_checked: false,
                self_updated: false,
                xcode_done: false,
                chezmoi_done: false,
            }
        }
        fn log(f: &Fixture) -> String {
            fs::read_to_string(&f.log).unwrap_or_default()
        }

        #[test]
        fn init_installs_initializes_applies_and_reloads_config() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(false);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let mut app = app(&f, false, Config::default());
            app.chezmoi_init(Some(REPO));
            assert!(!app.runner.failed);
            assert_eq!(
                log(&f),
                format!(
                    "brew install chezmoi\nchezmoi source-path\n\
                     chezmoi init --apply --exclude=scripts -- {REPO}\n"
                )
            );
            assert!(app.chezmoi_done);
            // The chezmoi-managed config.toml is in effect for later steps.
            assert_eq!(app.config.chezmoi_repo, "reloaded/dotfiles");
            assert_eq!(app.config.config_dir, f.config_dir);
            // The explicit step in the same run does not update again.
            app.chezmoi_update();
            assert_eq!(log(&f).lines().count(), 3);
        }

        #[test]
        fn init_uses_configured_repo_and_runs_scripts_only_when_enabled() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let config = Config {
                chezmoi_repo: "user".into(),
                chezmoi_run_scripts: true,
                ..Config::default()
            };
            let mut app = app(&f, false, config);
            app.chezmoi_init(None);
            assert!(!app.runner.failed);
            assert_eq!(
                log(&f),
                "chezmoi source-path\nchezmoi init --apply -- user\n"
            );
        }

        #[test]
        fn init_without_apply_does_not_reload_config() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let config = Config {
                chezmoi_repo: "user".into(),
                chezmoi_apply_on_init: false,
                ..Config::default()
            };
            let mut app = app(&f, false, config);
            app.chezmoi_init(None);
            assert_eq!(log(&f), "chezmoi source-path\nchezmoi init -- user\n");
            assert_eq!(app.config.chezmoi_repo, "user");
            assert!(!app.chezmoi_done);
        }

        #[test]
        fn init_without_repo_does_nothing() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(false);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let mut app = app(&f, false, Config::default());
            app.chezmoi_init(None);
            assert!(log(&f).is_empty());
            assert!(app.runner.results.is_empty());
        }

        #[test]
        fn init_never_replaces_existing_source_and_update_runs_after() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            fs::create_dir_all(&f.source).unwrap();
            fs::write(f.source.join("dot_zshrc"), "").unwrap();
            let mut app = app(&f, false, Config::default());
            app.chezmoi_init(Some(REPO));
            assert!(!app.runner.failed);
            assert_eq!(log(&f), "chezmoi source-path\n");
            assert!(!f.config_dir.join("config.toml").exists());
            assert!(app.runner.results.iter().any(|r| {
                r.label == "chezmoi init"
                    && r.kind == ResultKind::Skipped
                    && r.detail.contains("already exists")
            }));
            app.chezmoi_update();
            assert_eq!(
                log(&f),
                "chezmoi source-path\nchezmoi source-path\nchezmoi update --exclude=scripts\n"
            );
        }

        #[test]
        fn invalid_reloaded_config_is_a_failure_and_keeps_previous_config() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(true);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let mut app = app(&f, false, Config::default());
            fs::write(f.config_dir.join("config.toml"), "wat = []\n").unwrap();
            app.reload_config();
            assert!(app.runner.failed);
            assert!(app.config.chezmoi_repo.is_empty());
        }

        #[test]
        fn dry_run_init_prints_commands_without_cloning() {
            let _lock = PATH_ENV_LOCK.lock().unwrap();
            let f = fixture(false);
            let _path = EnvVarGuard::set("PATH", f.bin.clone().into());
            let _xdg = EnvVarGuard::set("XDG_DATA_HOME", f.source.clone().into());
            let mut app = app(&f, true, Config::default());
            app.chezmoi_init(Some(REPO));
            assert!(!app.runner.failed);
            assert!(log(&f).is_empty(), "{}", log(&f));
            assert!(!f.source.exists());
            let dry: Vec<&str> = app
                .runner
                .results
                .iter()
                .filter(|r| r.kind == ResultKind::DryRun)
                .map(|r| r.label.as_str())
                .collect();
            assert_eq!(
                dry,
                ["brew install chezmoi", &format!("chezmoi init {REPO}")]
            );
        }
    }
}
