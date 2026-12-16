//! Safe file operations: revision-checked atomic writes, backups, symlinks, copies,
//! and agesk's own trash. Every path goes through [`Roots`] first.

use crate::hash::{rev_of, short_hash};
use crate::roots::Roots;
use agesk_protocol::{AgeskError, Rev};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn io_err(path: &Path, e: io::Error) -> AgeskError {
    AgeskError::Io {
        path: path.to_path_buf(),
        cause: e.to_string(),
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Reads a UTF-8 text file with its revision. A missing file reads as `None`.
pub fn read_text(path: &Path) -> Result<Option<(String, Rev)>, AgeskError> {
    match fs::read(path) {
        Ok(bytes) => {
            let rev = rev_of(&bytes);
            let text = String::from_utf8(bytes).map_err(|_| AgeskError::Io {
                path: path.to_path_buf(),
                cause: "not UTF-8 text".into(),
            })?;
            Ok(Some((text, rev)))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err(path, e)),
    }
}

/// Previous versions of files agesk overwrote, kept in its data folder (never inside a root).
///
/// Layout: `<dir>/<hash of the original path>/<millis>-<seq>-<file name>`, plus `path.txt` naming
/// the original. The newest `keep` versions are kept.
#[derive(Clone, Debug)]
pub struct History {
    dir: PathBuf,
    keep: usize,
}

impl History {
    pub fn new(dir: impl Into<PathBuf>, keep: usize) -> Self {
        Self {
            dir: dir.into(),
            keep: keep.max(1),
        }
    }

    pub fn dir_for(&self, original: &Path) -> PathBuf {
        self.dir.join(short_hash(&original.to_string_lossy()))
    }

    /// Stores `bytes` as the newest version of `original`, then prunes old ones.
    pub fn backup(&self, original: &Path, bytes: &[u8]) -> Result<PathBuf, AgeskError> {
        let dir = self.dir_for(original);
        fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
        let marker = dir.join("path.txt");
        if !marker.exists() {
            fs::write(&marker, original.to_string_lossy().as_bytes())
                .map_err(|e| io_err(&marker, e))?;
        }
        let name = original
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // `<millis>-<seq>-<name>`: sorts by time, and by order within one millisecond.
        let millis = now_millis();
        let mut n = 0u32;
        let mut target = dir.join(format!("{millis:016}-{n:04}-{name}"));
        while target.exists() {
            n += 1;
            target = dir.join(format!("{millis:016}-{n:04}-{name}"));
        }
        fs::write(&target, bytes).map_err(|e| io_err(&target, e))?;
        self.prune(&dir)?;
        Ok(target)
    }

    /// The stored versions of `original`, newest first.
    pub fn versions(&self, original: &Path) -> Result<Vec<PathBuf>, AgeskError> {
        let dir = self.dir_for(original);
        let mut v = match fs::read_dir(&dir) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.file_name().is_some_and(|n| n != "path.txt"))
                .collect::<Vec<_>>(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(io_err(&dir, e)),
        };
        v.sort();
        v.reverse();
        Ok(v)
    }

    fn prune(&self, dir: &Path) -> Result<(), AgeskError> {
        let parent = dir.to_path_buf();
        let all = {
            let mut v: Vec<PathBuf> = fs::read_dir(&parent)
                .map_err(|e| io_err(&parent, e))?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.file_name().is_some_and(|n| n != "path.txt"))
                .collect();
            v.sort();
            v
        };
        if all.len() > self.keep {
            for old in &all[..all.len() - self.keep] {
                fs::remove_file(old).map_err(|e| io_err(old, e))?;
            }
        }
        Ok(())
    }
}

/// Where and how agesk writes: the boundary and the backup store.
#[derive(Clone, Debug)]
pub struct Writer {
    pub roots: Roots,
    pub history: History,
}

impl Writer {
    pub fn new(roots: Roots, keep_versions: usize) -> Self {
        let history = History::new(roots.data_dir().join("history"), keep_versions);
        Self { roots, history }
    }

    /// Writes `text` to `path` if its current revision is `expected`.
    ///
    /// - A symlink is followed: the file it points at is written (and must be writable),
    ///   so `CLAUDE.md -> AGENTS.md` stays a symlink.
    /// - The previous content is backed up to [`History`] first.
    /// - The write is atomic (temp file in the same folder, fsync, rename) and keeps the
    ///   file's permissions.
    ///
    /// Returns the new revision, or [`AgeskError::Conflict`] with the current one.
    pub fn write_text(&self, path: &Path, text: &str, expected: &Rev) -> Result<Rev, AgeskError> {
        let target = self.roots.resolve_for_write(path)?;
        let (current, perms) = match fs::read(&target) {
            Ok(bytes) => {
                let perms = fs::metadata(&target)
                    .map_err(|e| io_err(&target, e))?
                    .permissions();
                (Some(bytes), Some(perms))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (None, None),
            Err(e) => return Err(io_err(&target, e)),
        };
        let current_rev = current.as_deref().map(rev_of).unwrap_or_else(Rev::absent);
        if &current_rev != expected {
            return Err(AgeskError::Conflict {
                path: path.to_path_buf(),
                current_rev,
            });
        }
        if let Some(bytes) = &current {
            if bytes.as_slice() == text.as_bytes() {
                return Ok(current_rev);
            }
            self.history.backup(&target, bytes)?;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
        }
        atomic_write(&target, text.as_bytes(), perms)?;
        Ok(rev_of(text.as_bytes()))
    }

    /// Creates a folder (and its parents) inside the boundary.
    pub fn create_dir(&self, path: &Path) -> Result<PathBuf, AgeskError> {
        let target = self.roots.resolve_for_write(path)?;
        fs::create_dir_all(&target).map_err(|e| io_err(&target, e))?;
        Ok(target)
    }

    /// Creates `link` as a *relative* symlink to `target` (as the `skills` CLI does).
    /// Refuses when something already exists at `link`.
    pub fn symlink_relative(&self, link: &Path, target: &Path) -> Result<PathBuf, AgeskError> {
        let link = self.roots.resolve_entry_for_write(link)?;
        if link.symlink_metadata().is_ok() {
            return Err(AgeskError::Io {
                path: link,
                cause: "already exists".into(),
            });
        }
        let target = target.canonicalize().map_err(|e| io_err(target, e))?;
        let parent = link.parent().expect("resolved entries have a parent");
        fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
        let rel = relative_path(parent, &target);
        std::os::unix::fs::symlink(&rel, &link).map_err(|e| io_err(&link, e))?;
        Ok(link)
    }

    /// Removes a symlink (only the link; never what it points at).
    pub fn remove_symlink(&self, link: &Path) -> Result<(), AgeskError> {
        let link = self.roots.resolve_entry_for_write(link)?;
        let meta = link.symlink_metadata().map_err(|e| io_err(&link, e))?;
        if !meta.file_type().is_symlink() {
            return Err(AgeskError::Io {
                path: link,
                cause: "not a symlink".into(),
            });
        }
        fs::remove_file(&link).map_err(|e| io_err(&link, e))
    }

    /// Copies a folder tree into a new folder `dst` (which must not exist). Symlinks are
    /// recreated as symlinks; permissions are kept.
    pub fn copy_dir(&self, src: &Path, dst: &Path) -> Result<PathBuf, AgeskError> {
        let dst = self.roots.resolve_entry_for_write(dst)?;
        if dst.symlink_metadata().is_ok() {
            return Err(AgeskError::Io {
                path: dst,
                cause: "already exists".into(),
            });
        }
        let src = src.canonicalize().map_err(|e| io_err(src, e))?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
        }
        copy_tree(&src, &dst).map_err(|e| io_err(&dst, e))?;
        Ok(dst)
    }

    /// Moves an entry into agesk's own trash (`<data_dir>/trash/<millis>-<name>`), from
    /// where it can be restored by hand. Used for folders the service removes (a copied
    /// skill); deleting files from the UI uses the system trash instead.
    pub fn trash(&self, path: &Path) -> Result<PathBuf, AgeskError> {
        let entry = self.roots.resolve_entry_for_write(path)?;
        entry.symlink_metadata().map_err(|e| io_err(&entry, e))?;
        let trash = self.roots.data_dir().join("trash");
        fs::create_dir_all(&trash).map_err(|e| io_err(&trash, e))?;
        let name = entry
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dest = trash.join(format!("{:016}-{name}", now_millis()));
        match fs::rename(&entry, &dest) {
            Ok(()) => Ok(dest),
            Err(e) if e.raw_os_error() == Some(18) => {
                // EXDEV: another volume. Copy, then remove the original.
                copy_tree(&entry, &dest).map_err(|e| io_err(&dest, e))?;
                remove_tree(&entry).map_err(|e| io_err(&entry, e))?;
                Ok(dest)
            }
            Err(e) => Err(io_err(&entry, e)),
        }
    }
}

/// Writes `bytes` to `target` through a temp file in the same folder, then renames it.
fn atomic_write(
    target: &Path,
    bytes: &[u8],
    perms: Option<fs::Permissions>,
) -> Result<(), AgeskError> {
    let dir = target
        .parent()
        .ok_or_else(|| io_err(target, io::Error::other("no parent folder")))?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(
        ".{name}.agesk-tmp-{}-{}",
        std::process::id(),
        now_millis()
    ));
    let result = (|| -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(bytes)?;
        if let Some(p) = perms {
            file.set_permissions(p)?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, target)?;
        File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| io_err(target, e))
}

/// The relative path from folder `from` to `to` (both absolute, canonical).
pub fn relative_path(from: &Path, to: &Path) -> PathBuf {
    let from: Vec<Component> = from.components().collect();
    let to_c: Vec<Component> = to.components().collect();
    let common = from.iter().zip(&to_c).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in common..from.len() {
        out.push("..");
    }
    for c in &to_c[common..] {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = src.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src)?, dst)?;
    } else if meta.is_dir() {
        fs::create_dir(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_tree(&entry.path(), &dst.join(entry.file_name()))?;
        }
        fs::set_permissions(dst, meta.permissions())?;
    } else {
        fs::copy(src, dst)?;
    }
    Ok(())
}

fn remove_tree(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}
