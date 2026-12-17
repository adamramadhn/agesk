//! Runners: one runtime conversation each (a `pi --mode rpc` or a `claude -p` stream-json
//! process). A turn starts with [`Runner::prompt`] and its [`RunnerEvent`]s end with
//! `Settled`.

mod claude;
mod pi;
mod proc;

pub use claude::ClaudeRunner;
pub use pi::PiRunner;

use crate::config::ClaudeConfig;
use agesk_protocol::{AgentDetail, ModelSpec, RuntimeKind, ThinkingLevel};
use anyhow::{Result, bail};
use std::future::Future;
use std::path::PathBuf;
use tokio::sync::mpsc;

/// What a runner reports during a turn. Thinking text and tool arguments never appear.
#[derive(Clone, Debug)]
pub enum RunnerEvent {
    TextDelta(String),
    /// A tool started (its name only).
    Tool(String),
    /// The turn's final answer text.
    Final(String),
    Error(String),
    /// The turn is over; `aborted` when /stop ended it.
    Settled {
        aborted: bool,
    },
}

pub type Events = mpsc::UnboundedSender<RunnerEvent>;

/// The runtime session a runner is on: what `/switch` and a restart resume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRef {
    /// Claude: the session uuid. Pi: the session file's path.
    pub id: String,
    /// Whether the runtime has stored it (a Claude session exists once it got a message).
    pub started: bool,
}

/// What `/model` and `/thinking` offer, and what is set now.
#[derive(Clone, Debug, Default)]
pub struct Choices {
    /// (value for `set_model`, label).
    pub models: Vec<(String, String)>,
    pub current_model: Option<String>,
    pub levels: Vec<ThinkingLevel>,
    pub current_level: Option<ThinkingLevel>,
    /// The runtime has a "default" for both (Claude: the account's model and effort).
    pub has_default: bool,
}

/// What a runner needs to know about its agent.
#[derive(Clone, Debug)]
pub struct AgentSpec {
    pub id: String,
    pub name: String,
    pub runtime: RuntimeKind,
    /// The runtime's working folder (agent folder + manifest `workdir`).
    pub cwd: PathBuf,
    /// The manifest's model; `None` = the runtime's active model.
    pub model: Option<ModelSpec>,
}

impl AgentSpec {
    pub fn from_detail(d: &AgentDetail) -> AgentSpec {
        AgentSpec {
            id: d.summary.id.to_string(),
            name: d.summary.name.clone(),
            runtime: d.summary.runtime,
            cwd: if d.workdir.as_os_str().is_empty() || d.workdir == std::path::Path::new(".") {
                d.summary.path.clone()
            } else {
                d.summary.path.join(&d.workdir)
            },
            model: d.model.clone(),
        }
    }
}

/// Model flags for `runtime`, from the manifest's model with `/model` and `/thinking`
/// overrides applied (built by `agesk_core::launch`, like "Open in Terminal").
pub fn model_args(
    runtime: RuntimeKind,
    manifest: Option<&ModelSpec>,
    model: Option<&str>,
    thinking: Option<ThinkingLevel>,
) -> Vec<String> {
    let mut m = manifest.cloned().unwrap_or_default();
    if let Some(id) = model {
        match id.split_once('/') {
            Some((p, i)) if runtime == RuntimeKind::Pi => {
                m.provider = Some(p.to_owned());
                m.id = Some(i.to_owned());
            }
            _ => {
                m.provider = None;
                m.id = Some(id.to_owned());
            }
        }
    }
    if thinking.is_some() {
        m.thinking = thinking;
    }
    agesk_core::launch::command(runtime, Some(&m), std::path::Path::new("."))
        .map(|c| c.args)
        .unwrap_or_default()
}

pub fn thinking_name(t: ThinkingLevel) -> &'static str {
    match t {
        ThinkingLevel::Off => "off",
        ThinkingLevel::Minimal => "minimal",
        ThinkingLevel::Low => "low",
        ThinkingLevel::Medium => "medium",
        ThinkingLevel::High => "high",
        ThinkingLevel::Xhigh => "xhigh",
        ThinkingLevel::Max => "max",
    }
}

pub fn parse_thinking(s: &str) -> Option<ThinkingLevel> {
    serde_json::from_value(serde_json::Value::String(s.trim().to_ascii_lowercase())).ok()
}

/// One runtime conversation.
pub trait Runner: Send {
    /// Starts a turn (or, while one runs, queues the text after it). Events follow.
    fn prompt(&mut self, text: &str) -> impl Future<Output = Result<()>> + Send;
    /// Stops the running turn; its events end with `Settled { aborted: true }`.
    fn abort(&mut self) -> impl Future<Output = Result<()>> + Send;
    /// Starts a fresh runtime session.
    fn new_session(&mut self) -> impl Future<Output = Result<()>> + Send;
    /// Continues a stored session.
    fn switch_session(&mut self, session: &SessionRef) -> impl Future<Output = Result<()>> + Send;
    /// Compacts the context. `Some(text)`: done; `None`: it runs as a turn.
    fn compact(
        &mut self,
        instructions: Option<&str>,
    ) -> impl Future<Output = Result<Option<String>>> + Send;
    /// `provider/id` or `id`.
    fn set_model(&mut self, model: &str) -> impl Future<Output = Result<()>> + Send;
    /// `None`: back to the runtime's default.
    fn set_thinking(
        &mut self,
        level: Option<ThinkingLevel>,
    ) -> impl Future<Output = Result<()>> + Send;
    /// The models and levels to offer.
    fn choices(&mut self) -> impl Future<Output = Result<Choices>> + Send;
    fn status(&mut self) -> impl Future<Output = Result<String>> + Send;
    /// The current session, once known.
    fn session(&self) -> Option<SessionRef>;
    fn is_busy(&self) -> bool;
    /// Ends the process (the session stays stored for a later resume).
    fn shutdown(&mut self) -> impl Future<Output = ()> + Send;
}

/// Either runner, chosen by the agent's runtime.
pub enum AnyRunner {
    Pi(PiRunner),
    Claude(ClaudeRunner),
}

impl AnyRunner {
    /// A runner for `agent`, resuming `session` when given. `state_dir` holds Pi's sessions.
    pub fn new(
        agent: &AgentSpec,
        claude: &ClaudeConfig,
        state_dir: &std::path::Path,
        session: Option<SessionRef>,
        events: Events,
    ) -> Result<AnyRunner> {
        Ok(match agent.runtime {
            RuntimeKind::Pi => AnyRunner::Pi(PiRunner::new(
                agent,
                state_dir.join("pi").join(&agent.id),
                session,
                events,
            )?),
            RuntimeKind::ClaudeCode => {
                AnyRunner::Claude(ClaudeRunner::new(agent, claude, session, events)?)
            }
            RuntimeKind::Generic => {
                bail!(
                    "agent {} has the generic runtime: the gateway runs only Pi and Claude Code",
                    agent.id
                )
            }
        })
    }
}

macro_rules! delegate {
    ($self:ident, $r:ident => $e:expr) => {
        match $self {
            AnyRunner::Pi($r) => $e,
            AnyRunner::Claude($r) => $e,
        }
    };
}

impl Runner for AnyRunner {
    async fn prompt(&mut self, text: &str) -> Result<()> {
        delegate!(self, r => r.prompt(text).await)
    }
    async fn abort(&mut self) -> Result<()> {
        delegate!(self, r => r.abort().await)
    }
    async fn new_session(&mut self) -> Result<()> {
        delegate!(self, r => r.new_session().await)
    }
    async fn switch_session(&mut self, session: &SessionRef) -> Result<()> {
        delegate!(self, r => r.switch_session(session).await)
    }
    async fn compact(&mut self, instructions: Option<&str>) -> Result<Option<String>> {
        delegate!(self, r => r.compact(instructions).await)
    }
    async fn set_model(&mut self, model: &str) -> Result<()> {
        delegate!(self, r => r.set_model(model).await)
    }
    async fn set_thinking(&mut self, level: Option<ThinkingLevel>) -> Result<()> {
        delegate!(self, r => r.set_thinking(level).await)
    }
    async fn choices(&mut self) -> Result<Choices> {
        delegate!(self, r => r.choices().await)
    }
    async fn status(&mut self) -> Result<String> {
        delegate!(self, r => r.status().await)
    }
    fn session(&self) -> Option<SessionRef> {
        delegate!(self, r => r.session())
    }
    fn is_busy(&self) -> bool {
        delegate!(self, r => r.is_busy())
    }
    async fn shutdown(&mut self) {
        delegate!(self, r => r.shutdown().await)
    }
}
