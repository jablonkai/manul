use crate::app::App;
use crate::app::download::{
    CURL_ARGS, configured_pin, curl_shell_args, fetch_text, is_sha256_hex, verify_sha,
};
use crate::app::pins::{FLUTTER, RemoteInstaller};
use crate::app::steps::flutter::{
    FlutterRelease, flutter_arch, flutter_platform, select_flutter_release,
};
use std::ffi::OsString;
use std::{env, fs};

impl App {
    /// Installs one of the pinnable [`INSTALLERS`](crate::app::pins::INSTALLERS)
    /// scripts through [`Self::install_script_env`].
    pub(crate) fn install_remote(
        &mut self,
        installer: &RemoteInstaller,
        script_args: &[&str],
        envs: &[(&str, &str)],
    ) {
        self.install_script_env(
            installer.pin,
            installer.name,
            &installer.url(),
            script_args,
            envs,
        );
    }
    #[cfg(test)]
    pub(crate) fn install_script_args(
        &mut self,
        pin_label: &str,
        label: &str,
        url: &str,
        script_args: &[&str],
    ) {
        self.install_script_env(pin_label, label, url, script_args, &[]);
    }
    /// Downloads `url` to a temp file, reads it into memory once, checks the
    /// optional `pin_sha256` entry for `pin_label` against those bytes, then
    /// feeds the same bytes over stdin to `bash -n` and to `bash -s --` with
    /// `script_args` and the extra environment `envs`.
    pub(crate) fn install_script_env(
        &mut self,
        pin_label: &str,
        label: &str,
        url: &str,
        script_args: &[&str],
        envs: &[(&str, &str)],
    ) {
        let temp = match tempfile::NamedTempFile::new() {
            Ok(file) => file,
            Err(e) => {
                self.runner.fail(format!("install {label}"), e.to_string());
                return;
            }
        };
        let path = temp.path().to_owned();
        if !self.runner.command(
            format!("download {label} installer"),
            "curl",
            CURL_ARGS
                .iter()
                .copied()
                .chain([url, "-o", path.to_str().unwrap_or_default()]),
        ) || self.runner.dry_run
        {
            return;
        }
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.runner.fail(format!("install {label}"), e.to_string());
                return;
            }
        };
        if let Err(e) = verify_sha(pin_label, &bytes, &self.config.pin_sha256) {
            self.runner.fail(format!("install {label}"), e);
            return;
        }
        // The staged file is never reopened: the verified bytes themselves
        // are fed to `bash` over stdin for both the syntax check and the run,
        // so a same-user swap of the temp file cannot change what executes.
        drop(temp);
        if self.runner.command_stdin(
            format!("validate {label} installer"),
            "bash",
            ["-n"],
            &[],
            &bytes,
        ) {
            let args = ["-s", "--"].into_iter().chain(script_args.iter().copied());
            let envs: Vec<_> = envs
                .iter()
                .map(|(k, v)| (OsString::from(k), OsString::from(v)))
                .collect();
            if configured_pin(&self.config.pin_sha256, pin_label).is_none() {
                self.runner.note_unpinned_installer(label);
            }
            self.runner
                .command_stdin(format!("install {label}"), "bash", args, &envs, &bytes);
        }
    }
    pub(crate) fn install_flutter(&mut self) {
        self.install_flutter_for(env::consts::OS);
    }
    /// Does the real work of [`Self::install_flutter`], taking the target OS
    /// as a parameter instead of reading `env::consts::OS` directly so tests
    /// can drive the unsupported-platform gate without needing to compile for
    /// (or run on) an actually-unsupported OS.
    fn install_flutter_for(&mut self, os: &str) {
        const LABEL: &str = "install Flutter SDK";
        let platform = match flutter_platform(os) {
            Ok(platform) => platform,
            Err(e) => {
                self.runner.fail(LABEL, e);
                return;
            }
        };
        let flutter_dir = self.config.flutter_dir.clone();
        if flutter_dir.join("bin/flutter").is_file() {
            self.runner.skip(
                LABEL,
                format!("already installed at {}", flutter_dir.display()),
            );
            return;
        }
        // Config validation rejects a relative `flutter_dir` or one without a
        // parent; never fall back to the current directory.
        let Some(parent) = flutter_dir.parent().filter(|_| flutter_dir.is_absolute()) else {
            self.runner.fail(
                LABEL,
                format!("flutter_dir {} must be absolute", flutter_dir.display()),
            );
            return;
        };
        let arch = flutter_arch();
        let pin = configured_pin(&self.config.pin_sha256, FLUTTER.pin).unwrap_or("");
        if !pin.is_empty() && !is_sha256_hex(pin) {
            self.runner
                .fail(LABEL, "flutter pin must be a 64-character SHA-256");
            return;
        }
        let archive_name = platform.archive_name();
        // The archive always unpacks to a `flutter/` directory, so extract it
        // into a staging directory beside `flutter_dir` (same filesystem) and
        // rename that into place: the SDK ends up exactly at `flutter_dir`
        // whatever its basename. An existing empty `flutter_dir` is replaced;
        // a non-empty one is never overwritten.
        let extract_cmd = platform.extract_command(&format!("$tmp/{archive_name}"), "$stage");
        let script = format!(
            r#"set -e
stage=
tmp=$(mktemp -d)
trap 'rm -rf "$tmp" ${{stage:+"$stage"}}' EXIT
test -n "$MANUL_URL" -a -n "$MANUL_EXPECTED" -a -n "$MANUL_FLUTTER_DIR"
curl {curl_args} "$MANUL_URL" -o "$tmp/{archive_name}"
actual=$({checksum_tool} "$tmp/{archive_name}" | cut -d' ' -f1)
test "$actual" = "$MANUL_EXPECTED"
test -z "$MANUL_PIN" || test "$actual" = "$MANUL_PIN"
mkdir -p "$MANUL_PARENT"
stage=$(mktemp -d "$MANUL_PARENT/.manul-flutter.XXXXXX")
{extract_cmd}
test -d "$stage/flutter"
if [ -e "$MANUL_FLUTTER_DIR" ] || [ -L "$MANUL_FLUTTER_DIR" ]; then
  rmdir "$MANUL_FLUTTER_DIR" || {{ echo "manul: $MANUL_FLUTTER_DIR already exists and is not empty" >&2; exit 1; }}
fi
mv "$stage/flutter" "$MANUL_FLUTTER_DIR"
"#,
            archive_name = archive_name,
            curl_args = curl_shell_args(),
            checksum_tool = platform.checksum_tool,
            extract_cmd = extract_cmd,
        );
        let manifest_url = platform.manifest_url();
        // Resolve the archive before anything is downloaded or extracted: an
        // unknown version or an incompatible platform/arch fails here. A
        // dry run never touches the network, so it only shows the command.
        let release = if self.runner.dry_run {
            FlutterRelease::default()
        } else {
            let selected =
                fetch_text(&manifest_url, "Flutter release manifest", &[]).and_then(|manifest| {
                    select_flutter_release(
                        &manifest,
                        &self.config.flutter_version,
                        arch,
                        platform.archive_ext,
                    )
                });
            match selected {
                Ok(release) => release,
                Err(e) => {
                    self.runner.fail(LABEL, e);
                    return;
                }
            }
        };
        let label = if self.config.flutter_version.is_empty() {
            LABEL.to_owned()
        } else {
            format!("{LABEL} {}", self.config.flutter_version)
        };
        self.runner.command_env(
            label,
            "bash",
            ["-c", script.as_str()],
            &[
                (OsString::from("MANUL_URL"), OsString::from(release.url)),
                (
                    OsString::from("MANUL_EXPECTED"),
                    OsString::from(release.sha256),
                ),
                (
                    OsString::from("MANUL_PIN"),
                    OsString::from(pin.to_ascii_lowercase()),
                ),
                (
                    OsString::from("MANUL_PARENT"),
                    parent.as_os_str().to_owned(),
                ),
                (
                    OsString::from("MANUL_FLUTTER_DIR"),
                    flutter_dir.as_os_str().to_owned(),
                ),
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::runner::{ResultKind, Runner};
    use sha2::{Digest, Sha256};
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    // GitHub issue #121: end-to-end coverage for every gate in the remote
    // installer trust boundary (`install_script_args` / `install_flutter_for`
    // in this file), so a download or verification failure can never fall
    // through to script execution. Each test drives the real `App` methods
    // with fake `curl`/`shasum`/`unzip` executables shadowing `$PATH` — no real
    // network access, no dependency on any tool actually being installed.
    #[cfg(unix)]
    mod installer_trust_boundary {
        use super::*;
        use crate::app::test_support::{EnvVarGuard, prepend_to_path};
        // $PATH and the MANUL_TEST_* control variables the fakes below read
        // are process-wide, so tests here share `crate::app::test_support::PATH_ENV_LOCK` with
        // every other PATH-mutating test in `app` (not a private lock of
        // their own), or they could clobber each other's environment while
        // running concurrently on different threads.

        fn make_fake_executable(path: &Path, contents: &str) {
            fs::write(path, contents).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        /// Fake `curl`. Recognizes the two Flutter-manifest URL shapes used
        /// by [`App::install_flutter_for`]'s generated script (the
        /// release manifest, answered with a fixture listing 3.2.0 (current
        /// stable) and 3.1.0 for both arches with `MANUL_TEST_EXPECTED_SHA`
        /// as checksum, and archive downloads naming `fake-flutter-archive`) and answers those deterministically;
        /// every other invocation is a generic `install_script_args` download,
        /// controlled by `MANUL_TEST_CURL_MODE`/`MANUL_TEST_CURL_BODY`.
        const FAKE_CURL: &str = r#"#!/bin/sh
[ -n "$MANUL_TEST_CURL_LOG" ] && echo "$*" >> "$MANUL_TEST_CURL_LOG"
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then out="$a"; fi
  prev="$a"
done
case "$*" in
  *"releases_"*".json"*)
    sha="${MANUL_TEST_EXPECTED_SHA:-}"
    printf '{"base_url":"https://example.invalid","current_release":{"stable":"h2"},"releases":['
    printf '{"hash":"h2","version":"3.2.0","dart_sdk_arch":"x64","archive":"stable/macos/fake-flutter-archive_x64_3.2.0.zip","sha256":"%s"},' "$sha"
    printf '{"hash":"h2","version":"3.2.0","dart_sdk_arch":"arm64","archive":"stable/macos/fake-flutter-archive_arm64_3.2.0.zip","sha256":"%s"},' "$sha"
    printf '{"hash":"h1","version":"3.1.0","dart_sdk_arch":"x64","archive":"stable/macos/fake-flutter-archive_x64_3.1.0.zip","sha256":"%s"},' "$sha"
    printf '{"hash":"h1","version":"3.1.0","dart_sdk_arch":"arm64","archive":"stable/macos/fake-flutter-archive_arm64_3.1.0.zip","sha256":"%s"}' "$sha"
    printf ']}'
    exit 0
    ;;
  *"fake-flutter-archive"*)
    if [ -n "$out" ]; then
      printf 'archive-bytes' > "$out"
    fi
    exit 0
    ;;
  *)
    mode="${MANUL_TEST_CURL_MODE:-ok}"
    case "$mode" in
      fail)
        exit 7
        ;;
      delete-output)
        [ -n "$out" ] && rm -f "$out"
        exit 0
        ;;
      *)
        if [ -n "$out" ]; then
          printf '%s' "$MANUL_TEST_CURL_BODY" > "$out"
        else
          printf '%s' "$MANUL_TEST_CURL_BODY"
        fi
        exit 0
        ;;
    esac
    ;;
esac
"#;

        /// Fake `unzip`. Invoked as `unzip -q <archive> -d <dest>`; creates
        /// `<dest>/flutter/bin/flutter` so a successful install is observable.
        const FAKE_UNZIP: &str = r#"#!/bin/sh
mkdir -p "$4/flutter/bin" && touch "$4/flutter/bin/flutter"
"#;

        /// Fake `shasum`. Ignores the file it's pointed at and reports
        /// `MANUL_TEST_ACTUAL_SHA` in the same `<hash>  <file>` shape real
        /// `shasum`/`sha256sum` use, so the checksum-mismatch and pin-mismatch
        /// tests don't need a real archive whose digest is precomputed.
        const FAKE_SHASUM: &str = r#"#!/bin/sh
echo "${MANUL_TEST_ACTUAL_SHA:-0000000000000000000000000000000000000000000000000000000000000000}  fakefile"
"#;

        /// Prepends `bin` to `$PATH` and sets `envs`, runs `f`, then restores
        /// every touched variable to its exact previous value — all under
        /// [`crate::app::test_support::PATH_ENV_LOCK`] so concurrent PATH-mutating tests
        /// anywhere in `app` never observe each other's environment.
        fn with_installer_env<R>(bin: &Path, envs: &[(&str, &str)], f: impl FnOnce() -> R) -> R {
            let _lock = crate::app::test_support::lock_path_env();
            // Guards restore every variable on drop, including while
            // unwinding from a panicking assertion inside `f`.
            let _path = EnvVarGuard::set("PATH", prepend_to_path(bin));
            let _envs: Vec<EnvVarGuard> = envs
                .iter()
                .map(|(k, v)| EnvVarGuard::set(k, (*v).into()))
                .collect();
            f()
        }

        fn new_app(config: Config) -> App {
            App {
                config,
                runner: Runner::new(false),
                brew_checked: false,
                self_updated: false,
                xcode_done: false,
                chezmoi_done: false,
                global_skill_issues_reported: false,
                brew_outdated: None,
                brew_extras: Default::default(),
                remote_skill_trees: Default::default(),
            }
        }

        #[test]
        fn download_failure_prevents_verification_and_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut app = new_app(Config::default());

            with_installer_env(&bin, &[("MANUL_TEST_CURL_MODE", "fail")], || {
                app.install_script_args(
                    "testpin",
                    "Test Tool",
                    "https://example.invalid/install.sh",
                    &[],
                );
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
        }

        #[test]
        fn file_read_failure_prevents_verification_and_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut app = new_app(Config::default());

            with_installer_env(&bin, &[("MANUL_TEST_CURL_MODE", "delete-output")], || {
                app.install_script_args(
                    "testpin",
                    "Test Tool",
                    "https://example.invalid/install.sh",
                    &[],
                );
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 2);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
            assert_eq!(app.runner.results[1].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[1].label, "install Test Tool");
            assert!(
                app.runner.results[1]
                    .detail
                    .to_lowercase()
                    .contains("no such file"),
                "expected an io read error, got: {}",
                app.runner.results[1].detail
            );
        }

        #[test]
        fn checksum_mismatch_prevents_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut config = Config::default();
            let wrong_hash = "0".repeat(64);
            config.pin_sha256 = vec![format!("testpin|{wrong_hash}")];
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", "#!/bin/sh\necho ran\n"),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 2);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[1].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[1].label, "install Test Tool");
            assert!(
                app.runner.results[1].detail.contains("checksum mismatch"),
                "expected a checksum mismatch error, got: {}",
                app.runner.results[1].detail
            );
        }

        #[test]
        fn syntax_check_failure_prevents_execution() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut app = new_app(Config::default());

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    // Deliberately invalid syntax: an unterminated `if`.
                    ("MANUL_TEST_CURL_BODY", "#!/bin/sh\nif true\n"),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 2);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
            assert_eq!(app.runner.results[1].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[1].label, "validate Test Tool installer");
            assert_eq!(
                app.runner.unpinned_note(),
                None,
                "an installer that never ran is not reported"
            );
        }

        #[test]
        fn successful_validated_execution_runs_the_installer() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let sentinel = dir.path().join("ran.marker");
            let body = format!("#!/bin/sh\ntouch '{}'\n", sentinel.display());
            let hash = format!("{:x}", Sha256::digest(body.as_bytes()));
            let config = Config {
                pin_sha256: vec![format!("testpin|{hash}")],
                ..Config::default()
            };
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", &body),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(!app.runner.failed);
            assert_eq!(app.runner.results.len(), 3);
            assert_eq!(app.runner.results[0].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[0].label, "download Test Tool installer");
            assert_eq!(app.runner.results[1].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[1].label, "validate Test Tool installer");
            assert_eq!(app.runner.results[2].kind, ResultKind::Ok);
            assert_eq!(app.runner.results[2].label, "install Test Tool");
            assert!(
                sentinel.is_file(),
                "the validated installer must actually have run"
            );
            assert_eq!(app.runner.unpinned_note(), None, "a pinned installer");
        }

        #[test]
        fn unpinned_installer_that_ran_is_noted_for_the_summary() {
            // GitHub issue #354: an installer without a pin still runs, but
            // the summary says so and points at `manul pins`.
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let mut app = new_app(Config::default());

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", "#!/bin/sh\nexit 0\n"),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(!app.runner.failed);
            assert_eq!(app.runner.results.len(), 3);
            let note = app.runner.unpinned_note().expect("unpinned note");
            assert!(note.contains("Test Tool"), "{note}");
            assert!(note.contains("manul pins"), "{note}");
        }

        #[test]
        fn installer_environment_reaches_the_validated_script() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let sentinel = dir.path().join("env.marker");
            let body = format!(
                "#!/bin/sh\nprintf '%s' \"$NONINTERACTIVE\" > '{}'\n",
                sentinel.display()
            );
            let mut app = new_app(Config::default());

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", &body),
                ],
                || {
                    app.install_script_env(
                        "homebrew",
                        "Homebrew",
                        "https://example.invalid/install.sh",
                        &[],
                        &[("NONINTERACTIVE", "1")],
                    );
                },
            );

            assert!(!app.runner.failed);
            assert_eq!(app.runner.results.len(), 3);
            assert_eq!(app.runner.results[1].label, "validate Homebrew installer");
            assert_eq!(fs::read_to_string(&sentinel).unwrap(), "1");
        }

        #[test]
        fn verified_bytes_run_over_stdin_with_option_like_arguments() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let sentinel = dir.path().join("args.marker");
            // A script fed over stdin sees no file path in `$0`'s place and
            // receives `-y`/`--flag` as positional arguments, not bash options.
            let body = format!(
                "#!/bin/sh\nprintf '%s|%s|%s' \"$#\" \"$1\" \"$2\" > '{}'\n",
                sentinel.display()
            );
            let mut app = new_app(Config::default());

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", &body),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &["-y", "--flag"],
                    );
                },
            );

            assert!(!app.runner.failed);
            assert_eq!(app.runner.results.len(), 3);
            assert_eq!(fs::read_to_string(&sentinel).unwrap(), "2|-y|--flag");
        }

        #[test]
        fn installer_exiting_before_reading_all_input_still_succeeds() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            // Larger than a pipe buffer (64 KiB) after an early `exit 0`, so the
            // writer hits a broken pipe once bash stops reading, yet below
            // Linux's 128 KiB limit on one environment string.
            let body = format!("#!/bin/sh\nexit 0\n{}", "# padding\n".repeat(10_000));
            let mut app = new_app(Config::default());

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", &body),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );

            assert!(!app.runner.failed);
            assert_eq!(app.runner.results.len(), 3);
            assert_eq!(app.runner.results[2].kind, ResultKind::Ok);
        }

        fn flutter_config(dir: &Path) -> (Config, PathBuf) {
            let mut config = Config::default();
            let flutter_root = dir.join("flutter-root");
            config.flutter_dir = flutter_root.join("flutter");
            config.pin_sha256 = Vec::new();
            (config, flutter_root)
        }

        #[test]
        fn flutter_platform_selection_failure_prevents_any_download() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let (config, flutter_root) = flutter_config(dir.path());
            let mut app = new_app(config);

            with_installer_env(&bin, &[], || {
                app.install_flutter_for("windows");
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert!(
                app.runner.results[0]
                    .detail
                    .contains("unsupported platform"),
                "unexpected detail: {}",
                app.runner.results[0].detail
            );
            assert!(
                !flutter_root.exists(),
                "an unsupported platform must never create the install directory"
            );
        }

        #[test]
        fn flutter_malformed_checksum_pin_prevents_any_download() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.pin_sha256 = vec!["flutter|not-a-valid-pin".to_string()];
            let mut app = new_app(config);

            with_installer_env(&bin, &[], || {
                app.install_flutter_for("macos");
            });

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert_eq!(
                app.runner.results[0].detail,
                "flutter pin must be a 64-character SHA-256"
            );
            assert!(
                !flutter_root.exists(),
                "a malformed pin must never create the install directory"
            );
        }

        #[test]
        fn flutter_manifest_checksum_mismatch_prevents_extraction() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            let (config, flutter_root) = flutter_config(dir.path());
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &"a".repeat(64)),
                    ("MANUL_TEST_ACTUAL_SHA", &"b".repeat(64)),
                ],
                || {
                    app.install_flutter_for("macos");
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert!(
                !flutter_root.exists(),
                "a manifest checksum mismatch must never extract the archive"
            );
        }

        #[test]
        fn flutter_user_pin_mismatch_prevents_extraction() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            let (mut config, flutter_root) = flutter_config(dir.path());
            let matching_sha = "c".repeat(64);
            let mismatched_pin = "d".repeat(64);
            config.pin_sha256 = vec![format!("flutter|{mismatched_pin}")];
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &matching_sha),
                    ("MANUL_TEST_ACTUAL_SHA", &matching_sha),
                ],
                || {
                    app.install_flutter_for("macos");
                },
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Failed);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert!(
                !flutter_root.exists(),
                "a pin mismatch must never extract the archive, even once the manifest checksum matches"
            );
        }

        fn curl_log(path: &Path) -> String {
            fs::read_to_string(path).unwrap_or_default()
        }

        #[test]
        fn flutter_unknown_version_fails_before_download() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            let log = dir.path().join("curl.log");
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.flutter_version = "9.9.9".into();
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &"a".repeat(64)),
                    ("MANUL_TEST_CURL_LOG", log.to_str().unwrap()),
                ],
                || app.install_flutter_for("macos"),
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK");
            assert_eq!(
                app.runner.results[0].detail,
                "Flutter version 9.9.9 not found in the release manifest"
            );
            let log = curl_log(&log);
            assert!(log.contains("releases_macos.json"), "{log}");
            assert!(!log.contains("fake-flutter-archive"), "{log}");
            assert!(!flutter_root.exists());
        }

        #[test]
        fn flutter_platform_mismatch_fails_before_download() {
            // The fixture manifest only lists .zip archives, so a Linux
            // install (which needs .tar.xz) has no compatible archive.
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            let log = dir.path().join("curl.log");
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.flutter_version = "3.1.0".into();
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &"a".repeat(64)),
                    ("MANUL_TEST_CURL_LOG", log.to_str().unwrap()),
                ],
                || app.install_flutter_for("linux"),
            );

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert!(
                app.runner.results[0].detail.contains("has no"),
                "{}",
                app.runner.results[0].detail
            );
            assert!(!curl_log(&log).contains("fake-flutter-archive"));
            assert!(!flutter_root.exists());
        }

        #[test]
        fn flutter_exact_version_downloads_verifies_and_extracts_that_archive() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            make_fake_executable(&bin.join("unzip"), FAKE_UNZIP);
            let log = dir.path().join("curl.log");
            let sha = "e".repeat(64);
            let (mut config, flutter_root) = flutter_config(dir.path());
            config.flutter_version = "3.1.0".into();
            config.pin_sha256 = vec![format!("flutter|{sha}")];
            let mut app = new_app(config);

            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &sha),
                    ("MANUL_TEST_ACTUAL_SHA", &sha),
                    ("MANUL_TEST_CURL_LOG", log.to_str().unwrap()),
                ],
                || app.install_flutter_for("macos"),
            );

            assert!(!app.runner.failed, "{:?}", app.runner.results);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].label, "install Flutter SDK 3.1.0");
            let log = curl_log(&log);
            assert!(log.contains("_3.1.0.zip"), "{log}");
            assert!(!log.contains("_3.2.0.zip"), "{log}");
            assert!(flutter_root.join("flutter/bin/flutter").is_file());
        }

        /// Runs the macOS Flutter pipeline with the real `shasum` (the fake
        /// one ignores its input) against the fixture archive the fake `curl`
        /// writes, whose digest is computed here. Skipped where `shasum` is
        /// unavailable.
        #[test]
        fn flutter_checksum_uses_the_real_digest_of_the_downloaded_archive() {
            // Concurrent tests replace PATH under this lock, so an unlocked read
            // could see a fake one. Released before `with_installer_env`, which
            // takes the same non-reentrant lock.
            let has_shasum = {
                let _lock = crate::app::test_support::lock_path_env();
                env::var_os("PATH")
                    .is_some_and(|p| env::split_paths(&p).any(|d| d.join("shasum").is_file()))
            };
            if !has_shasum {
                eprintln!("skipping: shasum not on PATH");
                return;
            }
            let digest = format!("{:x}", Sha256::digest(b"archive-bytes"));
            let wrong = format!("{:x}", Sha256::digest(b"other-bytes"));
            for (manifest_sha, should_install) in [(&digest, true), (&wrong, false)] {
                let dir = tempfile::tempdir().unwrap();
                let bin = dir.path().join("bin");
                fs::create_dir_all(&bin).unwrap();
                make_fake_executable(&bin.join("curl"), FAKE_CURL);
                make_fake_executable(&bin.join("unzip"), FAKE_UNZIP);
                let (config, flutter_root) = flutter_config(dir.path());
                let mut app = new_app(config);

                with_installer_env(&bin, &[("MANUL_TEST_EXPECTED_SHA", manifest_sha)], || {
                    app.install_flutter_for("macos")
                });

                assert_eq!(
                    app.runner.failed, !should_install,
                    "{:?}",
                    app.runner.results
                );
                assert_eq!(
                    flutter_root.join("flutter/bin/flutter").is_file(),
                    should_install
                );
            }
        }

        fn install_flutter_at(dir: &Path, flutter_dir: PathBuf) -> (App, String) {
            let bin = dir.join("bin");
            fs::create_dir_all(&bin).unwrap();
            make_fake_executable(&bin.join("curl"), FAKE_CURL);
            make_fake_executable(&bin.join("shasum"), FAKE_SHASUM);
            make_fake_executable(&bin.join("unzip"), FAKE_UNZIP);
            let log = dir.join("curl.log");
            let sha = "e".repeat(64);
            let (mut config, _) = flutter_config(dir);
            config.flutter_dir = flutter_dir;
            let mut app = new_app(config);
            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_EXPECTED_SHA", &sha),
                    ("MANUL_TEST_ACTUAL_SHA", &sha),
                    ("MANUL_TEST_CURL_LOG", log.to_str().unwrap()),
                ],
                || app.install_flutter_for("macos"),
            );
            (app, curl_log(&log))
        }

        #[test]
        fn flutter_installs_exactly_at_flutter_dir_whatever_its_basename() {
            let dir = tempfile::tempdir().unwrap();
            let sdk = dir.path().join("sdk");
            let target = sdk.join("flutter-sdk");
            let (app, _) = install_flutter_at(dir.path(), target.clone());

            assert!(!app.runner.failed, "{:?}", app.runner.results);
            assert!(target.join("bin/flutter").is_file());
            assert_eq!(dir_names(&sdk), ["flutter-sdk"], "no stray staging dirs");
        }

        #[test]
        fn flutter_replaces_an_empty_flutter_dir() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("sdk/my-flutter");
            fs::create_dir_all(&target).unwrap();
            let (app, _) = install_flutter_at(dir.path(), target.clone());

            assert!(!app.runner.failed, "{:?}", app.runner.results);
            assert!(target.join("bin/flutter").is_file());
        }

        #[test]
        fn flutter_never_overwrites_a_non_empty_flutter_dir() {
            let dir = tempfile::tempdir().unwrap();
            let sdk = dir.path().join("sdk");
            let target = sdk.join("flutter");
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join("keep.txt"), "user data").unwrap();
            let (app, _) = install_flutter_at(dir.path(), target.clone());

            assert!(app.runner.failed);
            assert_eq!(
                fs::read_to_string(target.join("keep.txt")).unwrap(),
                "user data"
            );
            assert!(!target.join("bin").exists());
            assert_eq!(dir_names(&sdk), ["flutter"], "no stray staging dirs");
        }

        #[test]
        fn flutter_already_at_flutter_dir_is_not_downloaded_again() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("sdk/flutter-sdk");
            fs::create_dir_all(target.join("bin")).unwrap();
            fs::write(target.join("bin/flutter"), "").unwrap();
            let (app, log) = install_flutter_at(dir.path(), target);

            assert!(!app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert_eq!(app.runner.results[0].kind, ResultKind::Skipped);
            assert!(log.is_empty(), "{log}");
        }

        #[test]
        fn flutter_relative_dir_fails_without_touching_the_cwd() {
            let dir = tempfile::tempdir().unwrap();
            let (app, log) = install_flutter_at(dir.path(), PathBuf::from("flutter"));

            assert!(app.runner.failed);
            assert_eq!(app.runner.results.len(), 1);
            assert!(log.is_empty(), "{log}");
        }

        #[test]
        fn every_download_forces_https_on_redirects() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("sdk/flutter");
            let (app, log) = install_flutter_at(dir.path(), target);
            assert!(!app.runner.failed, "{:?}", app.runner.results);

            let bin = dir.path().join("bin");
            let mut app = new_app(Config::default());
            with_installer_env(
                &bin,
                &[
                    ("MANUL_TEST_CURL_MODE", "ok"),
                    ("MANUL_TEST_CURL_BODY", "#!/bin/sh\n"),
                    (
                        "MANUL_TEST_CURL_LOG",
                        dir.path().join("curl2.log").to_str().unwrap(),
                    ),
                ],
                || {
                    app.install_script_args(
                        "testpin",
                        "Test Tool",
                        "https://example.invalid/install.sh",
                        &[],
                    );
                },
            );
            assert!(!app.runner.failed, "{:?}", app.runner.results);
            let log = format!("{log}{}", curl_log(&dir.path().join("curl2.log")));
            let lines: Vec<_> = log.lines().collect();
            // Manifest (fetch_text), archive (Flutter script), installer.
            assert!(lines.len() >= 3, "{log}");
            for line in lines {
                assert!(
                    line.starts_with("-q -fsSL --proto =https --proto-redir =https --tlsv1.2 "),
                    "{line}"
                );
            }
        }

        fn dir_names(dir: &Path) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }
}
