//! References to secrets. A secret's value never appears in any agesk type.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Where a secret lives, never the secret itself: `env:NAME` or `keychain:name`.
///
/// Parsing rejects anything without a known scheme, so a token pasted by mistake
/// into a manifest or a form is refused instead of being stored.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum SecretRef {
    /// An environment variable of the process that resolves it (the gateway).
    Env(String),
    /// A generic-password item of the macOS keychain, by service name. agesk only checks
    /// that the item exists; it never reads the password.
    Keychain(String),
}

/// Why a secret reference was rejected. Never carries the rejected text: it may be a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretRefError {
    /// No `env:` / `keychain:` prefix. The input may be a raw secret.
    NotAReference,
    /// The name after the scheme is empty or has characters the scheme does not allow.
    BadName,
}

impl fmt::Display for SecretRefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretRefError::NotAReference => write!(
                f,
                "expected a reference such as env:TELEGRAM_BOT_TOKEN or keychain:name, never the secret itself"
            ),
            SecretRefError::BadName => write!(
                f,
                "env names use A-Z, a-z, 0-9 and '_' and do not start with a digit; keychain names use no spaces or ':'"
            ),
        }
    }
}

impl std::error::Error for SecretRefError {}

fn valid_env_name(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn valid_keychain_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_ascii_graphic() && c != ':')
}

impl FromStr for SecretRef {
    type Err = SecretRefError;
    fn from_str(s: &str) -> Result<Self, SecretRefError> {
        if let Some(name) = s.strip_prefix("env:") {
            return if valid_env_name(name) {
                Ok(SecretRef::Env(name.to_owned()))
            } else {
                Err(SecretRefError::BadName)
            };
        }
        if let Some(name) = s.strip_prefix("keychain:") {
            return if valid_keychain_name(name) {
                Ok(SecretRef::Keychain(name.to_owned()))
            } else {
                Err(SecretRefError::BadName)
            };
        }
        Err(SecretRefError::NotAReference)
    }
}

impl TryFrom<String> for SecretRef {
    type Error = SecretRefError;
    fn try_from(s: String) -> Result<Self, SecretRefError> {
        s.parse()
    }
}

impl From<SecretRef> for String {
    fn from(r: SecretRef) -> String {
        r.to_string()
    }
}

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretRef::Env(n) => write!(f, "env:{n}"),
            SecretRef::Keychain(n) => write!(f, "keychain:{n}"),
        }
    }
}

/// Whether a reference can be resolved where it was checked. Only the name is looked up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretStatus {
    /// The name exists in the declared source (e.g. the gateway's env file).
    Present,
    /// The declared source exists and does not have the name.
    Missing,
    /// No source to check on this machine (e.g. the gateway runs elsewhere).
    Unknown,
}
