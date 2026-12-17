//! One conversation with one agent: its runner and the universal commands. Used by the
//! terminal chat and by every channel.

use crate::runner::{AgentSpec, AnyRunner, Runner, thinking_name};
use agesk_protocol::Command;
use anyhow::Result;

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

pub struct Conversation {
    pub agent: AgentSpec,
    pub runner: AnyRunner,
    queue: Vec<String>,
}

impl Conversation {
    pub fn new(agent: AgentSpec, runner: AnyRunner) -> Self {
        Self {
            agent,
            runner,
            queue: Vec::new(),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.runner.is_busy()
    }

    /// Sends user text: a new turn, or, while one runs, held until it settles.
    pub async fn send(&mut self, text: &str) -> Result<Sent> {
        if self.runner.is_busy() {
            self.queue.push(text.to_owned());
            return Ok(Sent::Queued);
        }
        self.runner.prompt(text).await?;
        Ok(Sent::Started)
    }

    /// Call on `Settled`: starts a turn with the held messages, if any. `true` when one
    /// started.
    pub async fn settled(&mut self) -> Result<bool> {
        if self.queue.is_empty() || self.runner.is_busy() {
            return Ok(false);
        }
        let text = std::mem::take(&mut self.queue).join("\n\n");
        self.runner.prompt(&text).await?;
        Ok(true)
    }

    pub async fn command(&mut self, cmd: Command) -> Result<Reply> {
        Ok(match cmd {
            Command::NewSession => {
                self.runner.new_session().await?;
                Reply::Text("New session started.".into())
            }
            Command::Stop => {
                let dropped = std::mem::take(&mut self.queue).len();
                if dropped > 0 && !self.runner.is_busy() {
                    return Ok(Reply::Text(format!("Dropped {dropped} queued message(s).")));
                }
                if self.runner.is_busy() {
                    self.runner.abort().await?;
                    Reply::Text("Stopped.".into())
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
                Reply::Text(format!(
                    "agent     {} ({})\n{s}",
                    self.agent.id, self.agent.name
                ))
            }
            Command::ListSessions | Command::Switch { .. } => {
                Reply::Text("Sessions are not stored yet.".into())
            }
            Command::ListAgents | Command::SwitchAgent { .. } => {
                Reply::Text("This chat is bound to one agent.".into())
            }
            Command::Unknown => Reply::Text("Unknown command.".into()),
        })
    }

    /// Stops the running turn only (queued messages stay).
    pub async fn runner_abort(&mut self) -> Result<()> {
        self.runner.abort().await
    }

    pub async fn shutdown(&mut self) {
        self.runner.shutdown().await;
    }
}
