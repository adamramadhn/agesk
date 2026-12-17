//! One conversation with one agent: its runner, its stored sessions and the universal
//! commands. Used by the terminal chat and by every channel.

use crate::config::Config;
use crate::runner::{AgentSpec, AnyRunner, Events, Runner, SessionRef, thinking_name};
use crate::store::{SessionRow, Store, now};
use agesk_protocol::Command;
use anyhow::Result;
use std::time::{Duration, Instant};

/// What a command produced.
pub enum Reply {
    /// Text to show.
    Text(String),
    /// A turn started (e.g. Claude's /compact); its events follow.
    Turn,
}

/// What happened to a message sent with [`Conversation::send`].
#[derive(Debug, PartialEq, Eq)]
pub enum Sent {
    Started,
    /// Held until the running turn settles.
    Queued,
}

const SESSIONS_SHOWN: usize = 15;

pub struct Conversation {
    pub agent: AgentSpec,
    runner: AnyRunner,
    store: Store,
    /// `ConversationKey` in string form.
    key: String,
    queue: Vec<String>,
    last_active: Instant,
}

impl Conversation {
    /// Opens the conversation `key` with `agent`, resuming its active session unless
    /// `fresh`.
    pub async fn open(
        cfg: &Config,
        store: Store,
        key: String,
        agent: AgentSpec,
        fresh: bool,
        events: Events,
    ) -> Result<Conversation> {
        let resume = if fresh {
            None
        } else {
            store
                .active_session(&key, &agent.id)
                .await?
                .map(|s| SessionRef {
                    id: s.runtime_session,
                    started: s.started,
                })
        };
        let runner = AnyRunner::new(&agent, &cfg.claude, &cfg.state_dir, resume, events)?;
        let mut conv = Conversation {
            agent,
            runner,
            store,
            key,
            queue: Vec::new(),
            last_active: Instant::now(),
        };
        conv.record(None).await?;
        Ok(conv)
    }

    /// The session being resumed, for a greeting: its title, if it has messages.
    pub async fn resumed(&self) -> Result<Option<SessionRow>> {
        Ok(self
            .store
            .active_session(&self.key, &self.agent.id)
            .await?
            .filter(|s| s.started))
    }

    /// Stores the runner's current session as the conversation's active one.
    async fn record(&mut self, first_text: Option<&str>) -> Result<()> {
        if let Some(s) = self.runner.session() {
            self.store
                .record_session(
                    &self.key,
                    &self.agent.id,
                    self.agent.runtime.as_str(),
                    &s.id,
                    s.started,
                    first_text,
                )
                .await?;
        }
        Ok(())
    }

    pub fn is_busy(&self) -> bool {
        self.runner.is_busy()
    }

    /// Idle and past `limit`: closes the runtime process (the session stays stored).
    /// `true` when it closed one.
    #[allow(dead_code)] // Telegram (G4)
    pub async fn close_if_idle(&mut self, limit: Duration) -> bool {
        if self.is_busy() || !self.queue.is_empty() || self.last_active.elapsed() < limit {
            return false;
        }
        self.runner.shutdown().await;
        true
    }

    async fn prompt(&mut self, text: &str) -> Result<()> {
        self.last_active = Instant::now();
        self.runner.prompt(text).await?;
        self.record(Some(text)).await
    }

    /// Sends user text: a new turn, or, while one runs, held until it settles.
    pub async fn send(&mut self, text: &str) -> Result<Sent> {
        if self.runner.is_busy() {
            self.queue.push(text.to_owned());
            return Ok(Sent::Queued);
        }
        self.prompt(text).await?;
        Ok(Sent::Started)
    }

    /// Call on `Settled`: starts a turn with the held messages, if any. `true` when one
    /// started.
    pub async fn settled(&mut self) -> Result<bool> {
        self.last_active = Instant::now();
        if self.queue.is_empty() || self.runner.is_busy() {
            return Ok(false);
        }
        let text = std::mem::take(&mut self.queue).join("\n\n");
        self.prompt(&text).await?;
        Ok(true)
    }

    pub async fn command(&mut self, cmd: Command) -> Result<Reply> {
        self.last_active = Instant::now();
        Ok(match cmd {
            Command::NewSession => {
                self.queue.clear();
                self.runner.new_session().await?;
                self.record(None).await?;
                Reply::Text("New session started.".into())
            }
            Command::Stop => {
                let dropped = std::mem::take(&mut self.queue).len();
                if self.runner.is_busy() {
                    self.runner.abort().await?;
                    Reply::Text("Stopped.".into())
                } else if dropped > 0 {
                    Reply::Text(format!("Dropped {dropped} queued message(s)."))
                } else {
                    Reply::Text("Nothing is running.".into())
                }
            }
            Command::Compact { instructions } => {
                match self.runner.compact(instructions.as_deref()).await? {
                    Some(t) => Reply::Text(t),
                    None => Reply::Turn,
                }
            }
            Command::SetModel { model } => {
                self.runner.set_model(&model).await?;
                Reply::Text(format!("Model set to {}.", model.trim()))
            }
            Command::SetThinking { level } => {
                self.runner.set_thinking(level).await?;
                Reply::Text(format!("Thinking set to {}.", thinking_name(level)))
            }
            Command::Status => {
                let s = self.runner.status().await?;
                let row = self.store.active_session(&self.key, &self.agent.id).await?;
                let n = row
                    .map(|r| format!("#{}", r.id))
                    .unwrap_or_else(|| "-".into());
                Reply::Text(format!(
                    "agent     {} ({})\nchat session {n}\n{s}",
                    self.agent.id, self.agent.name
                ))
            }
            Command::ListSessions => Reply::Text(self.list_sessions().await?),
            Command::Switch { session } => {
                let wanted = session.as_str().trim().trim_start_matches('#');
                let Ok(id) = wanted.parse::<i64>() else {
                    return Ok(Reply::Text(
                        "Use a number from /sessions, e.g. /switch 3.".into(),
                    ));
                };
                let Some(row) = self.store.session(&self.key, &self.agent.id, id).await? else {
                    return Ok(Reply::Text(format!(
                        "No session #{id} in this chat. /sessions lists them."
                    )));
                };
                self.queue.clear();
                self.runner
                    .switch_session(&SessionRef {
                        id: row.runtime_session.clone(),
                        started: row.started,
                    })
                    .await?;
                self.record(None).await?;
                Reply::Text(format!(
                    "Switched to #{id}{}",
                    row.title.map(|t| format!(" “{t}”")).unwrap_or_default()
                ))
            }
            Command::ListAgents | Command::SwitchAgent { .. } => {
                Reply::Text("This chat is bound to one agent.".into())
            }
            Command::Unknown => Reply::Text("Unknown command.".into()),
        })
    }

    async fn list_sessions(&self) -> Result<String> {
        let rows = self
            .store
            .sessions(&self.key, &self.agent.id, SESSIONS_SHOWN)
            .await?;
        let active = self
            .store
            .active_session(&self.key, &self.agent.id)
            .await?
            .map(|r| r.id);
        if rows.is_empty() {
            return Ok("No sessions yet.".into());
        }
        let t = now();
        let lines: Vec<String> = rows
            .iter()
            .map(|r| {
                format!(
                    "{} #{}  {}  {}",
                    if Some(r.id) == active { "▶" } else { " " },
                    r.id,
                    ago(t - r.last_used),
                    match (&r.title, r.started) {
                        (Some(title), _) => title.clone(),
                        (None, false) => "(empty)".into(),
                        (None, true) => "(untitled)".into(),
                    }
                )
            })
            .collect();
        Ok(format!(
            "{}\n/switch <number> continues one.",
            lines.join("\n")
        ))
    }

    /// Stops the running turn only (queued messages stay).
    pub async fn runner_abort(&mut self) -> Result<()> {
        self.runner.abort().await
    }

    pub async fn shutdown(&mut self) {
        self.runner.shutdown().await;
    }
}

fn ago(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h ago", s / 3600),
        _ => format!("{} d ago", s / 86400),
    }
}
