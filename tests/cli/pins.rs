use super::*;

/// Fake `curl`: the URL is its last argument. The Flutter release manifest is
/// answered with a fixture listing one stable release for every supported
/// arch/format whose checksum is `MANUL_TEST_FLUTTER_SHA`; the SDKMAN
/// installer fails; every other URL is answered with `body:<url>`.
#[cfg(unix)]
const FAKE_CURL: &str = r#"#!/bin/sh
for url in "$@"; do :; done
case "$url" in
  *releases_*.json)
    printf '{"base_url":"https://example.invalid","current_release":{"stable":"h"},"releases":['
    sep=
    for arch in x64 arm64; do
      for ext in zip tar.xz; do
        printf '%s{"hash":"h","version":"3.0.0","dart_sdk_arch":"%s","archive":"stable/flutter_%s.%s","sha256":"%s"}' \
          "$sep" "$arch" "$arch" "$ext" "$MANUL_TEST_FLUTTER_SHA"
        sep=,
      done
    done
    printf ']}'
    ;;
  https://get.sdkman.io) exit 22 ;;
  *) printf 'body:%s' "$url" ;;
esac
"#;

#[cfg(unix)]
fn sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

#[cfg(unix)]
#[test]
fn pins_prints_installer_checksums_and_marks_changes() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    let config = dir.path().join("config");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&config).unwrap();
    make_executable(&bin.join("curl"), FAKE_CURL);
    let rustup = sha256("body:https://sh.rustup.rs");
    let homebrew =
        sha256("body:https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh");
    let flutter = "F".repeat(64);
    let stale = "0".repeat(64);
    fs::write(
        config.join("config.toml"),
        format!(
            "pin_sha256 = [\"rustup|{}\", \"homebrew|{stale}\", \"sdkman|{stale}\"]\n",
            rustup.to_ascii_uppercase()
        ),
    )
    .unwrap();
    let output = manul()
        .env("HOME", dir.path())
        .env("MANUL_CONFIG_DIR", &config)
        .env("MANUL_TEST_FLUTTER_SHA", &flutter)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .arg("pins")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
    let gen_ai = sha256("body:https://picsart.com/gen-ai-cli/install.sh");
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 8, "{stdout}");
    assert_eq!(lines[0], "pin_sha256 = [");
    assert!(lines[1].starts_with("  \"android|"), "{stdout}");
    assert!(lines[1].ends_with("\",  # not pinned yet"), "{stdout}");
    assert_eq!(
        lines[2],
        format!("  \"gen-ai|{gen_ai}\",  # not pinned yet")
    );
    assert_eq!(
        lines[3],
        format!("  \"homebrew|{homebrew}\",  # CHANGED: config has {stale}")
    );
    assert!(lines[4].starts_with("  # sdkman: could not download SDKMAN installer"));
    assert_eq!(lines[5], format!("  \"rustup|{rustup}\","));
    assert_eq!(
        lines[6],
        format!(
            "  \"flutter|{}\",  # not pinned yet",
            flutter.to_ascii_lowercase()
        )
    );
    assert_eq!(lines[7], "]");
    assert!(stderr.contains("error: sdkman:"), "{stderr}");
}

#[test]
fn pins_rejects_extra_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let output = manul()
        .env("HOME", dir.path())
        .env("MANUL_CONFIG_DIR", dir.path())
        .env("PATH", dir.path())
        .args(["pins", "extra"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("usage: manul pins"));
}
