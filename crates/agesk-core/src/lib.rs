//! `agesk-core`: the domain of agesk, free of UI and async runtimes.
//!
//! Every write goes through [`roots::Roots`] (where may we write?) and [`fsops`]
//! (atomic, symlink-safe, revision-checked, backed up). Reading follows the
//! [`secret_policy`]: secret files are listed by name only and config values are
//! redacted by [`redact`] before anyone sees them.

pub mod adapter;
pub mod envfile;
pub mod fsops;
pub mod hash;
pub mod keychain;
pub mod launch;
pub mod lockfile;
pub mod manifest;
pub mod models;
pub mod redact;
pub mod roots;
pub mod scan;
pub mod secret_policy;
pub mod skill;
pub mod validate;

pub use agesk_protocol as protocol;
