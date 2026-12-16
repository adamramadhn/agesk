//! Identifiers. Agent and skill ids are validated slugs; the others are opaque.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Longest agent or skill id (the Agent Skills limit for `name`).
pub const MAX_SLUG_LEN: usize = 64;

/// Why a slug was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlugError {
    Empty,
    TooLong(usize),
    InvalidChar(char),
    BadHyphen,
}

impl fmt::Display for SlugError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SlugError::Empty => write!(f, "must not be empty"),
            SlugError::TooLong(n) => write!(f, "is {n} characters, the limit is {MAX_SLUG_LEN}"),
            SlugError::InvalidChar(c) => {
                write!(f, "contains {c:?}; only a-z, 0-9 and '-' are allowed")
            }
            SlugError::BadHyphen => write!(f, "must not start or end with '-' or contain '--'"),
        }
    }
}

impl std::error::Error for SlugError {}

/// Checks a kebab-case slug: `^[a-z0-9]+(-[a-z0-9]+)*$`, at most [`MAX_SLUG_LEN`] characters.
pub fn validate_slug(s: &str) -> Result<(), SlugError> {
    if s.is_empty() {
        return Err(SlugError::Empty);
    }
    if s.len() > MAX_SLUG_LEN {
        return Err(SlugError::TooLong(s.len()));
    }
    if let Some(c) = s
        .chars()
        .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-'))
    {
        return Err(SlugError::InvalidChar(c));
    }
    if s.starts_with('-') || s.ends_with('-') || s.contains("--") {
        return Err(SlugError::BadHyphen);
    }
    Ok(())
}

macro_rules! slug_id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Result<Self, SlugError> {
                let s = s.into();
                validate_slug(&s)?;
                Ok(Self(s))
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = SlugError;
            fn try_from(s: String) -> Result<Self, SlugError> {
                Self::new(s)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

slug_id!(
    /// An agent's id: kebab-case, unique across every root.
    AgentId
);
slug_id!(
    /// A skill's id: its `name` (kebab-case), which should equal its folder's name.
    SkillId
);

macro_rules! opaque_id {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn new(s: impl Into<String>) -> Self {
                Self(s.into())
            }
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

opaque_id!(
    /// A persona file of an agent, as the service names it (its path relative to the agent, e.g. `AGENTS.md`).
    PersonaFileId
);
opaque_id!(
    /// A runtime config file of an agent, relative to the agent (e.g. `.claude/settings.json`).
    ConfigFileId
);
opaque_id!(
    /// A runtime session, as the gateway names it.
    SessionId
);
opaque_id!(
    /// One turn (a request and its streamed answer) within a session.
    TurnId
);

/// The revision of a file: a content hash computed by `agesk-core`. Opaque here.
///
/// Writes carry the `Rev` the client last read; the service refuses the write with
/// [`crate::AgeskError::Conflict`] when the file changed since.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Rev(pub String);

impl Rev {
    /// The revision of a file that does not exist yet (a create).
    pub fn absent() -> Self {
        Rev(String::new())
    }
    pub fn is_absent(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for Rev {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_empty() {
            "<absent>"
        } else {
            &self.0
        })
    }
}
