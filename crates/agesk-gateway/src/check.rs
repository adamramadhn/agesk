//! `agesk-gateway check`: what the gateway would run, and whether it can.
//! Secrets appear by reference name only; the env file is read for names, never values.

use crate::config::{Config, Source};
use crate::registry::Registry;
use crate::runtime::{self, CLAUDE_FLAGS, PI_FLAGS, Probe};
use agesk_protocol::{ChannelBinding, ModelSpec, RuntimeKind, SecretStatus, Severity};
use anyhow::Result;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub async fn run(cfg: &Config) -> Result<()> {
    match &cfg.source {
        Source::File(p) => println!("config      {}", p.display()),
        Source::AppSettings(p) => println!(
            "config      agesk app settings, read-only ({})\n            no gateway.toml yet",
            p.display()
        ),
    }
    let reg = Registry::open(cfg).await?;
    println!("env file    {}", env_file_line(reg.env_file()));
    println!("state dir   {}", cfg.state_dir.display());
    println!("database    {}", cfg.database.display());
    let tools = if cfg.claude.allowed_tools.is_empty() {
        String::new()
    } else {
        format!(", allowed tools: {}", cfg.claude.allowed_tools.join(" "))
    };
    println!(
        "claude      --permission-mode {}{tools}",
        cfg.claude.permission_mode
    );

    println!(
        "limits      {} live sessions, idle processes closed after {} min",
        cfg.max_sessions, cfg.idle_minutes
    );

    let agents = reg.agents().await?;
    println!("\nagents ({})", agents.len());
    for summary in &agents {
        let detail = reg.agent(&summary.id).await;
        println!(
            "  {}  {:?}  {}{}",
            summary.id,
            summary.name,
            summary.runtime.as_str(),
            if summary.adopted() {
                ""
            } else {
                "  (not adopted)"
            }
        );
        println!("    path      {}", summary.path.display());
        let detail = match detail {
            Ok(d) => d,
            Err(e) => {
                println!("    error     {e:#}");
                continue;
            }
        };
        if summary.runtime == RuntimeKind::Generic {
            println!("    runner    none (generic runtime: the gateway cannot start it)");
        }
        println!("    model     {}", model_line(detail.model.as_ref()));
        if detail.workdir != Path::new(".") {
            println!("    workdir   {}", detail.workdir.display());
        }
        if detail.channels.is_empty() {
            println!("    channels  none");
        }
        for ch in &detail.channels {
            println!("    channel   {}", channel_line(ch, &detail.secrets));
        }
        for issue in &summary.issues {
            let sev = match issue.severity {
                Severity::Warning => "warning",
                Severity::Error => "error",
            };
            println!("    {sev:<9} {} ({})", issue.message, issue.code);
        }
    }

    println!("\nruntimes");
    let (claude, pi) = tokio::join!(
        runtime::probe("claude", CLAUDE_FLAGS),
        runtime::probe("pi", PI_FLAGS)
    );
    for p in [claude, pi] {
        print_probe(&p);
    }
    Ok(())
}

fn env_file_line(p: &Path) -> String {
    match std::fs::metadata(p) {
        Ok(m) => {
            let mode = m.permissions().mode() & 0o777;
            if mode & 0o077 != 0 {
                format!(
                    "{} (mode {mode:o}: run `chmod 600` on it, it holds tokens)",
                    p.display()
                )
            } else {
                format!("{} (mode {mode:o})", p.display())
            }
        }
        Err(_) => format!("{} (missing)", p.display()),
    }
}

fn model_line(m: Option<&ModelSpec>) -> String {
    let Some(m) = m.filter(|m| m.id.is_some() || m.thinking.is_some()) else {
        return "runtime default".into();
    };
    let mut s = match (&m.provider, &m.id) {
        (Some(p), Some(id)) => format!("{p}/{id}"),
        (None, Some(id)) => id.clone(),
        (_, None) => "runtime default".into(),
    };
    if let Some(t) = m.thinking {
        s.push_str(&format!(
            ", thinking {}",
            serde_json::to_value(t)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default()
        ));
    }
    s
}

fn channel_line(ch: &ChannelBinding, secrets: &[agesk_protocol::SecretCheck]) -> String {
    let state = if ch.enabled() { "enabled" } else { "disabled" };
    match ch {
        ChannelBinding::Telegram(t) => {
            let token = match &t.bot_token {
                Some(r) => {
                    let status = secrets
                        .iter()
                        .find(|s| &s.reference == r)
                        .map(|s| match s.status {
                            SecretStatus::Present => "present",
                            SecretStatus::Missing => "MISSING in env file",
                            SecretStatus::Unknown => "unknown",
                        })
                        .unwrap_or("unknown");
                    format!("{r} ({status})")
                }
                None => "no bot_token".into(),
            };
            let users = match t.allowed_user_ids.len() {
                0 => "no allowed users (nobody is served)".to_owned(),
                1 => "1 allowed user".to_owned(),
                n => format!("{n} allowed users"),
            };
            let groups = if t.allow_groups {
                "groups allowed"
            } else {
                "no groups"
            };
            format!("telegram {state}, {token}, {users}, {groups}")
        }
        ChannelBinding::Native(n) => format!(
            "native {state}, {} client(s) (not served yet)",
            n.allowed_clients.len()
        ),
        ChannelBinding::Other(o) => format!("{} {state} (unknown kind, ignored)", o.kind),
    }
}

fn print_probe(p: &Probe) {
    let path = p
        .path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "-".into());
    println!(
        "  {:<7} {}  {}",
        p.program,
        p.version.as_deref().unwrap_or("?"),
        path
    );
    if let Some(e) = &p.error {
        println!("          error: {e}");
    } else if p.missing_flags.is_empty() {
        println!("          flags ok");
    } else {
        println!(
            "          missing flags: {} (update the CLI)",
            p.missing_flags.join(" ")
        );
    }
}
