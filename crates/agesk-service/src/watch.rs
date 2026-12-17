//! Watching agent folders for changes made outside agesk (an agent rewriting its own
//! persona, `skills` CLI updates, edits in another editor).
//!
//! [`FsWatch`] wraps a recursive `notify` watcher (FSEvents on macOS) and hands out
//! debounced batches of changed paths. Noise is dropped before a batch is formed: session
//! logs and caches the runtimes write constantly (`~/.claude/projects`, `sessions/`, …),
//! VCS and build folders, and agesk's own temporary files.

use agesk_protocol::AgeskError;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// Folder names below a watched root whose changes never matter to agesk: runtime
/// session logs and caches, VCS and build output.
const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "projects",
    "sessions",
    "shell-snapshots",
    "todos",
    "statsig",
    "file-history",
    "logs",
    "debug",
    "cache",
    ".cache",
    "ide",
    "npm",
    "mcp-oauth",
    "pairing",
    "plugins",
];

/// File names that are never interesting on their own.
fn ignored_name(name: &str) -> bool {
    name == ".DS_Store" || name.contains(".agesk-tmp-") || name.ends_with('~')
}

/// Whether a change at `path` can affect what agesk shows. `roots` are the watched
/// folders; only the part of `path` below its root is checked, so a root may itself be
/// named like an ignored folder (`~/projects`).
pub fn is_relevant(path: &Path, roots: &[PathBuf]) -> bool {
    let Some(root) = roots
        .iter()
        .filter(|r| path.starts_with(r))
        .max_by_key(|r| r.components().count())
    else {
        return false;
    };
    let rel = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<&str> = rel
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect();
    if let Some((last, dirs)) = parts.split_last() {
        if ignored_name(last) {
            return false;
        }
        if dirs.iter().any(|d| IGNORED_DIRS.contains(d)) {
            return false;
        }
        // The ignored folder itself appearing or disappearing is noise too.
        if IGNORED_DIRS.contains(last) {
            return false;
        }
    }
    true
}

/// A running watcher. Dropping it stops watching.
pub struct FsWatch {
    _watcher: RecommendedWatcher,
    rx: Receiver<notify::Result<Event>>,
    roots: Vec<PathBuf>,
}

impl FsWatch {
    /// Watches every existing folder of `paths` recursively. Missing folders are skipped.
    pub fn start(paths: &[PathBuf]) -> Result<Self, AgeskError> {
        let (tx, rx) = channel();
        let mut watcher = notify::recommended_watcher(move |ev| {
            // The receiver is gone once the watch is dropped; nothing to do then.
            let _ = tx.send(ev);
        })
        .map_err(|e| AgeskError::Internal {
            message: format!("cannot start the file watcher: {e}"),
        })?;
        let mut roots = Vec::new();
        for p in paths {
            let Ok(p) = p.canonicalize() else { continue };
            if !p.is_dir() || roots.contains(&p) {
                continue;
            }
            watcher
                .watch(&p, RecursiveMode::Recursive)
                .map_err(|e| AgeskError::Io {
                    path: p.clone(),
                    cause: format!("cannot watch: {e}"),
                })?;
            roots.push(p);
        }
        Ok(Self {
            _watcher: watcher,
            rx,
            roots,
        })
    }

    /// The folders being watched (canonical).
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// Waits up to `idle` for a relevant change. Once one arrives, keeps collecting until
    /// nothing new came for `quiet` (or `max` passed), then returns the changed paths.
    ///
    /// `Some(empty)` after `idle` with no relevant change (so a caller can check whether
    /// to stop); `None` when the watcher has stopped.
    pub fn next_batch(
        &self,
        idle: Duration,
        quiet: Duration,
        max: Duration,
    ) -> Option<Vec<PathBuf>> {
        let mut changed = BTreeSet::new();
        let deadline = Instant::now() + idle;
        // Wait for the first relevant change.
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(ev) => {
                    self.collect(ev, &mut changed);
                    if !changed.is_empty() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Some(vec![]),
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
        // Debounce: more changes usually follow (atomic saves, several files at once).
        let until = Instant::now() + max;
        loop {
            let left = until.saturating_duration_since(Instant::now()).min(quiet);
            if left.is_zero() {
                break;
            }
            match self.rx.recv_timeout(left) {
                Ok(ev) => self.collect(ev, &mut changed),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        Some(changed.into_iter().collect())
    }

    fn collect(&self, ev: notify::Result<Event>, out: &mut BTreeSet<PathBuf>) {
        let Ok(ev) = ev else {
            // A watcher error (e.g. events dropped): treat it as "something changed".
            out.extend(self.roots.iter().cloned());
            return;
        };
        if matches!(ev.kind, EventKind::Access(_)) {
            return;
        }
        if ev.need_rescan() {
            out.extend(self.roots.iter().cloned());
            return;
        }
        out.extend(ev.paths.into_iter().filter(|p| is_relevant(p, &self.roots)));
    }
}
