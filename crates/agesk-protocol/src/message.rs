//! Messages between channels and the gateway. Defined now, carried by `agesk-gateway` later.

use crate::PROTOCOL_VERSION;
use crate::conversation::ConversationKey;
use crate::ids::{AgentId, SessionId, TurnId};
use serde::{Deserialize, Serialize};

/// Every network message: `{ "v": 1, "type": "...", ... }`.
///
/// A receiver accepts `v == PROTOCOL_VERSION` (see [`Envelope::check_version`]). Within one
/// version, fields are only added (with defaults) and unknown `type`s decode as `Unknown`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envelope<T> {
    pub v: u16,
    #[serde(flatten)]
    pub body: T,
}

impl<T> Envelope<T> {
    pub fn new(body: T) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            body,
        }
    }

    /// `Err(v)` when the sender speaks a protocol version this build does not.
    pub fn check_version(&self) -> Result<(), u16> {
        if self.v == PROTOCOL_VERSION {
            Ok(())
        } else {
            Err(self.v)
        }
    }
}

/// A file attached to a message, uploaded to the gateway first and referenced by id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub mime: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// From a channel to the gateway: what a user said.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InboundMessage {
    pub key: ConversationKey,
    /// `None`: the agent the conversation is currently bound to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentId>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Chosen by the client; the gateway ignores a repeat (idempotency) and acknowledges it again.
    pub client_msg_id: String,
}

/// From the gateway to a channel, streamed during a turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutboundEvent {
    /// The message with `client_msg_id` was accepted and became `turn`.
    Ack {
        client_msg_id: String,
        turn: TurnId,
    },
    TurnStarted {
        turn: TurnId,
        agent: AgentId,
    },
    TextDelta {
        turn: TurnId,
        text: String,
    },
    /// Only the sanitized tool name: never its arguments, results or thinking.
    ToolActivity {
        turn: TurnId,
        tool: String,
    },
    Final {
        turn: TurnId,
        text: String,
    },
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<TurnId>,
        code: ErrorCode,
        message: String,
    },
    /// The turn is over; nothing more will come for it.
    Settled {
        turn: TurnId,
    },
    /// A type this build does not know (sent by a newer gateway). Ignore it.
    #[serde(other)]
    Unknown,
}

/// Stable error codes of [`OutboundEvent::Error`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Unauthorized,
    AgentNotFound,
    AgentBusy,
    InvalidCommand,
    RuntimeFailed,
    RateLimited,
    Timeout,
    UnsupportedVersion,
    Internal,
    #[serde(other)]
    Unknown,
}

/// Reasoning effort. Pi uses `off`..`xhigh`; Claude Code uses `low`..`max`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingLevel {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

/// Commands every channel offers (Telegram's slash commands, the chat app's menu).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    NewSession,
    ListSessions,
    Switch {
        session: SessionId,
    },
    Compact {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instructions: Option<String>,
    },
    Stop,
    SetModel {
        model: String,
    },
    SetThinking {
        level: ThinkingLevel,
    },
    Status,
    ListAgents,
    SwitchAgent {
        agent: AgentId,
    },
    /// A command this build does not know. Answer with `ErrorCode::InvalidCommand`.
    #[serde(other)]
    Unknown,
}
