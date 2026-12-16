//! Channels: the ways an agent can be talked to, and an agent's bindings to them.

use crate::secret::SecretRef;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

/// Fields agesk does not know, kept as they were so a round trip loses nothing.
pub type Extra = BTreeMap<String, serde_json::Value>;

/// A kind of channel. Serialized as its name: `"telegram"`, `"native"` or any other.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChannelKind {
    Telegram,
    /// agesk's own chat app (`agesk-chat`), over the gateway's WebSocket.
    Native,
    /// A kind this version does not know (`discord`, `slack`, `webhook`, ...).
    Other(String),
}

/// Why a channel kind name was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelKindError(pub String);

impl fmt::Display for ChannelKindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "channel kind {:?} must be non-empty and use only a-z, 0-9, '-' or '_'",
            self.0
        )
    }
}

impl std::error::Error for ChannelKindError {}

impl ChannelKind {
    pub fn parse(s: &str) -> Result<Self, ChannelKindError> {
        match s {
            "telegram" => Ok(ChannelKind::Telegram),
            "native" => Ok(ChannelKind::Native),
            other
                if !other.is_empty()
                    && other.len() <= 32
                    && other.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
                    }) =>
            {
                Ok(ChannelKind::Other(other.to_owned()))
            }
            other => Err(ChannelKindError(other.to_owned())),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            ChannelKind::Telegram => "telegram",
            ChannelKind::Native => "native",
            ChannelKind::Other(s) => s,
        }
    }
}

impl fmt::Display for ChannelKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for ChannelKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ChannelKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        ChannelKind::parse(&s).map_err(D::Error::custom)
    }
}

/// A Telegram bot bound to one agent (one bot per agent).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TelegramChannel {
    #[serde(default)]
    pub enabled: bool,
    /// Reference to the bot token (`env:NAME`). Optional while the binding is disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_token: Option<SecretRef>,
    /// Telegram user ids allowed to talk to the agent (i64: ids exceed 32 bits).
    #[serde(default)]
    pub allowed_user_ids: Vec<i64>,
    #[serde(default)]
    pub allow_groups: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

/// agesk's own chat app as a channel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NativeChannel {
    #[serde(default)]
    pub enabled: bool,
    /// Names of the client devices allowed to talk to the agent. Their tokens live in the gateway.
    #[serde(default)]
    pub allowed_clients: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A binding of a kind this version does not know, kept whole.
#[derive(Clone, Debug, PartialEq)]
pub struct OtherChannel {
    pub kind: String,
    pub enabled: bool,
    pub fields: Extra,
}

/// One `[[channels]]` entry of a manifest. Serialized as a map with a `kind` field.
///
/// Deserializes from any self-describing format (JSON, TOML), keeping unknown fields
/// and unknown kinds, so a manifest written by a newer agesk survives an older one.
#[derive(Clone, Debug, PartialEq)]
pub enum ChannelBinding {
    Telegram(TelegramChannel),
    Native(NativeChannel),
    Other(OtherChannel),
}

impl ChannelBinding {
    pub fn kind(&self) -> ChannelKind {
        match self {
            ChannelBinding::Telegram(_) => ChannelKind::Telegram,
            ChannelBinding::Native(_) => ChannelKind::Native,
            ChannelBinding::Other(o) => ChannelKind::Other(o.kind.clone()),
        }
    }

    pub fn enabled(&self) -> bool {
        match self {
            ChannelBinding::Telegram(c) => c.enabled,
            ChannelBinding::Native(c) => c.enabled,
            ChannelBinding::Other(c) => c.enabled,
        }
    }
}

impl Serialize for ChannelBinding {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error as _;
        let mut map = match self {
            ChannelBinding::Telegram(c) => to_object(c).map_err(S::Error::custom)?,
            ChannelBinding::Native(c) => to_object(c).map_err(S::Error::custom)?,
            ChannelBinding::Other(c) => {
                let mut m = serde_json::Map::new();
                for (k, v) in &c.fields {
                    m.insert(k.clone(), v.clone());
                }
                m.insert("enabled".into(), c.enabled.into());
                m
            }
        };
        map.insert("kind".into(), self.kind().as_str().into());
        serde_json::Value::Object(map).serialize(s)
    }
}

fn to_object<T: Serialize>(
    v: &T,
) -> Result<serde_json::Map<String, serde_json::Value>, serde_json::Error> {
    match serde_json::to_value(v)? {
        serde_json::Value::Object(m) => Ok(m),
        _ => Err(serde_json::Error::io(std::io::Error::other(
            "channel binding is not a map",
        ))),
    }
}

impl<'de> Deserialize<'de> for ChannelBinding {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let serde_json::Value::Object(mut map) = value else {
            return Err(D::Error::custom("a channel binding must be a table/map"));
        };
        let kind = match map.remove("kind") {
            Some(serde_json::Value::String(k)) => {
                ChannelKind::parse(&k).map_err(D::Error::custom)?
            }
            Some(_) => return Err(D::Error::custom("channel `kind` must be a string")),
            None => return Err(D::Error::custom("channel binding is missing `kind`")),
        };
        let rest = serde_json::Value::Object(map);
        Ok(match kind {
            ChannelKind::Telegram => ChannelBinding::Telegram(
                serde_json::from_value(rest)
                    .map_err(|e| D::Error::custom(format!("telegram channel: {e}")))?,
            ),
            ChannelKind::Native => ChannelBinding::Native(
                serde_json::from_value(rest)
                    .map_err(|e| D::Error::custom(format!("native channel: {e}")))?,
            ),
            ChannelKind::Other(kind) => {
                let serde_json::Value::Object(mut fields) = rest else {
                    unreachable!()
                };
                let enabled = match fields.remove("enabled") {
                    None => false,
                    Some(serde_json::Value::Bool(b)) => b,
                    Some(_) => {
                        return Err(D::Error::custom(format!(
                            "{kind} channel: `enabled` must be a boolean"
                        )));
                    }
                };
                ChannelBinding::Other(OtherChannel {
                    kind,
                    enabled,
                    fields: fields.into_iter().collect(),
                })
            }
        })
    }
}
