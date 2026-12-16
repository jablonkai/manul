//! The remote installers `manul init` stages and pins, and the `manul pins`
//! subcommand that prints their current SHA-256 checksums.
//!
//! [`INSTALLERS`] is the single source of truth: `init` installs from these
//! entries and `pin_sha256` accepts exactly their labels, so the documented
//! labels, the call sites and `manul pins` cannot drift apart.

use crate::app::download::{configured_pin, fetch_all, fetch_bytes, fetch_text, sha256_hex};
use crate::app::steps::flutter::{flutter_arch, flutter_platform, select_flutter_release};
use crate::config::Config;
use std::env;

/// Where an installer's pinned bytes come from.
pub(crate) enum Source {
    /// A shell script downloaded from the URL the function returns.
    Script(fn() -> String),
    /// The Flutter SDK archive, resolved from the official release manifest.
    FlutterArchive,
}

/// A remote installer whose download can be pinned with `label|sha256`.
pub(crate) struct RemoteInstaller {
    /// The `pin_sha256` label.
    pub(crate) pin: &'static str,
    /// Human-readable name used in step labels.
    pub(crate) name: &'static str,
    pub(crate) source: Source,
}

impl RemoteInstaller {
    /// The installer script URL; empty for [`Source::FlutterArchive`].
    pub(crate) fn url(&self) -> String {
        match self.source {
            Source::Script(url) => url(),
            Source::FlutterArchive => String::new(),
        }
    }
}

fn android_url() -> String {
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    format!("https://dl.google.com/android/cli/latest/{os}_{arch}/install.sh")
}

pub(crate) const ANDROID: RemoteInstaller = RemoteInstaller {
    pin: "android",
    name: "Android CLI",
    source: Source::Script(android_url),
};
pub(crate) const GEN_AI: RemoteInstaller = RemoteInstaller {
    pin: "gen-ai",
    name: "Picsart gen-ai CLI",
    source: Source::Script(|| "https://picsart.com/gen-ai-cli/install.sh".to_owned()),
};
pub(crate) const HOMEBREW: RemoteInstaller = RemoteInstaller {
    pin: "homebrew",
    name: "Homebrew",
    source: Source::Script(|| {
        "https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh".to_owned()
    }),
};
pub(crate) const SDKMAN: RemoteInstaller = RemoteInstaller {
    pin: "sdkman",
    name: "SDKMAN",
    source: Source::Script(|| "https://get.sdkman.io".to_owned()),
};
pub(crate) const RUSTUP: RemoteInstaller = RemoteInstaller {
    pin: "rustup",
    name: "Rust toolchain",
    source: Source::Script(|| "https://sh.rustup.rs".to_owned()),
};
pub(crate) const FLUTTER: RemoteInstaller = RemoteInstaller {
    pin: "flutter",
    name: "Flutter SDK",
    source: Source::FlutterArchive,
};

/// Every pinnable installer, in the order `manul pins` prints them.
pub(crate) const INSTALLERS: [RemoteInstaller; 6] =
    [ANDROID, GEN_AI, HOMEBREW, SDKMAN, RUSTUP, FLUTTER];

/// The labels `pin_sha256` accepts.
pub(crate) fn pin_labels() -> impl Iterator<Item = &'static str> {
    INSTALLERS.iter().map(|i| i.pin)
}

/// The current SHA-256 of what `installer` would download and verify.
fn current_sha256(installer: &RemoteInstaller, config: &Config) -> Result<String, String> {
    match installer.source {
        Source::Script(url) => {
            let what = format!("{} installer", installer.name);
            let bytes = fetch_bytes(&url(), &what, &[])?;
            Ok(sha256_hex(&bytes))
        }
        // The archive's manifest checksum is exactly what the installer
        // verifies, so the large archive itself need not be downloaded.
        Source::FlutterArchive => {
            let platform = flutter_platform(env::consts::OS)?;
            let manifest = fetch_text(&platform.manifest_url(), "Flutter release manifest", &[])?;
            select_flutter_release(
                &manifest,
                &config.flutter_version,
                flutter_arch(),
                platform.archive_ext,
            )
            .map(|release| release.sha256)
        }
    }
}

/// One `pin_sha256` array line for `label`, annotated against the configured
/// pin.
fn pin_line(label: &str, result: &Result<String, String>, configured: Option<&str>) -> String {
    match result {
        Ok(hash) => {
            let note = match configured {
                None => "  # not pinned yet".to_owned(),
                Some(old) if old.eq_ignore_ascii_case(hash) => String::new(),
                Some(old) => format!("  # CHANGED: config has {}", old.to_ascii_lowercase()),
            };
            format!("  \"{label}|{hash}\",{note}")
        }
        Err(e) => format!("  # {label}: {e}"),
    }
}

/// Handles `manul pins`: downloads every installer `init` can pin and prints
/// a ready-to-paste `pin_sha256` array, marking entries that are new or differ
/// from the current config. Fails (after printing the rest) when any download
/// fails.
pub(crate) fn pins_command(config: &Config, args: &[String]) -> Result<i32, String> {
    if !args.is_empty() {
        return Err("usage: manul pins".to_owned());
    }
    let mut failed = false;
    println!("pin_sha256 = [");
    let results = fetch_all(&INSTALLERS, |installer| current_sha256(installer, config));
    for (installer, result) in INSTALLERS.iter().zip(results) {
        if let Err(e) = &result {
            eprintln!("error: {}: {e}", installer.pin);
            failed = true;
        }
        let configured = configured_pin(&config.pin_sha256, installer.pin);
        println!("{}", pin_line(installer.pin, &result, configured));
    }
    println!("]");
    Ok(i32::from(failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_unique() {
        let labels: Vec<_> = pin_labels().collect();
        let mut sorted = labels.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), labels.len(), "{labels:?}");
    }

    #[test]
    fn script_urls_are_https() {
        for installer in &INSTALLERS {
            if let Source::Script(_) = installer.source {
                assert!(installer.url().starts_with("https://"), "{}", installer.pin);
            }
        }
    }

    #[test]
    fn pin_lines_mark_new_changed_and_failed_entries() {
        let new = "a".repeat(64);
        let old = "B".repeat(64);
        assert_eq!(
            pin_line("sdkman", &Ok(new.clone()), None),
            format!("  \"sdkman|{new}\",  # not pinned yet")
        );
        assert_eq!(
            pin_line("sdkman", &Ok(new.clone()), Some(&new.to_ascii_uppercase())),
            format!("  \"sdkman|{new}\",")
        );
        assert_eq!(
            pin_line("sdkman", &Ok(new.clone()), Some(&old)),
            format!(
                "  \"sdkman|{new}\",  # CHANGED: config has {}",
                old.to_ascii_lowercase()
            )
        );
        assert_eq!(
            pin_line("sdkman", &Err("boom".into()), Some(&old)),
            "  # sdkman: boom"
        );
    }
}
