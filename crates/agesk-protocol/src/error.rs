//! The service's error type, serializable so a remote service can return it as is.

use crate::dto::Issue;
use crate::ids::Rev;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// Every failure of `AgeskService`. `code` (the tag) is stable; messages are for people.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum AgeskError {
    /// `what` is the kind of thing (`agent`, `skill`, `persona`, `config`), `id` its id.
    NotFound {
        what: String,
        id: String,
    },
    /// The file changed since the client read it. Reload, or overwrite with `current_rev`.
    Conflict {
        path: PathBuf,
        current_rev: Rev,
    },
    /// The path resolves outside every writable root.
    OutsideRoot {
        path: PathBuf,
    },
    /// The target is read-only: a root without `writable`, or a skill managed by the `skills` CLI.
    ReadOnly {
        path: PathBuf,
        reason: String,
    },
    /// The input or the file on disk is invalid.
    Invalid {
        issues: Vec<Issue>,
    },
    /// The file may hold secrets; agesk does not read it.
    Secret {
        path: PathBuf,
    },
    Io {
        path: PathBuf,
        cause: String,
    },
    Unsupported {
        what: String,
    },
    Internal {
        message: String,
    },
}

impl fmt::Display for AgeskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AgeskError::NotFound { what, id } => write!(f, "{what} {id:?} not found"),
            AgeskError::Conflict { path, .. } => {
                write!(f, "{} changed on disk since it was read", path.display())
            }
            AgeskError::OutsideRoot { path } => {
                write!(f, "{} is outside every writable root", path.display())
            }
            AgeskError::ReadOnly { path, reason } => {
                write!(f, "{} is read-only: {reason}", path.display())
            }
            AgeskError::Invalid { issues } => {
                write!(f, "invalid: ")?;
                for (i, issue) in issues.iter().enumerate() {
                    if i > 0 {
                        write!(f, "; ")?;
                    }
                    write!(f, "{}", issue.message)?;
                }
                Ok(())
            }
            AgeskError::Secret { path } => {
                write!(f, "{} may contain secrets and is not read", path.display())
            }
            AgeskError::Io { path, cause } => write!(f, "{}: {cause}", path.display()),
            AgeskError::Unsupported { what } => write!(f, "not supported: {what}"),
            AgeskError::Internal { message } => write!(f, "internal error: {message}"),
        }
    }
}

impl std::error::Error for AgeskError {}
