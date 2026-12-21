# Changelog

All notable user-facing changes to `manul` are documented here. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and each
user-facing change bumps the patch version and adds its entry under that
version's own heading. Entries reference the pull request that introduced them. Earlier history is in the git log and the
[GitHub releases](https://github.com/jablonkai/manul/releases).

## 0.3.148

### Changed

- Config files may use TOML 1.1 syntax, such as inline tables that span several
  lines (#492).

## 0.3.147

### Security

- A project skill directory that contains a symlink, or leads into the
  project's `.git`, is refused. Installing a project's skills could otherwise
  write files outside the project (#491).

## 0.3.146

### Fixed

- The `agents` and `claude-md` steps show the exit status when `gh api` fails
  without an error message, instead of an empty reason (#486).

## 0.3.145

### Added

- `manul brew drift` also reports taps and Whalebrew images that are missing
  from `[brew]`, with the command that adds them (#484).

## 0.3.144

### Fixed

- `manul brew drift` aligns app names with non-ASCII letters, and no longer
  says that every installed package is configured when a kind was skipped
  (#483).

## 0.3.143

### Fixed

- The summary no longer marks pinned Homebrew packages as failed when another
  upgrade fails, and its last line counts dry-run results (#482).

## 0.3.142

### Security

- `[brew]` entries and `manul brew` arguments are validated by kind: URLs, `..`
  and local paths, `.vsix` files and malformed taps are rejected before any
  tool runs. A config holding such an entry no longer loads (#481).

## 0.3.141

### Security

- Names read from `whalebrew list` and `brew outdated` are validated before
  they are passed to `whalebrew uninstall` and `brew upgrade`, so they cannot
  act as command-line options (#480).

## 0.3.140

### Changed

- `manul pins` and the `agents` step download their files in parallel; the
  output order is unchanged (#479).

## 0.3.139

### Security

- A FIFO or other special file in a skill directory no longer blocks manul, and
  large skill files are no longer read into memory as a whole (#478).

## 0.3.138

### Fixed

- No more "could not record installed skill" warning when gh created no
  directory under the expected name, and single-quoted source metadata in
  `SKILL.md` no longer causes needless reinstalls (#477).

## 0.3.137

### Changed

- Up-to-date runs are faster: `mas`, `code` and `whalebrew` listings are reused
  by the later steps of a run, and `brew-upgrade` and `brew-casks` no longer
  run `brew upgrade` when `brew outdated` lists nothing to upgrade (#476).

## 0.3.136

### Fixed

- `brew-install` and `manul brew install vscode` install an extension pinned as
  `publisher.name@version` when another version of it is installed (#475).

## 0.3.135

### Fixed

- `brew-mas`, `brew-vscode`, `brew-whalebrew` and `manul brew update` report a
  failing `mas list`, `code --list-extensions` or `whalebrew list` as a failure
  instead of "not installed" (#474).

## 0.3.134

### Added

- `manul config --check` validates `config.toml`, step ids, global skills and
  every registered project's `.manul.conf` without changing anything, and
  exits 1 when it finds a problem (#472).

## 0.3.133

### Fixed

- `manul config` and `manul --help` also warn about unknown or duplicate step
  ids in `steps`, which make normal runs fail (#471).

## 0.3.132

### Fixed

- `manul config` treats an empty or blank `VISUAL` as unset and uses `EDITOR`
  instead of opening `vi` (#470).

## 0.3.131

### Security

- The release tag of a skill repository is checked before it is used in a
  `gh api` path, so a crafted tag cannot redirect the request (#469).

## 0.3.130

### Fixed

- `manul skills prune` drops the sync record of a skill only when its directory
  no longer exists, not on any other lookup error such as permission denied
  (#468).

## 0.3.129

### Added

- `manul project prune` and `manul project refresh` accept `-n` / `--dry-run`
  to preview the projects or skill commands without changing anything (#466).

## 0.3.128

### Security

- A project `.xcode-version` is read without following a symbolic link or
  blocking on a FIFO, and control characters in an invalid version are escaped
  in the error (#465).

## 0.3.127

### Fixed

- `manul brew uninstall tap|whalebrew` stops with an error when `brew tap` or
  `whalebrew list` fails, instead of removing the config entry of a package
  that is still installed (#464).

## 0.3.126

### Security

- Self-update no longer falls back to a download without build-provenance
  verification when an installed, logged-in `gh` fails (rate limit, outage,
  network): the step fails instead. Without `gh` or a valid login it still
  uses curl, now with a warning that names the reason (#463).

## 0.3.125

### Fixed

- `init` no longer runs `android sdk install` with an empty
  `android_sdk_packages`, and the `flutter` step after it finds the SDK in the
  `flutter_dir` of a configuration just applied with chezmoi (#460).

## 0.3.124

### Fixed

- `init` installs rtk from `rtk-ai/tap`, the formula the default `[brew]` list
  uses, instead of installing the Homebrew core formula first (#459).

## 0.3.123

### Fixed

- `init` records a single skip when `rtk` is not installed instead of one
  failure per installed agent (#458).

## 0.3.122

### Fixed

- `pin_sha256` rejects two entries for the same installer as a configuration
  error instead of silently verifying against the first one (#457).

## 0.3.121

### Fixed

- `self` no longer prints curl's raw `curl: (22) ...` line for an expected HTTP
  404; when there was no HTTP response, curl's reason is part of the failure
  (#456).

## 0.3.120

### Fixed

- `init` always downloads the stable Flutter archive when the release manifest
  lists a beta with the same commit hash as the current stable release (#455).

## 0.3.119

### Fixed

- `sdk` installs a configured candidate again after all its versions were
  uninstalled, instead of running `sdk upgrade` on the empty directory SDKMAN
  leaves behind (#454).

## 0.3.118

### Fixed

- `cargo-tools` recognizes an installed crate when `[cargo].tools` spells it
  with `_` instead of `-` or in a different case, instead of reinstalling it on
  every run, and rejects two spellings of the same crate as duplicates (#453).

## 0.3.117

### Fixed

- A symlinked `.manul.conf` is no longer discovered or registered, since
  loading it always failed afterwards. Updating the project registry keeps a
  symlinked `projects` file a symlink and preserves its permissions (#452).

## 0.3.116

### Fixed

- `TARGETS+=(...)` in a project's `.manul.conf` now adds to the default
  `claude-code` and `universal` targets instead of replacing them (#451).

## 0.3.115

### Security

- A skill is updated only when its `SKILL.md` names the configured repository
  and path; otherwise it is reinstalled from the configured source. This stops
  a project from redirecting updates to another repository, and a changed
  source is noticed even without `.manul-version`. A symlinked `SKILL.md` is
  refused in a project and left in place globally (#448).

## 0.3.114

### Security

- Self-update accepts a release binary only when its build-provenance
  attestation was signed by the repository's `release.yml` workflow; before,
  an attestation from any workflow of `manul_repo` was accepted (#447).

## 0.3.113

### Fixed

- `--dry-run` previews the `xcode` step when neither xcodes nor Homebrew is
  installed, and `sdk` fails instead of being skipped when `$HOME` is unusable
  (#446).

## 0.3.112

### Fixed

- `manul project remove <path>` finds an already deleted project whose path
  goes through a symlink, such as `/tmp` on macOS or a linked workspace (#445).

## 0.3.111

### Fixed

- `manul brew install` no longer loses the new config entry when the list in
  `config.toml` ends with a `#` comment; it starts a new line instead (#444).

## 0.3.110

### Security

- `gh skill update` now runs once per configured target with `--dir`, from the
  project root or `$HOME`, so it no longer touches skills in an unregistered
  repository around the current directory, in other agents' directories, or
  (during a project update) in the home directory (#443).

## 0.3.109

### Fixed

- `[brew].cask_greedy = true` now also applies to the `brew outdated` query, so
  self-updating casks are listed, and upgraded with
  `cask_upgrade = "configured"` (#442).

## 0.3.108

### Fixed

- Reinstall nested-path skills only when their upstream directory changed
  (its tree SHA at the latest release differs from the installed one) instead
  of on every run (#388).

## 0.3.107

### Security

- Update `serde_json` to 1.0.157 (RUSTSEC-2026-0649, -0650, -0659), `rustix`
  to 1.1.6 (RUSTSEC-2026-0486) and `serde` off the yanked 1.0.229 (#387).

## 0.3.106

### Fixed

- The run summary lists only the skills `gh skill update` actually changed
  instead of every installed skill it checked, and omits the update when
  nothing changed (#386).

## 0.3.105

### Added

- Document `brew drift` in the README subcommand table and the `VISUAL` /
  `EDITOR` variables used by `manul config`; add this changelog (#384).

### Fixed

- Keep skills from nested repository paths current (e.g. android/skills'
  `jetpack-compose/adaptive`): `gh skill update` cannot find them and skipped
  them with "no skills found", so they are now reinstalled instead (#385).

## 0.3.104

### Changed

- Batch Homebrew lookups in the legacy packages migration (#383).

## 0.3.103

### Changed

- Internal refactor: share the prune flow, SHA-256 and dry-run parsing
  helpers (#382).

## 0.3.102

### Fixed

- Install and deduplicate pinned VS Code extensions (#381).

## 0.3.101

### Fixed

- Report unpinned remote installers in the run summary (#380).

## 0.3.100

### Added

- Publish a prebuilt `x86_64-apple-darwin` binary for Intel Macs (#379).

## 0.3.99

### Fixed

- Show configured cask names in the cask upgrade dry run (#378).

## 0.3.98

### Fixed

- Refuse to write project and config templates through dangling symlinks
  (#377).

## 0.3.97

### Fixed

- Keep the config entry when the `brew uninstall` probe fails (#376).

## 0.3.96

### Changed

- Batch `gh skill update` per root with a per-skill fallback (#375).

## 0.3.95

### Fixed

- Tool detection now requires an executable file, matching `PATH` lookup
  (#373).

## 0.3.94

### Fixed

- Prefer the root config value over a misplaced `[brew]` copy at load (#372).

## 0.3.93

### Fixed

- Run the verified installer bytes over stdin (#371).

## 0.3.92

### Fixed

- Close stdin in the `brew`, `mas` and `code` listing helpers (#368).

## 0.3.91

### Fixed

- Refuse a non-regular `.manul.conf` instead of hanging (#367).

## 0.3.90

### Fixed

- Lock and merge `config.toml` when saving brew lists (#366).

## 0.3.89

### Security

- Verify release binary build provenance before self-update (#365).

## 0.3.88

### Added

- Color step headers with product brand colors (#344).

## 0.3.87

### Added

- `manul brew drift` report, `brew-autoremove` step and cask upgrade scope
  (#342).

## 0.3.86

### Fixed

- Make Homebrew steps consistent and cheaper to run (#341).

## 0.3.85

### Fixed

- Install path skill entries by their `SKILL.md` so `android/skills` resolves
  (#338).

## 0.3.84

### Changed

- Run `flutter upgrade` with `--force` by default (#337).

## 0.3.83

### Changed

- The `gh:` skill prefix is optional and skill targets are passed to `gh`
  verbatim (#336).

## 0.3.82

### Added

- `manul self rollback` restores the pre-update binary (#334).

## 0.3.81

### Changed

- Self-update from the published release asset (#333).
