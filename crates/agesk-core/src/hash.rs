//! Content hashes: file revisions and folder fingerprints (skill drift).

use agesk_protocol::Rev;
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::Path;

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// The revision of some content: its SHA-256, hex.
pub fn rev_of(bytes: &[u8]) -> Rev {
    Rev(hex(&Sha256::digest(bytes)))
}

/// The revision of a file, or [`Rev::absent`] when it does not exist.
pub fn rev_of_file(path: &Path) -> io::Result<Rev> {
    match fs::read(path) {
        Ok(bytes) => Ok(rev_of(&bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Rev::absent()),
        Err(e) => Err(e),
    }
}

/// A short stable hash of a string (history folder names).
pub fn short_hash(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes())[..8])
}

/// Files a folder fingerprint ignores.
fn ignored(name: &str) -> bool {
    name == ".DS_Store"
}

/// A fingerprint of a folder's tree: relative paths, file contents and symlink targets,
/// in sorted order. Two folders with the same files have the same fingerprint.
/// Symlinks inside are hashed by their target text, never followed.
pub fn hash_dir(dir: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut stack = vec![dir.to_path_buf()];
    let mut entries = Vec::new();
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d)? {
            let entry = entry?;
            let name = entry.file_name();
            if ignored(&name.to_string_lossy()) {
                continue;
            }
            let path = entry.path();
            let ty = entry.file_type()?;
            if ty.is_dir() {
                stack.push(path.clone());
            }
            entries.push((path, ty));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (path, ty) in entries {
        let rel = path.strip_prefix(dir).unwrap_or(&path);
        hasher.update(rel.to_string_lossy().as_bytes());
        hasher.update([0]);
        if ty.is_symlink() {
            hasher.update(b"L");
            hasher.update(fs::read_link(&path)?.to_string_lossy().as_bytes());
        } else if ty.is_file() {
            hasher.update(b"F");
            hasher.update(fs::read(&path)?);
        } else {
            hasher.update(b"D");
        }
        hasher.update([0]);
    }
    Ok(hex(&hasher.finalize()))
}
