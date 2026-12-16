//! Secret reference status, checked against the gateway's env file.
//!
//! Only variable *names* are kept; each value is dropped as soon as its line is split.

use agesk_protocol::{SecretRef, SecretStatus};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

/// The variable names an env file (`NAME=value`, `export NAME=value`, `# comments`) defines.
/// `None` when the file does not exist.
pub fn env_names(path: &Path) -> io::Result<Option<BTreeSet<String>>> {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        if let Some((name, _value)) = line.split_once('=') {
            let name = name.trim();
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                names.insert(name.to_owned());
            }
        }
    }
    Ok(Some(names))
}

/// The status of a reference given the names of the declared source (`None`: no source here).
pub fn status(reference: &SecretRef, names: Option<&BTreeSet<String>>) -> SecretStatus {
    match (reference, names) {
        (SecretRef::Env(name), Some(names)) => {
            if names.contains(name) {
                SecretStatus::Present
            } else {
                SecretStatus::Missing
            }
        }
        _ => SecretStatus::Unknown,
    }
}
