# Bootstrap, self-update and security

`manul init` installs missing tools idempotently, then continues with the normal
step run. `--skip` also applies to the bootstrap: `manul init --skip xcode,chezmoi`
neither applies dotfiles nor installs/selects Xcode. The skippable sub-actions
are `chezmoi`, `rust`, `cargo-tools`, `android`, `mise-projects`,
`brew-install`, `npm-tools`, `pipx`, `flutter`, `sdk` and `xcode`; `--only`
does not narrow the bootstrap. Remote Homebrew, Android, gen-ai, SDKMAN, and rustup installers are downloaded to a
temporary file, optionally checked against `pin_sha256`, syntax-checked, and
only then executed. Flutter is always verified against the SHA-256 in the
official release manifest, with an optional additional user pin.

## Flutter SDK version

By default `manul init` installs the manifest's latest stable Flutter SDK. To
install an exact version instead, set `flutter_version`; it is resolved from
the official release manifest for the current platform and CPU architecture,
and `init` fails before downloading anything if that version is not listed or
has no compatible archive. Manifest checksum verification and the optional
`flutter|<sha256>` pin still apply to the selected archive. The recurring
`flutter` update step ignores this setting.

```toml
flutter_version = "3.24.3"  # "" (default) = latest stable
```

Values must match `[A-Za-z0-9._+-]` (at most 64 characters) and must not start
with `-`; anything else is rejected as a configuration error.

## Pinning installers

```toml
pin_sha256 = [
  "android|<sha256>",
  "gen-ai|<sha256>",
  "homebrew|<sha256>",
  "sdkman|<sha256>",
  "rustup|<sha256>",
  "flutter|<sha256>",
]
```

Each label may appear only once; a duplicate is rejected as a configuration
error.

`manul pins` downloads every pinnable installer (without running it) and
prints a ready-to-paste `pin_sha256` array with their current SHA-256
checksums. Entries not pinned yet are marked `# not pinned yet`, and entries
whose checksum differs from the configured pin are marked `# CHANGED`. The
`flutter` entry is the manifest checksum of the archive `init` would install
for `flutter_version` on this platform. A failed download is reported as a
comment line and makes the command exit non-zero. Review a changed installer
before pinning it.

Homebrew uses its upstream-recommended installer.

## Self-update

The `self` step first reads
the latest stable GitHub Release of `manul_repo` (drafts and prereleases are
excluded; only `vMAJOR.MINOR.PATCH` tags are accepted) and compares it
numerically with the installed version. When the release is not newer it
reports manul as up to date without building anything. When the release
publishes a prebuilt binary for this platform (`manul-aarch64-apple-darwin`,
`manul-x86_64-apple-darwin` or `manul-x86_64-unknown-linux-gnu`) together with its `.sha256` file, the step
downloads both — with `gh release download` when the metadata came from `gh`,
otherwise from the asset API with curl and the same token handling as the
lookup — and installs the binary only if its SHA-256 matches; no Rust
toolchain is needed, and a mismatch fails the step. Because the checksum file
lives in the same release, the binary is also checked against its GitHub
build-provenance attestation (`gh attestation verify <asset> --repo
<manul_repo> --signer-workflow <manul_repo>/.github/workflows/release.yml`),
which someone able to rewrite release assets cannot forge; an attestation
signed by any other workflow of the repository is rejected. A
failed attestation check fails the step without installing anything. It is
reported as not verified, and the binary is installed on its SHA-256 alone,
only when `gh` is not installed or has no valid login (the metadata was read
with curl, and a warning is printed before the download) or
when `manul_repo` is private, where `release.yml` cannot publish attestations.
Without such an asset it
falls back to building with Cargo (skipped when cargo is not installed): a
local `rustc` older than manul's minimum supported Rust fails the step with a
`rustup update` hint before building; otherwise it builds that release tag with
Cargo into a temporary root. Either way it replaces only an installed
`manul_install_path` (which must be absolute or start with `~/`; a relative
value is a config error). Activation is transactional: the new binary is staged as a
temporary file in the install directory and verified (non-empty, executable,
and `--version` must report exactly the release version); the current binary
is then copied to `<manul_install_path>.bak` (a single rollback copy, replaced
on each successful update) and the staged binary is activated with an atomic
rename. A symlinked `manul_install_path` is followed: the file it points to
is updated (and backed up as `<target>.bak` beside it) and the link is kept;
the running binary counts as installed when both paths resolve to the same
file. Temporary files are removed on every path. The release is looked up
with `gh api` when `gh` is installed and authenticated, so a private
`manul_repo` works; when `gh` is missing, not logged in or its login is
rejected (HTTP 401), the GitHub API is queried with curl instead, sending
`GH_TOKEN` or `GITHUB_TOKEN` (when set) as an `Authorization` header through
curl's stdin config, never on the command line. A 404 (private repository
without access, or no published release) skips the step with a hint about
`gh auth login` / the token. Any other `gh` failure (rate limit, outage,
network) fails the step rather than falling back to a download whose build
provenance cannot be verified. Malformed release metadata, other API errors,
download, checksum, build or verification failures, and staging, backup, or activation errors fail
the step and leave the installed binary untouched. To
roll back, run `manul self rollback` (`-n`/`--dry-run` only reports): it
checks that the `.bak` copy reports a manul version, atomically restores it
over `manul_install_path` (following a symlink like the update), keeps the
backup, verifies the restored binary with `--version` and prints the version
rolled back to; without a usable backup it fails and changes nothing. Running
from a checkout never overwrites the installed binary, and `--dry-run` does not
query GitHub, download, build, back up, install, or restart anything.

After a successful update the same invocation continues under the new binary:
manul starts it as a child process with the original arguments unchanged and
exits with the child's exit code. The child resumes after the `self` step — it
skips `init` and every step ordered up to and including `self`, which the
previous version already ran — so it never updates or restarts again. It also
skips project auto-registration (the parent already asked) and does not repeat
the Homebrew install, Xcode or chezmoi work the parent completed; the parent
prints a summary of its own work before restarting. The new
binary signals a successful startup (configuration loaded and arguments
validated) through a private marker file that is removed on every path. If it
exits before that marker exists, manul restores `<manul_install_path>.bak`
atomically, runs the restored previous version once (also resuming after
`self`, so there is no update/restart loop), and the invocation fails. Ordinary
step failures after a successful startup are reported normally and never roll
the update back. The private `MANUL_SELF_UPDATE_GUARD` and
`MANUL_SELF_UPDATE_MARKER` environment variables implement this handoff and
are not meant to be set by hand. manul removes both from its environment at
startup, so commands it runs (hooks, scripts, a nested `manul`) never inherit
them, and the marker is only ever created, never written over an existing
file or symlink.
