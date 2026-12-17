//! `agesk-gateway`: runs agesk agents (Pi, Claude Code) behind chat channels.
//! See docs/GATEWAY_PLAN.md.

/// A line on stderr (journald adds the time under systemd). Never message text or secrets.
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { eprintln!("agesk-gateway: {}", format!($($t)*)) };
}

mod chat;
mod check;
mod commands;
mod config;
mod conversation;
mod registry;
mod run;
mod runner;
mod runtime;
mod secrets;
mod store;
mod telegram;

use anyhow::{Result, bail};
use std::path::PathBuf;

const USAGE: &str = "\
usage: agesk-gateway [--config <gateway.toml>] <command>   (--version, --help)

commands:
  run              serve every agent with an enabled Telegram binding
                   (SIGHUP reloads agents, SIGTERM stops)
  check            list agents, channels, secret status and runtime versions
  chat <agent-id> [--new]
                   talk to an agent in this terminal; continues the last session
                   unless --new

AGESK_GATEWAY_DEBUG=1 prints runtime command lines and stderr.

config: ~/.config/agesk-gateway/gateway.toml; without it, on a Mac, the agesk app's
settings are read (read-only).";

#[tokio::main]
async fn main() {
    if let Err(e) = real_main().await {
        eprintln!("agesk-gateway: {e:#}");
        std::process::exit(1);
    }
}

async fn real_main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut config: Option<PathBuf> = None;
    let mut rest = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" => match args.next() {
                Some(p) => config = Some(PathBuf::from(p)),
                None => bail!("--config needs a path"),
            },
            "-V" | "--version" | "version" => {
                println!("agesk-gateway {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "-h" | "--help" | "help" => {
                println!("{USAGE}");
                return Ok(());
            }
            _ => rest.push(a),
        }
    }
    let Some(cmd) = rest.first().cloned() else {
        println!("{USAGE}");
        return Ok(());
    };
    let cfg = config::Config::load(config.as_deref())?;
    match cmd.as_str() {
        "run" => run::run(cfg).await,
        "check" => check::run(&cfg).await,
        "chat" => {
            let fresh = rest.iter().any(|a| a == "--new");
            match rest.iter().skip(1).find(|a| !a.starts_with("--")) {
                Some(id) => chat::run(&cfg, id, fresh).await,
                None => bail!("usage: agesk-gateway chat <agent-id> [--new]"),
            }
        }
        other => bail!("unknown command {other:?}\n\n{USAGE}"),
    }
}
