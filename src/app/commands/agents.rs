use crate::app::steps::agents::{AGENTS_DIR, SYNC_STATE_DIR, prune_agents};
use crate::config::{Config, home_dir};
use crate::runner::Runner;

const AGENTS_USAGE: &str = "usage: manul agents prune [-n|--dry-run]";

/// `manul agents prune`: opt-in removal of synced agents that are no longer
/// configured. Only files manul created and that are unmodified since the
/// last sync are deleted; edited files are left in place and reported.
pub(crate) fn agents_command(config: &Config, args: &[String]) -> Result<i32, String> {
    if args.first().map(String::as_str) != Some("prune") {
        return Err(AGENTS_USAGE.into());
    }
    let mut dry_run = false;
    for arg in &args[1..] {
        match arg.as_str() {
            "-n" | "--dry-run" => dry_run = true,
            a => return Err(format!("error: unknown argument {a}\n{AGENTS_USAGE}")),
        }
    }
    let home = home_dir()?;
    let mut runner = Runner::new(dry_run);
    runner.step(
        "Custom agents: prune agents removed from config",
        crate::app::steps::CLAUDE,
    );
    prune_agents(
        &mut runner,
        &home.join(AGENTS_DIR),
        &config.agents,
        &config.config_dir.join(SYNC_STATE_DIR),
    );
    runner.summary();
    Ok(i32::from(runner.failed))
}
