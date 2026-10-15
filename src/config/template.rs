pub const USER_CONFIG_TEMPLATE: &str = r#"# manul user config (TOML)
# Values here override the embedded defaults.
# Steps listed here run first, in this order.
# Unlisted steps follow in their built-in order.
#steps = [
#  { id = "self", enabled = true },
#  { id = "brew-install", enabled = true },
#  { id = "brew-autoremove", enabled = false },
#  { id = "brew-cleanup", enabled = false },
#]
#enabled_groups = ["base", "kmp", "android", "flutter"]
#extra_skills = ["owner/repo|skills/my-skill", "owner/repo|skills/pinned@v1.2.0"]
#pin_sha256 = ["sdkman|<sha256>"]
# What a normal run does inside an unregistered project with .manul.conf:
# "ask" (default) prompts on a terminal and otherwise only prints a hint,
# "always" registers it without asking, "never" leaves it to
# `manul project add`.
#auto_register = "ask"
# "force" (default) runs `flutter upgrade --force`, discarding local Flutter
# SDK changes; "safe" runs plain `flutter upgrade` and keeps them.
#flutter_upgrade_mode = "force"
# Optional Flutter channel (e.g. "stable", "beta") selected via
# `flutter channel` before upgrading; empty (default) keeps the current one.
#flutter_channel = ""
# Optional exact Flutter SDK version `manul init` installs (e.g. "3.24.3");
# empty (default) installs the latest stable. Not used by the `flutter` step.
#flutter_version = ""

# The opt-in `mise-projects` step runs `mise install` (never upgrade) in each
# registered project with mise.toml, .mise.toml or .tool-versions; enable it
# with { id = "mise-projects", enabled = true } in `steps`. `manul init` then
# installs mise with Homebrew.

#[brew]
#taps = ["tw93/tap"]
#brews = ["jq", "ffmpeg"]
#casks = ["visual-studio-code"]
#mas = ["497799835"] # numeric App Store ids from `mas list`
#vscode = ["editorconfig.editorconfig"]
#whalebrew = ["whalebrew/wget"]
#cask_upgrade = "all" # or "configured": brew-casks upgrades only [brew] casks
#cask_greedy = false # true also upgrades self-updating casks (--greedy)

# Cargo-installed binaries managed by the opt-in `cargo-tools` step (enable it
# in `steps`). The `rust` step only runs `rustup update`; rustup components
# (clippy, rustfmt, ...) stay with rustup and do not belong here. Updates use
# cargo-update (`cargo install-update`), which `manul init` installs when this
# table lists tools. update_all = true also updates every other Cargo binary.
# Pin an exact version with "name@1.2.3"; a changed pin forces a reinstall.
#[cargo]
#tools = ["cargo-edit", "cargo-nextest@0.9.72"]
#update_all = false

# Global npm CLIs managed by the `npm-tools` step (and installed by
# `manul init`). Only these packages are installed/updated, one by one, with
# `npm install --global <spec>`; other global npm packages are left alone. Keep
# scoped names and version specs/dist-tags as you want npm to resolve them.
#[npm]
#tools = ["ctx7@latest", "@playwright/cli@latest"]

# Python CLI tools managed by the `uv-tools` step. Missing tools are installed
# with `uv tool install <spec>`; installed ones are upgraded one by one with
# `uv tool upgrade <name>`, which keeps the version constraints recorded at
# install time; a tool whose configured constraint changed is reinstalled with
# `uv tool install --force <spec>`. Other uv tools and pipx-managed tools are
# left alone.
#[uv]
#tools = ["ruff", "pre-commit", "mkdocs>=1.6,<2"]

# SDKMAN candidates managed by the `sdk` step (default: kotlintoolchain). After
# `sdk selfupdate` and `sdk update`, each is installed when missing or upgraded
# with `sdk upgrade <candidate>`; other candidates are left alone. The kotlin
# warm-up runs only when kotlin or kotlintoolchain is listed.
#[sdkman]
#candidates = ["kotlintoolchain", "java"]

# Exact Xcode version managed with xcodes by the opt-in `xcode` step
# (`manul xcode`) and by `manul init`; never part of the default update run.
# Only exact stable versions (e.g. "26.0", "16.4.1") are accepted. select = true
# runs `xcodes select` (sudo prompt). Runtimes are "<Platform> <version>" with
# Platform one of iOS, watchOS, tvOS, visionOS. A registered project's
# .xcode-version overrides version when manul runs inside it. Apple ID
# credentials are never stored here; xcodes prompts for them.
#[xcode]
#version = "26.0"
#select = false
#runtimes = ["iOS 26.0"]

# Dotfiles managed with chezmoi. `manul init` installs chezmoi (Homebrew) and
# runs `chezmoi init` for repo when no chezmoi source directory exists yet
# (an existing one is never replaced), applies it when apply_on_init = true,
# then reloads this config (it may itself be chezmoi-managed). On a fresh
# machine use `manul init --chezmoi-repo <repo>`. The opt-in `chezmoi` step
# (`manul chezmoi`) runs `chezmoi update`. Scripts from the repository are
# excluded unless run_scripts = true — enabling them trusts the repository to
# run local commands. Keep packages in manul ([brew], ...), not in chezmoi
# run_onchange_ scripts, and never let chezmoi manage paths manul generates
# (agent and skill directories). repo: https://..., ssh://..., user@host:path,
# or GitHub shorthand "owner" / "owner/repo".
#[chezmoi]
#repo = "git@github.com:user/dotfiles.git"
#apply_on_init = true
#run_scripts = false

# The opt-in `cleanup` step runs package-manager cache commands and removes a
# curated list of developer cache directories under $HOME (never the whole
# ~/Library/Caches). docker = true also runs `docker system prune -f`, which
# removes stopped containers, unused networks and dangling images.
#[cleanup]
#docker = false

#[skill_groups]
#web = ["owner/repo|skills/react-skill"]
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_template_documents_flutter_version() {
        assert!(USER_CONFIG_TEMPLATE.contains("#flutter_version = \"\""));
    }

    #[test]
    fn user_template_documents_flutter_channel() {
        assert!(USER_CONFIG_TEMPLATE.contains("#flutter_channel = \"\""));
    }

    #[test]
    fn user_template_documents_auto_register() {
        assert!(USER_CONFIG_TEMPLATE.contains("#auto_register = \"ask\""));
    }

    #[test]
    fn user_template_documents_flutter_upgrade_mode() {
        assert!(USER_CONFIG_TEMPLATE.contains("#flutter_upgrade_mode = \"force\""));
    }

    #[test]
    fn user_template_documents_sdkman_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[sdkman]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#candidates = "));
    }

    #[test]
    fn user_template_documents_chezmoi_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[chezmoi]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#run_scripts = false"));
    }

    #[test]
    fn user_template_documents_cleanup_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[cleanup]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#docker = false"));
    }

    #[test]
    fn user_template_documents_xcode_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[xcode]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#version = \"26.0\""));
    }

    #[test]
    fn user_template_documents_uv_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[uv]"));
    }

    #[test]
    fn user_template_documents_npm_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[npm]"));
    }

    #[test]
    fn user_template_documents_cargo_table() {
        assert!(USER_CONFIG_TEMPLATE.contains("#[cargo]"));
        assert!(USER_CONFIG_TEMPLATE.contains("#update_all = false"));
    }
}
