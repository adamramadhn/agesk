//! Which files agesk never reads, and which it may show.
//!
//! Fail closed: a name that *might* hold a secret is treated as one. Such files are
//! listed by name only; their bytes are never read.

use agesk_protocol::{DocFormat, Sensitivity};
use std::path::{Component, Path};

/// Folder names whose whole subtree is secret or irrelevant (sessions, OAuth state).
const SECRET_DIRS: &[&str] = &["sessions", "mcp-oauth", "pairing", ".ssh", ".gnupg"];

/// Exact file names that hold credentials.
const SECRET_FILES: &[&str] = &[
    ".netrc",
    ".npmrc",
    ".pypirc",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    ".git-credentials",
];

/// Words that mark a file name as secret wherever they appear.
const SECRET_WORDS: &[&str] = &[
    "cred", "secret", "token", "password", "passwd", "apikey", "api_key", "api-key",
];

const SECRET_EXTS: &[&str] = &[
    "pem", "key", "p12", "pfx", "keystore", "jks", "db", "sqlite", "sqlite3", "db-wal", "db-shm",
];

fn secret_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower == ".env" || lower.starts_with(".env.") || lower.ends_with(".env") {
        return true;
    }
    if lower == "auth.json" || lower.starts_with("auth.json.") {
        return true;
    }
    if SECRET_FILES.contains(&lower.as_str()) {
        return true;
    }
    if SECRET_WORDS.iter().any(|w| lower.contains(w)) {
        return true;
    }
    if let Some((_, ext)) = lower.rsplit_once('.')
        && SECRET_EXTS.contains(&ext)
    {
        return true;
    }
    lower.ends_with(".db-wal") || lower.ends_with(".db-shm") || lower.contains(".sqlite")
}

/// Whether a path (relative to an agent folder or absolute) may hold secrets.
pub fn is_secret_path(path: &Path) -> bool {
    let comps: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if comps.iter().any(|c| SECRET_DIRS.contains(&c.as_str())) {
        return true;
    }
    if comps
        .windows(2)
        .any(|w| w[0] == ".pi-gateway" && w[1] == "config.yaml")
    {
        return true;
    }
    comps.last().is_some_and(|n| secret_name(n))
}

pub fn sensitivity(path: &Path) -> Sensitivity {
    if is_secret_path(path) {
        Sensitivity::Secret
    } else {
        Sensitivity::Normal
    }
}

/// The format a file is shown in, or `None` when agesk does not show its content
/// (unknown extension or a secret).
pub fn viewable_format(path: &Path) -> Option<DocFormat> {
    if is_secret_path(path) {
        return None;
    }
    let ext = path.extension()?.to_string_lossy().to_ascii_lowercase();
    Some(match ext.as_str() {
        "md" | "markdown" => DocFormat::Markdown,
        "json" | "jsonc" => DocFormat::Json,
        "toml" => DocFormat::Toml,
        "yaml" | "yml" => DocFormat::Yaml,
        "txt" => DocFormat::Text,
        _ => return None,
    })
}
