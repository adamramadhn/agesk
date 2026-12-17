//! Secret reference status for `keychain:` references, checked against the macOS login
//! keychain.
//!
//! Only whether an item exists is asked: `security find-generic-password -s <name>`
//! without `-g`/`-w` never reads the password, so macOS does not prompt for access and
//! no secret reaches agesk. Its output (the item's attributes) is discarded.

use agesk_protocol::SecretStatus;

/// Whether a generic-password item with service `name` exists in the user's keychains.
/// [`SecretStatus::Unknown`] off macOS or when `security` cannot answer.
pub fn status(name: &str) -> SecretStatus {
    imp::status(name)
}

#[cfg(target_os = "macos")]
mod imp {
    use agesk_protocol::SecretStatus;
    use std::process::{Command, Stdio};

    /// `security`'s exit code when no item matches (errSecItemNotFound).
    const NOT_FOUND: i32 = 44;

    pub fn status(name: &str) -> SecretStatus {
        // `-s` takes the next argument as its value even when it starts with `-`, and no
        // shell is involved, so the name cannot become an option or a command.
        let run = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        match run.map(|s| s.code()) {
            Ok(Some(0)) => SecretStatus::Present,
            Ok(Some(NOT_FOUND)) => SecretStatus::Missing,
            _ => SecretStatus::Unknown,
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use agesk_protocol::SecretStatus;

    pub fn status(_name: &str) -> SecretStatus {
        SecretStatus::Unknown
    }
}
