//! `agesk-gateway run`: serves every agent with an enabled Telegram binding. SIGHUP
//! reloads agents and bindings; SIGTERM or Ctrl-C stops (runtime processes are closed,
//! sessions stay stored).

use crate::config::Config;
use crate::registry::Registry;
use crate::runner::AgentSpec;
use crate::secrets;
use crate::store::Store;
use crate::telegram::{self, BotSpec, Ctx};
use agesk_protocol::{ChannelBinding, RuntimeKind, SecretRef};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{Semaphore, watch};

/// The bots to run, and why the others are not.
async fn bots(reg: &Registry) -> Result<Vec<BotSpec>> {
    let mut specs: Vec<(BotSpec, SecretRef)> = Vec::new();
    for summary in reg.agents().await? {
        let detail = match reg.agent(&summary.id).await {
            Ok(d) => d,
            Err(e) => {
                log!("agent {}: {e:#}", summary.id);
                continue;
            }
        };
        for ch in &detail.channels {
            let ChannelBinding::Telegram(t) = ch else {
                continue;
            };
            if !t.enabled {
                continue;
            }
            let id = &summary.id;
            if !matches!(summary.runtime, RuntimeKind::Pi | RuntimeKind::ClaudeCode) {
                log!(
                    "agent {id}: telegram skipped (runtime {} cannot run here)",
                    summary.runtime.as_str()
                );
                continue;
            }
            if !summary.adopted() {
                log!("agent {id}: telegram skipped (agent not adopted)");
                continue;
            }
            let Some(reference) = &t.bot_token else {
                log!("agent {id}: telegram skipped (no bot_token)");
                continue;
            };
            if t.allowed_user_ids.is_empty() {
                log!(
                    "agent {id}: telegram skipped (allowed_user_ids is empty, so nobody would be served)"
                );
                continue;
            }
            let token = match secrets::resolve(reg.env_file(), reference) {
                Ok(s) => s,
                Err(e) => {
                    log!("agent {id}: telegram skipped ({e:#})");
                    continue;
                }
            };
            specs.push((
                BotSpec {
                    agent: AgentSpec::from_detail(&detail),
                    token,
                    allowed_users: t.allowed_user_ids.iter().copied().collect(),
                    allow_groups: t.allow_groups,
                },
                reference.clone(),
            ));
        }
    }
    // One bot per agent: a token shared by several agents runs for none of them.
    let mut count: HashMap<String, usize> = HashMap::new();
    for (s, _) in &specs {
        *count.entry(s.token.expose().to_owned()).or_default() += 1;
    }
    let mut out = Vec::new();
    for (s, r) in specs {
        if count[s.token.expose()] > 1 {
            log!(
                "agent {}: telegram skipped ({r} is used by more than one agent)",
                s.agent.id
            );
        } else {
            out.push(s);
        }
    }
    Ok(out)
}

pub async fn run(mut cfg: Config) -> Result<()> {
    Registry::open(&cfg)
        .await?
        .fill_claude_choices(&mut cfg)
        .await;
    let mut hup = signal(SignalKind::hangup())?;
    let mut term = signal(SignalKind::terminate())?;
    let store = Store::open(&cfg.database)?;
    let ctx = Arc::new(Ctx {
        store,
        turns: Arc::new(Semaphore::new(cfg.max_sessions)),
        cfg,
    });
    loop {
        let reg = Registry::open(&ctx.cfg).await?;
        let specs = bots(&reg).await?;
        if specs.is_empty() {
            log!("no Telegram bot to run (see `agesk-gateway check`); waiting for SIGHUP");
        }
        let (stop_tx, stop_rx) = watch::channel(false);
        let handles: Vec<_> = specs
            .into_iter()
            .map(|s| tokio::spawn(telegram::run_bot(ctx.clone(), s, stop_rx.clone())))
            .collect();
        let reload = tokio::select! {
            _ = hup.recv() => true,
            _ = term.recv() => false,
            _ = tokio::signal::ctrl_c() => false,
        };
        log!(
            "{}",
            if reload {
                "SIGHUP: reloading agents"
            } else {
                "stopping"
            }
        );
        let _ = stop_tx.send(true);
        for h in handles {
            let _ = h.await;
        }
        if !reload {
            return Ok(());
        }
    }
}
