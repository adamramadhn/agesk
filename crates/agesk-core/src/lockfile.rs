//! The `skills` CLI's lock file (`~/.agents/.skill-lock.json`).
//!
//! Skills listed there are installed and updated by that CLI. agesk links them into
//! agents but never edits, moves or deletes them.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

/// The names of the skills the lock file lists (`skills` keys). A missing file lists none.
pub fn managed_skills(lock: &Path) -> io::Result<BTreeSet<String>> {
    let text = match fs::read_to_string(lock) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(BTreeSet::new()),
        Err(e) => return Err(e),
    };
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(value
        .get("skills")
        .and_then(|s| s.as_object())
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default())
}

/// The lock file of a library folder: `<library>/../.skill-lock.json` (`~/.agents/skills` →
/// `~/.agents/.skill-lock.json`).
pub fn lock_path_for(library: &Path) -> Option<std::path::PathBuf> {
    library.parent().map(|p| p.join(".skill-lock.json"))
}
