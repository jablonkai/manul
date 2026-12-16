use crate::app::App;
use crate::app::download::is_sha256_hex;
use crate::runner::have;

/// The archive `manul init` downloads, resolved from the release manifest.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct FlutterRelease {
    pub(crate) url: String,
    pub(crate) sha256: String,
}

/// Selects the Flutter SDK archive from an official release manifest.
///
/// An empty `version` selects the manifest's current stable release;
/// otherwise the release whose `version` matches exactly. The archive must be
/// built for `arch` (a missing `dart_sdk_arch` means x64, as in old
/// manifests) and have the platform's `archive_ext`. The manifest SHA-256 is
/// required and normalized to lowercase so it can be compared with
/// `shasum`/`sha256sum` output.
pub(crate) fn select_flutter_release(
    manifest: &str,
    version: &str,
    arch: &str,
    archive_ext: &str,
) -> Result<FlutterRelease, String> {
    let value: serde_json::Value = serde_json::from_str(manifest)
        .map_err(|e| format!("invalid Flutter release manifest: {e}"))?;
    let base_url = value
        .get("base_url")
        .and_then(serde_json::Value::as_str)
        .filter(|u| u.starts_with("https://"))
        .ok_or("Flutter release manifest has no https base_url")?;
    let releases = value
        .get("releases")
        .and_then(serde_json::Value::as_array)
        .ok_or("Flutter release manifest has no releases")?;
    fn field<'a>(r: &'a serde_json::Value, k: &str) -> Option<&'a str> {
        r.get(k).and_then(serde_json::Value::as_str)
    }
    let (wanted, candidates): (String, Vec<&serde_json::Value>) = if version.is_empty() {
        let hash = value
            .pointer("/current_release/stable")
            .and_then(serde_json::Value::as_str)
            .ok_or("Flutter release manifest has no current stable release")?;
        (
            "latest stable Flutter release".to_owned(),
            releases
                .iter()
                // A beta promoted unchanged to stable is listed under both
                // channels with the same hash.
                .filter(|r| {
                    field(r, "hash") == Some(hash)
                        && field(r, "channel").is_none_or(|c| c == "stable")
                })
                .collect(),
        )
    } else {
        let matches: Vec<_> = releases
            .iter()
            .filter(|r| field(r, "version") == Some(version))
            .collect();
        if matches.is_empty() {
            return Err(format!(
                "Flutter version {version} not found in the release manifest"
            ));
        }
        (format!("Flutter version {version}"), matches)
    };
    let suffix = format!(".{archive_ext}");
    let release = candidates
        .into_iter()
        .find(|r| {
            field(r, "dart_sdk_arch").unwrap_or("x64") == arch
                && field(r, "archive").is_some_and(|a| a.ends_with(&suffix))
        })
        .ok_or_else(|| format!("{wanted} has no {arch} {archive_ext} archive"))?;
    let archive = field(release, "archive").unwrap_or_default();
    if archive.starts_with('/') || archive.split('/').any(|part| part == "..") {
        return Err(format!("{wanted} has an unsafe archive path"));
    }
    let sha256 = field(release, "sha256")
        .filter(|h| is_sha256_hex(h))
        .ok_or_else(|| format!("{wanted} has no valid SHA-256 in the manifest"))?;
    Ok(FlutterRelease {
        url: format!("{}/{archive}", base_url.trim_end_matches('/')),
        sha256: sha256.to_ascii_lowercase(),
    })
}

/// Official Flutter release manifest/archive selection for the current OS.
///
/// Kept pure and independent of `cfg!(target_os = ..)` so the decision can be
/// unit-tested for every supported (and unsupported) platform without a
/// network call; the caller supplies `std::env::consts::OS` at runtime.
pub(crate) struct FlutterPlatform {
    pub(crate) manifest_os: &'static str,
    pub(crate) archive_ext: &'static str,
    pub(crate) checksum_tool: &'static str,
}

impl FlutterPlatform {
    pub(crate) fn archive_name(&self) -> String {
        format!("flutter.{}", self.archive_ext)
    }
    pub(crate) fn manifest_url(&self) -> String {
        format!(
            "https://storage.googleapis.com/flutter_infra_release/releases/releases_{}.json",
            self.manifest_os
        )
    }
    pub(crate) fn extract_command(&self, archive_path: &str, dest_dir: &str) -> String {
        match self.archive_ext {
            "zip" => format!("unzip -q \"{archive_path}\" -d \"{dest_dir}\""),
            _ => format!("tar -xJf \"{archive_path}\" -C \"{dest_dir}\""),
        }
    }
}

/// Human-readable label for the `flutter` step command, e.g.
/// `flutter upgrade` or `flutter upgrade --force`.
fn flutter_upgrade_label(args: &[&str]) -> String {
    std::iter::once("flutter")
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Arguments for `flutter channel <channel>`; the channel is one argument.
fn flutter_channel_args(channel: &str) -> [&str; 2] {
    ["channel", channel]
}

/// The `dart_sdk_arch` of the Flutter SDK archive for this CPU.
pub(crate) fn flutter_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

pub(crate) fn flutter_platform(os: &str) -> Result<FlutterPlatform, String> {
    match os {
        "macos" => Ok(FlutterPlatform {
            manifest_os: "macos",
            archive_ext: "zip",
            checksum_tool: "shasum -a 256",
        }),
        "linux" => Ok(FlutterPlatform {
            manifest_os: "linux",
            archive_ext: "tar.xz",
            checksum_tool: "sha256sum",
        }),
        other => Err(format!(
            "unsupported platform for Flutter SDK install: {other}"
        )),
    }
}

impl App {
    /// Optionally selects the configured Flutter channel, then upgrades.
    /// A failed channel selection records the failure and skips the upgrade.
    pub(crate) fn flutter(&mut self) {
        let args = self.config.flutter_upgrade_mode.upgrade_args();
        let label = flutter_upgrade_label(args);
        if !have("flutter") {
            self.runner.skip(label, "not installed");
            return;
        }
        let channel = self.config.flutter_channel.clone();
        if !channel.is_empty() {
            let channel_args = flutter_channel_args(&channel);
            let channel_label = flutter_upgrade_label(&channel_args);
            if !self.runner.command(channel_label, "flutter", channel_args) {
                self.runner.skip(label, "flutter channel selection failed");
                return;
            }
        }
        self.runner.command(label, "flutter", args);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FlutterUpgradeMode;

    #[test]
    fn flutter_upgrade_command_follows_mode() {
        assert_eq!(
            flutter_upgrade_label(FlutterUpgradeMode::Safe.upgrade_args()),
            "flutter upgrade"
        );
        assert_eq!(
            flutter_upgrade_label(FlutterUpgradeMode::Force.upgrade_args()),
            "flutter upgrade --force"
        );
    }

    #[test]
    fn flutter_channel_command_passes_single_argument() {
        let args = flutter_channel_args("beta");
        assert_eq!(args, ["channel", "beta"]);
        assert_eq!(flutter_upgrade_label(&args), "flutter channel beta");
    }

    #[test]
    fn flutter_platform_selects_macos_manifest_and_zip() {
        let platform = flutter_platform("macos").unwrap();
        assert_eq!(platform.manifest_os, "macos");
        assert_eq!(platform.archive_ext, "zip");
        assert_eq!(platform.archive_name(), "flutter.zip");
        assert_eq!(
            platform.extract_command("$tmp/flutter.zip", "$MANUL_PARENT"),
            "unzip -q \"$tmp/flutter.zip\" -d \"$MANUL_PARENT\""
        );
    }

    #[test]
    fn flutter_platform_selects_linux_manifest_and_tar_xz() {
        let platform = flutter_platform("linux").unwrap();
        assert_eq!(platform.manifest_os, "linux");
        assert_eq!(platform.archive_ext, "tar.xz");
        assert_eq!(platform.archive_name(), "flutter.tar.xz");
        assert_eq!(
            platform.extract_command("$tmp/flutter.tar.xz", "$MANUL_PARENT"),
            "tar -xJf \"$tmp/flutter.tar.xz\" -C \"$MANUL_PARENT\""
        );
    }

    const FLUTTER_MANIFEST: &str = r#"{
        "base_url": "https://storage.googleapis.com/flutter_infra_release/releases/",
        "current_release": {"beta": "b1", "stable": "s2"},
        "releases": [
            {"hash": "b1", "channel": "beta", "version": "3.27.0-0.1.pre", "dart_sdk_arch": "arm64",
             "archive": "beta/macos/flutter_macos_arm64_3.27.0-0.1.pre-beta.zip",
             "sha256": "1111111111111111111111111111111111111111111111111111111111111111"},
            {"hash": "s2", "channel": "stable", "version": "3.24.3", "dart_sdk_arch": "x64",
             "archive": "stable/macos/flutter_macos_3.24.3-stable.zip",
             "sha256": "2222222222222222222222222222222222222222222222222222222222222222"},
            {"hash": "s2", "channel": "stable", "version": "3.24.3", "dart_sdk_arch": "arm64",
             "archive": "stable/macos/flutter_macos_arm64_3.24.3-stable.zip",
             "sha256": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"},
            {"hash": "s1", "channel": "stable", "version": "3.22.0", "dart_sdk_arch": "arm64",
             "archive": "stable/macos/flutter_macos_arm64_3.22.0-stable.zip",
             "sha256": "3333333333333333333333333333333333333333333333333333333333333333"},
            {"hash": "s1", "channel": "stable", "version": "3.22.0", "dart_sdk_arch": "x64",
             "archive": "stable/macos/flutter_macos_3.22.0-stable.zip",
             "sha256": "not-a-checksum"},
            {"hash": "s0", "channel": "stable", "version": "v1.12.13+hotfix.9",
             "archive": "stable/macos/flutter_macos_v1.12.13+hotfix.9-stable.zip",
             "sha256": "4444444444444444444444444444444444444444444444444444444444444444"}
        ]
    }"#;

    const FLUTTER_BASE: &str = "https://storage.googleapis.com/flutter_infra_release/releases";

    #[test]
    fn flutter_release_empty_version_selects_latest_stable_for_arch() {
        let r = select_flutter_release(FLUTTER_MANIFEST, "", "x64", "zip").unwrap();
        assert_eq!(
            r.url,
            format!("{FLUTTER_BASE}/stable/macos/flutter_macos_3.24.3-stable.zip")
        );
        assert_eq!(r.sha256, "2".repeat(64));
        let r = select_flutter_release(FLUTTER_MANIFEST, "", "arm64", "zip").unwrap();
        assert!(r.url.ends_with("flutter_macos_arm64_3.24.3-stable.zip"));
        // Manifest checksums are normalized to shasum's lowercase output.
        assert_eq!(r.sha256, "a".repeat(64));
    }

    #[test]
    fn flutter_release_latest_stable_ignores_a_beta_with_the_same_hash() {
        let sha = "1".repeat(64);
        let manifest = format!(
            r#"{{"base_url":"https://x","current_release":{{"stable":"h"}},"releases":[
                {{"hash":"h","channel":"beta","version":"2.0.0.pre","archive":"beta.zip","sha256":"{sha}"}},
                {{"hash":"h","channel":"stable","version":"2.0.0","archive":"stable.zip","sha256":"{sha}"}}]}}"#
        );
        let r = select_flutter_release(&manifest, "", "x64", "zip").unwrap();
        assert_eq!(r.url, "https://x/stable.zip");
    }

    #[test]
    fn flutter_release_exact_version_selects_matching_archive() {
        let r = select_flutter_release(FLUTTER_MANIFEST, "3.22.0", "arm64", "zip").unwrap();
        assert!(r.url.ends_with("flutter_macos_arm64_3.22.0-stable.zip"));
        assert_eq!(r.sha256, "3".repeat(64));
        let r = select_flutter_release(FLUTTER_MANIFEST, "3.27.0-0.1.pre", "arm64", "zip").unwrap();
        assert!(r.url.ends_with("3.27.0-0.1.pre-beta.zip"));
        // Old manifest entries without dart_sdk_arch are x64-only.
        let r =
            select_flutter_release(FLUTTER_MANIFEST, "v1.12.13+hotfix.9", "x64", "zip").unwrap();
        assert_eq!(r.sha256, "4".repeat(64));
        assert!(
            select_flutter_release(FLUTTER_MANIFEST, "v1.12.13+hotfix.9", "arm64", "zip").is_err()
        );
    }

    #[test]
    fn flutter_release_unknown_version_is_rejected() {
        for version in ["9.9.9", "3.24", "3.24.3.1"] {
            assert_eq!(
                select_flutter_release(FLUTTER_MANIFEST, version, "x64", "zip").unwrap_err(),
                format!("Flutter version {version} not found in the release manifest")
            );
        }
    }

    #[test]
    fn flutter_release_platform_or_arch_mismatch_is_rejected() {
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "3.24.3", "x64", "tar.xz").unwrap_err(),
            "Flutter version 3.24.3 has no x64 tar.xz archive"
        );
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "3.27.0-0.1.pre", "x64", "zip").unwrap_err(),
            "Flutter version 3.27.0-0.1.pre has no x64 zip archive"
        );
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "", "riscv64", "zip").unwrap_err(),
            "latest stable Flutter release has no riscv64 zip archive"
        );
    }

    #[test]
    fn flutter_release_requires_valid_manifest_checksum() {
        assert_eq!(
            select_flutter_release(FLUTTER_MANIFEST, "3.22.0", "x64", "zip").unwrap_err(),
            "Flutter version 3.22.0 has no valid SHA-256 in the manifest"
        );
        let missing = r#"{"base_url":"https://x","current_release":{"stable":"h"},
            "releases":[{"hash":"h","version":"1.0.0","archive":"a.zip"}]}"#;
        assert!(select_flutter_release(missing, "", "x64", "zip").is_err());
    }

    #[test]
    fn flutter_release_rejects_malformed_manifests() {
        for manifest in [
            "",
            "{}",
            r#"{"base_url":"http://insecure","current_release":{"stable":"h"},"releases":[]}"#,
            r#"{"base_url":"https://x","releases":[]}"#,
            r#"{"base_url":"https://x","current_release":{"stable":"h"},"releases":[
                {"hash":"h","version":"1","archive":"../evil.zip","sha256":"1111111111111111111111111111111111111111111111111111111111111111"}]}"#,
        ] {
            assert!(
                select_flutter_release(manifest, "", "x64", "zip").is_err(),
                "{manifest}"
            );
        }
    }

    #[test]
    fn flutter_platform_manifest_url() {
        assert_eq!(
            flutter_platform("linux").unwrap().manifest_url(),
            "https://storage.googleapis.com/flutter_infra_release/releases/releases_linux.json"
        );
    }

    #[test]
    fn flutter_platform_rejects_unsupported_os() {
        assert!(flutter_platform("windows").is_err());
        assert!(flutter_platform("freebsd").is_err());
        assert!(flutter_platform("").is_err());
    }
}
