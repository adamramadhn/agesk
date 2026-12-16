//! Validation across agents: channel bindings and their secret references.

use crate::envfile;
use agesk_protocol::{
    AgentId, ChannelBinding, Issue, SecretRef, SecretStatus, Severity, issue_code,
};
use std::collections::{BTreeMap, BTreeSet};

fn issue(severity: Severity, code: &str, message: String) -> Issue {
    Issue {
        severity,
        code: code.into(),
        message,
        path: None,
    }
}

/// Issues of every agent's channels, keyed by agent.
///
/// - an enabled Telegram binding needs a `bot_token` reference;
/// - a bot token may serve one enabled binding only (one bot per agent: a token can be
///   polled by one process);
/// - an enabled binding with nobody allowed is a warning;
/// - a reference missing from the gateway's env file is a warning.
pub fn channel_issues(
    agents: &[(AgentId, Vec<ChannelBinding>)],
    env_names: Option<&BTreeSet<String>>,
) -> BTreeMap<AgentId, Vec<Issue>> {
    let mut out: BTreeMap<AgentId, Vec<Issue>> = BTreeMap::new();
    let mut by_token: BTreeMap<SecretRef, Vec<AgentId>> = BTreeMap::new();

    for (id, channels) in agents {
        for ch in channels {
            match ch {
                ChannelBinding::Telegram(t) if t.enabled => {
                    match &t.bot_token {
                        None => out.entry(id.clone()).or_default().push(issue(
                            Severity::Error,
                            issue_code::CHANNEL_TOKEN_MISSING,
                            "the enabled Telegram channel has no bot_token reference".into(),
                        )),
                        Some(r) => {
                            by_token.entry(r.clone()).or_default().push(id.clone());
                            if envfile::status(r, env_names) == SecretStatus::Missing {
                                out.entry(id.clone()).or_default().push(issue(
                                    Severity::Warning,
                                    issue_code::SECRET_UNRESOLVED,
                                    format!("{r} is not defined in the gateway's env file"),
                                ));
                            }
                        }
                    }
                    if t.allowed_user_ids.is_empty() {
                        out.entry(id.clone()).or_default().push(issue(
                            Severity::Warning,
                            issue_code::CHANNEL_NO_ALLOWED_USERS,
                            "the enabled Telegram channel allows no user ids, so nobody can talk to it".into(),
                        ));
                    }
                }
                ChannelBinding::Native(n) if n.enabled && n.allowed_clients.is_empty() => {
                    out.entry(id.clone()).or_default().push(issue(
                        Severity::Warning,
                        issue_code::CHANNEL_NO_ALLOWED_USERS,
                        "the enabled native channel allows no clients".into(),
                    ));
                }
                _ => {}
            }
        }
    }

    for (token, users) in by_token {
        if users.len() > 1 {
            let names: Vec<String> = users.iter().map(|u| u.to_string()).collect();
            for u in &users {
                let list = out.entry(u.clone()).or_default();
                if !list.iter().any(|i| {
                    i.code == issue_code::CHANNEL_TOKEN_SHARED
                        && i.message.contains(&token.to_string())
                }) {
                    list.push(issue(
                        Severity::Error,
                        issue_code::CHANNEL_TOKEN_SHARED,
                        format!("{token} is used by more than one enabled Telegram channel ({}); one bot serves one agent", names.join(", ")),
                    ));
                }
            }
        }
    }
    out
}
