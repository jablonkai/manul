use crate::app::steps::skill_records::{SKILL_STATE_DIR, configured_skill_dirs, prune_skills};
use crate::config::{Config, home_dir};
use crate::runner::Runner;

const SKILLS_USAGE: &str = "usage: manul skills prune [-n|--dry-run]";

/// `manul skills prune`: opt-in removal of global skills manul installed that
/// are no longer configured. Only directories unmodified since manul last
/// installed or updated them are deleted; edited ones are left and reported.
pub(crate) fn skills_command(config: &Config, args: &[String]) -> Result<i32, String> {
    if args.first().map(String::as_str) != Some("prune") {
        return Err(SKILLS_USAGE.into());
    }
    let mut dry_run = false;
    for arg in &args[1..] {
        match arg.as_str() {
            "-n" | "--dry-run" => dry_run = true,
            a => return Err(format!("error: unknown argument {a}\n{SKILLS_USAGE}")),
        }
    }
    let home = home_dir()?;
    let mut runner = Runner::new(dry_run);
    runner.step(
        "Agent skills: prune skills removed from config",
        crate::app::steps::CLAUDE,
    );
    match configured_skill_dirs(config, &home) {
        Ok(configured) => prune_skills(
            &mut runner,
            &home,
            &configured,
            &config.config_dir.join(SKILL_STATE_DIR),
        ),
        Err(e) => runner.fail("prune skills", format!("{e}; nothing removed")),
    }
    runner.summary();
    Ok(i32::from(runner.failed))
}
