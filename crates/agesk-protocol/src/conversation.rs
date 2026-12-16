//! Conversation keys: which chat (and thread, and user) a message belongs to.

use crate::channel::{ChannelKind, ChannelKindError};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Identifies one conversation on one channel. The gateway routes sessions by it.
///
/// On the wire it is a JSON object. Its string form, for logs and database keys, is
/// `<channel>:<chat>:<thread>:<user>` with each segment percent-encoded (`%` and `:`
/// and control characters), and an empty segment meaning `None`:
/// `telegram:12345::678`, `native:my-macbook:main:`.
///
/// An empty `thread` or `user` is the same as `None`; [`ConversationKey::new`] normalizes it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ConversationKey {
    pub channel: ChannelKind,
    pub chat: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}

impl ConversationKey {
    pub fn new(
        channel: ChannelKind,
        chat: impl Into<String>,
        thread: Option<String>,
        user: Option<String>,
    ) -> Self {
        let none_if_empty = |s: Option<String>| s.filter(|s| !s.is_empty());
        Self {
            channel,
            chat: chat.into(),
            thread: none_if_empty(thread),
            user: none_if_empty(user),
        }
    }
}

fn encode(s: &str, out: &mut String) {
    for c in s.chars() {
        if c == '%' || c == ':' || c.is_control() {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
}

fn decode(s: &str) -> Result<String, ConversationKeyError> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3).ok_or(ConversationKeyError::BadEscape)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| ConversationKeyError::BadEscape)?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ConversationKeyError::BadEscape)
}

impl fmt::Display for ConversationKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = String::new();
        s.push_str(self.channel.as_str());
        for part in [
            Some(self.chat.as_str()),
            self.thread.as_deref(),
            self.user.as_deref(),
        ] {
            s.push(':');
            if let Some(p) = part {
                encode(p, &mut s);
            }
        }
        f.write_str(&s)
    }
}

/// Why a conversation key string was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConversationKeyError {
    /// Not exactly four `:`-separated segments.
    Segments(usize),
    Channel(ChannelKindError),
    EmptyChat,
    BadEscape,
}

impl fmt::Display for ConversationKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConversationKeyError::Segments(n) => {
                write!(f, "expected 4 ':'-separated segments, found {n}")
            }
            ConversationKeyError::Channel(e) => e.fmt(f),
            ConversationKeyError::EmptyChat => write!(f, "the chat segment must not be empty"),
            ConversationKeyError::BadEscape => write!(f, "invalid percent-escape"),
        }
    }
}

impl std::error::Error for ConversationKeyError {}

impl FromStr for ConversationKey {
    type Err = ConversationKeyError;
    fn from_str(s: &str) -> Result<Self, ConversationKeyError> {
        let parts: Vec<&str> = s.split(':').collect();
        if parts.len() != 4 {
            return Err(ConversationKeyError::Segments(parts.len()));
        }
        let channel = ChannelKind::parse(parts[0]).map_err(ConversationKeyError::Channel)?;
        let chat = decode(parts[1])?;
        if chat.is_empty() {
            return Err(ConversationKeyError::EmptyChat);
        }
        let opt = |p: &str| -> Result<Option<String>, ConversationKeyError> {
            if p.is_empty() {
                Ok(None)
            } else {
                decode(p).map(Some)
            }
        };
        Ok(ConversationKey {
            channel,
            chat,
            thread: opt(parts[2])?,
            user: opt(parts[3])?,
        })
    }
}
