//! Registered roots and the write boundary.
//!
//! agesk writes only inside roots marked `writable` and inside its own data folder.
//! Every path is checked after canonicalization, so `..`, symlinks and `/private/var`
//! aliases cannot lead a write outside.

use agesk_protocol::{AgeskError, RuntimeKind};
use std::io;
use std::path::{Component, Path, PathBuf};

/// A folder agesk scans for agents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub path: PathBuf,
    /// The runtime to try first when detecting agents in this root.
    pub runtime: Option<RuntimeKind>,
    pub writable: bool,
}

/// The canonical roots and data folder. Build once per scan with [`Roots::new`].
#[derive(Clone, Debug)]
pub struct Roots {
    roots: Vec<Root>,
    data_dir: PathBuf,
}

fn io_err(path: &Path, e: io::Error) -> AgeskError {
    AgeskError::Io {
        path: path.to_path_buf(),
        cause: e.to_string(),
    }
}

/// `..` or a relative path: refused before touching the disk.
fn reject_unsafe(path: &Path) -> Result<(), AgeskError> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(AgeskError::OutsideRoot {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

impl Roots {
    /// Canonicalizes every root (which must exist) and the data folder (created if missing).
    pub fn new(roots: Vec<Root>, data_dir: &Path) -> Result<Self, AgeskError> {
        std::fs::create_dir_all(data_dir).map_err(|e| io_err(data_dir, e))?;
        let data_dir = data_dir.canonicalize().map_err(|e| io_err(data_dir, e))?;
        let roots = roots
            .into_iter()
            .map(|r| {
                let path = r.path.canonicalize().map_err(|e| io_err(&r.path, e))?;
                Ok(Root { path, ..r })
            })
            .collect::<Result<Vec<_>, AgeskError>>()?;
        Ok(Self { roots, data_dir })
    }

    pub fn roots(&self) -> &[Root] {
        &self.roots
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// The innermost root containing a canonical path.
    pub fn root_of(&self, canonical: &Path) -> Option<&Root> {
        self.roots
            .iter()
            .filter(|r| canonical.starts_with(&r.path))
            .max_by_key(|r| r.path.components().count())
    }

    /// Whether a canonical path may be written: inside a writable root or the data folder.
    pub fn is_writable(&self, canonical: &Path) -> bool {
        canonical.starts_with(&self.data_dir) || self.root_of(canonical).is_some_and(|r| r.writable)
    }

    /// Whether a canonical path is inside any root (readable) or the data folder.
    pub fn is_inside(&self, canonical: &Path) -> bool {
        canonical.starts_with(&self.data_dir) || self.root_of(canonical).is_some()
    }

    fn check(&self, original: &Path, resolved: PathBuf) -> Result<PathBuf, AgeskError> {
        if self.is_writable(&resolved) {
            return Ok(resolved);
        }
        if self.root_of(&resolved).is_some() {
            Err(AgeskError::ReadOnly {
                path: original.to_path_buf(),
                reason: "the root is not writable".into(),
            })
        } else {
            Err(AgeskError::OutsideRoot {
                path: original.to_path_buf(),
            })
        }
    }

    /// Resolves a file to write *through*: an existing symlink is followed to the file it
    /// points at, which must itself be writable. A missing file resolves through its
    /// nearest existing ancestor.
    pub fn resolve_for_write(&self, path: &Path) -> Result<PathBuf, AgeskError> {
        reject_unsafe(path)?;
        let resolved = match path.canonicalize() {
            Ok(p) => p,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if path.symlink_metadata().is_ok() {
                    // A dangling symlink: refuse instead of creating its target somewhere.
                    return Err(AgeskError::Io {
                        path: path.to_path_buf(),
                        cause: "dangling symlink".into(),
                    });
                }
                self.resolve_missing(path)?
            }
            Err(e) => return Err(io_err(path, e)),
        };
        self.check(path, resolved)
    }

    /// Resolves the location of an entry itself (a symlink to create or remove, a folder
    /// to move): its parent is canonicalized, its own name is kept as it is.
    pub fn resolve_entry_for_write(&self, path: &Path) -> Result<PathBuf, AgeskError> {
        reject_unsafe(path)?;
        let name = path.file_name().ok_or_else(|| AgeskError::OutsideRoot {
            path: path.to_path_buf(),
        })?;
        let parent = path.parent().ok_or_else(|| AgeskError::OutsideRoot {
            path: path.to_path_buf(),
        })?;
        let parent = match parent.canonicalize() {
            Ok(p) => p,
            Err(e) if e.kind() == io::ErrorKind::NotFound => self.resolve_missing(parent)?,
            Err(e) => return Err(io_err(parent, e)),
        };
        self.check(path, parent.join(name))
    }

    /// The nearest existing ancestor, canonicalized, plus the missing components.
    fn resolve_missing(&self, path: &Path) -> Result<PathBuf, AgeskError> {
        let mut missing = Vec::new();
        let mut cur = path;
        loop {
            match cur.canonicalize() {
                Ok(base) => {
                    let mut out = base;
                    for c in missing.iter().rev() {
                        out.push(c);
                    }
                    return Ok(out);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if cur.symlink_metadata().is_ok() {
                        // A dangling symlink on the way: writing would create its target elsewhere.
                        return Err(AgeskError::Io {
                            path: cur.to_path_buf(),
                            cause: "dangling symlink".into(),
                        });
                    }
                    missing.push(cur.file_name().ok_or_else(|| io_err(path, e))?.to_owned());
                    cur = cur.parent().ok_or_else(|| AgeskError::OutsideRoot {
                        path: path.to_path_buf(),
                    })?;
                }
                Err(e) => return Err(io_err(cur, e)),
            }
        }
    }
}
