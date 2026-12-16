use crate::app::App;
use crate::config::home_dir;
use std::path::Path;

/// Sources SDKMAN's init script (`$1`) and runs `sdk` with the remaining
/// positional arguments. Paths and candidate names are passed as arguments,
/// never interpolated into the script. SDKMAN re-reads `~/.sdkman/etc/config`
/// on every `sdk` call, so an exported `sdkman_auto_answer=true` would be
/// overridden by the user's config; prompts are answered with `yes` instead.
const SDK_SCRIPT: &str = r#"source "$1" && shift && yes 2>/dev/null | sdk "$@""#;

/// Candidates that provide the `kotlin` executable warmed up after upgrading.
const KOTLIN_CANDIDATES: [&str; 2] = ["kotlin", "kotlintoolchain"];

/// Returns `(label, sdk arguments)` for the `sdk` step: SDKMAN self-update and
/// candidate-list refresh, then one install (missing) or upgrade (installed)
/// per configured candidate. `installed` reports whether a candidate exists.
fn sdk_invocations(
    candidates: &[String],
    installed: impl Fn(&str) -> bool,
) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = ["selfupdate", "update"]
        .into_iter()
        .map(|a| (format!("sdk {a}"), vec![a.to_owned()]))
        .collect();
    for candidate in candidates {
        let action = if installed(candidate) {
            "upgrade"
        } else {
            "install"
        };
        out.push((
            format!("sdk {action} {candidate}"),
            vec![action.to_owned(), candidate.clone()],
        ));
    }
    out
}

/// Full `bash` argv running `sdk <args>` after sourcing `init`.
fn bash_args(init: &Path, sdk_args: Vec<String>) -> Vec<String> {
    let mut args = vec![
        "-c".to_owned(),
        SDK_SCRIPT.to_owned(),
        "manul-sdk".to_owned(),
        init.display().to_string(),
    ];
    args.extend(sdk_args);
    args
}

fn wants_kotlin_warmup(candidates: &[String]) -> bool {
    candidates
        .iter()
        .any(|c| KOTLIN_CANDIDATES.contains(&c.as_str()))
}

impl App {
    /// Updates SDKMAN itself and only the configured `[sdkman].candidates`,
    /// each as its own command so one failure does not stop the others.
    pub(crate) fn sdk(&mut self) {
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.fail("sdk", e);
                return;
            }
        };
        let sdkman = home.join(".sdkman");
        let init = sdkman.join("bin/sdkman-init.sh");
        if !init.is_file() {
            self.runner.skip("sdk", "SDKMAN not installed");
            return;
        }
        let candidates = self.config.sdkman_candidates.clone();
        let candidates_dir = sdkman.join("candidates");
        // `sdk uninstall` of the last version leaves an empty candidate
        // directory behind; only `current` means a version is in use.
        let installed = |c: &str| candidates_dir.join(c).join("current").is_dir();
        for (label, args) in sdk_invocations(&candidates, installed) {
            self.runner.command(label, "bash", bash_args(&init, args));
        }
        if wants_kotlin_warmup(&candidates) {
            self.simple_if(
                "kotlin",
                "kotlin toolchain warm-up",
                "kotlin",
                &["--version"],
                "kotlin not on PATH",
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn invocations_touch_only_configured_candidates() {
        let got = sdk_invocations(&owned(&["java", "kotlin"]), |c| c == "java");
        let labels: Vec<_> = got.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(
            labels,
            [
                "sdk selfupdate",
                "sdk update",
                "sdk upgrade java",
                "sdk install kotlin"
            ]
        );
        assert_eq!(got[2].1, owned(&["upgrade", "java"]));
        assert_eq!(got[3].1, owned(&["install", "kotlin"]));
        assert!(
            !got.iter().any(|(_, a)| a == &owned(&["upgrade"])),
            "never upgrades all candidates"
        );
    }

    #[test]
    fn empty_candidates_only_update_sdkman() {
        let got = sdk_invocations(&[], |_| true);
        let labels: Vec<_> = got.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["sdk selfupdate", "sdk update"]);
    }

    #[test]
    fn bash_args_pass_values_as_positional_arguments() {
        let args = bash_args(
            Path::new("/home/o'neil/.sdkman/bin/sdkman-init.sh"),
            owned(&["upgrade", "java"]),
        );
        assert_eq!(args[0], "-c");
        assert_eq!(args[1], SDK_SCRIPT);
        assert!(!args[1].contains("java") && !args[1].contains("o'neil"));
        assert_eq!(
            &args[2..],
            owned(&[
                "manul-sdk",
                "/home/o'neil/.sdkman/bin/sdkman-init.sh",
                "upgrade",
                "java"
            ])
        );
    }

    #[test]
    fn kotlin_warmup_only_with_kotlin_candidate() {
        assert!(wants_kotlin_warmup(&owned(&["kotlintoolchain"])));
        assert!(wants_kotlin_warmup(&owned(&["java", "kotlin"])));
        assert!(!wants_kotlin_warmup(&owned(&["java"])));
        assert!(!wants_kotlin_warmup(&[]));
    }
}
