//! `agesk-protocol`: every type that crosses a service or network boundary.
//!
//! Rules (checked by `scripts/check-deps.sh`): no nsh, no tokio, no IO.
//! Everything here is plain data with serde (JSON on the wire).

pub mod channel;
pub mod conversation;
pub mod dto;
pub mod error;
pub mod ids;
pub mod message;
pub mod secret;

pub use channel::*;
pub use conversation::*;
pub use dto::*;
pub use error::*;
pub use ids::*;
pub use message::*;
pub use secret::*;

/// Version of the wire protocol carried in every [`Envelope`]'s `v`.
pub const PROTOCOL_VERSION: u16 = 1;
