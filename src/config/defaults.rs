use crate::config::{
    AutoRegister, CaskUpgradeScope, Config, FlutterUpgradeMode, StepConfig, config_dir_override,
    home_dir,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn default_steps() -> Vec<StepConfig> {
    [
        ("self", true),
        ("chezmoi", false),
        ("brew-install", true),
        ("brew-update", true),
        ("brew-upgrade", true),
        ("brew-casks", false),
        ("brew-mas", true),
        ("brew-vscode", true),
        ("brew-whalebrew", true),
        ("android", true),
        ("android-skills", true),
        ("flutter", true),
        ("sdk", true),
        ("xcode", false),
        ("rust", true),
        ("cargo-tools", false),
        ("npm-tools", true),
        ("uv-tools", true),
        ("pipx", true),
        ("mise-projects", false),
        ("gh-ext", true),
        ("skills", true),
        ("projects", true),
        ("agents", true),
        ("claude-md", true),
        ("mo-clean", true),
        ("mo-optimize", true),
        ("cleanmymac-clean", true),
        ("cleanmymac-optimize", true),
        ("macos", true),
        ("brew-autoremove", false),
        ("brew-cleanup", false),
        ("brew-doctor", false),
        ("cleanup", false),
        ("mo-purge", false),
        ("cleanmymac-purge", false),
        ("mo-installer", false),
    ]
    .into_iter()
    .map(|(id, enabled)| StepConfig {
        id: id.to_owned(),
        enabled,
    })
    .collect()
}

impl Default for Config {
    fn default() -> Self {
        let mut c = Self {
            steps: default_steps(),
            skill_targets: vec!["claude-code", "antigravity2.0", "universal"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            agents: vec![
                "delegate-scout",
                "flutter-dev",
                "ios-macos-dev",
                "kmp-compose-dev",
                "skill-smith",
                "ultra-data",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            enabled_groups: Vec::new(),
            extra_skills: Vec::new(),
            android_sdk_packages: vec![
                "platform-tools",
                "emulator",
                "platforms/android-35",
                "build-tools/35.0.0",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            init_brew_formulas: vec![
                "node|node",
                "pipx|pipx",
                "uv|uv",
                "gh|gh",
                "mo|tw93/tap/mole",
                "opencode|opencode",
                "kilo|kilo-org/tap/kilo",
                "rtk|rtk-ai/tap/rtk",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            init_brew_casks: vec![
                "claude|claude-code",
                "copilot|copilot-cli",
                "codex|codex",
                "agy|antigravity-cli",
                "cursor-agent|cursor-cli",
                "kiro-cli|kiro-cli",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            rtk_agents: vec![
                "Claude Code|claude|--global --auto-patch",
                "Cursor|cursor-agent|--agent cursor --global --auto-patch",
                "OpenCode|opencode|--opencode --global --auto-patch",
                "Codex|codex|--codex --global",
                "Copilot|copilot|--copilot --global --auto-patch",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            pin_sha256: Vec::new(),
            flutter_dir: home_dir().unwrap_or_default().join("Utils/flutter"),
            flutter_upgrade_mode: FlutterUpgradeMode::Force,
            flutter_channel: String::new(),
            flutter_version: String::new(),
            source_repo: "jablonkai/agent-tools".into(),
            agents_path: "agents".into(),
            claude_md_path: "instructions/CLAUDE.md".into(),
            manul_repo: "jablonkai/manul".into(),
            manul_install_path: PathBuf::from("/usr/local/bin/manul"),
            groups: BTreeMap::new(),
            brew_taps: Vec::new(),
            brew_brews: Vec::new(),
            brew_casks: Vec::new(),
            brew_mas: Vec::new(),
            brew_vscode: Vec::new(),
            brew_whalebrew: Vec::new(),
            legacy_brew_packages: Vec::new(),
            brew_cask_upgrade: CaskUpgradeScope::All,
            brew_cask_greedy: false,
            cargo_tools: Vec::new(),
            cargo_update_all: false,
            npm_tools: Vec::new(),
            uv_tools: Vec::new(),
            sdkman_candidates: vec!["kotlintoolchain".to_owned()],
            xcode_version: String::new(),
            xcode_select: false,
            xcode_runtimes: Vec::new(),
            chezmoi_repo: String::new(),
            chezmoi_apply_on_init: true,
            chezmoi_run_scripts: false,
            cleanup_docker: false,
            auto_register: AutoRegister::Ask,
            config_dir: config_dir_override()
                .ok()
                .flatten()
                .unwrap_or_else(|| home_dir().unwrap_or_default().join(".config/manul")),
        };
        c.apply_str(
            include_str!("../../config.local.toml"),
            "embedded config.local.toml",
        )
        .expect("embedded config must be valid");
        c
    }
}
