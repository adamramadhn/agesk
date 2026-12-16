//! Finding agents: registry manifests, inline manifests, and folders an adapter detects.

use crate::adapter::Adapters;
use crate::hash::rev_of;
use crate::manifest::{self, Manifest};
use crate::roots::Roots;
use agesk_protocol::{
    AgentId, AgentSummary, Issue, ManifestStorage, Rev, RuntimeKind, Severity, issue_code,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// What to scan.
pub struct ScanConfig<'a> {
    pub roots: &'a Roots,
    pub adapters: &'a Adapters,
    /// `<data_dir>/agents`: registry manifests.
    pub registry_dir: PathBuf,
}

/// An agent found by a scan.
#[derive(Clone, Debug, PartialEq)]
pub struct Discovered {
    pub id: AgentId,
    pub name: String,
    pub runtime: RuntimeKind,
    /// Canonical folder.
    pub path: PathBuf,
    pub storage: ManifestStorage,
    /// `None` for ephemeral agents and for inline manifests that failed to parse.
    pub manifest: Option<Manifest>,
    pub manifest_path: Option<PathBuf>,
    pub manifest_rev: Option<Rev>,
    pub writable: bool,
    pub issues: Vec<Issue>,
}

impl Discovered {
    pub fn summary(&self) -> AgentSummary {
        AgentSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            runtime: self.runtime,
            path: self.path.clone(),
            storage: self.storage,
            writable: self.writable,
            issues: self.issues.clone(),
        }
    }

    /// The runtime's cwd (canonical folder + manifest `workdir`).
    pub fn workdir(&self) -> PathBuf {
        match &self.manifest {
            Some(m) => self.path.join(&m.workdir),
            None => self.path.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScanResult {
    pub agents: Vec<Discovered>,
    /// Problems not tied to one agent (an unreadable registry file).
    pub issues: Vec<Issue>,
}

/// `Research Agent` → `research-agent`; never empty, at most 64 characters.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let mut out = out.trim_end_matches('-').to_owned();
    out.truncate(64);
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "agent".into() } else { out }
}

fn err(code: &str, message: String, path: &Path) -> Issue {
    Issue {
        severity: Severity::Error,
        code: code.into(),
        message,
        path: Some(path.to_path_buf()),
    }
}

fn warn(code: &str, message: String, path: &Path) -> Issue {
    Issue {
        severity: Severity::Warning,
        code: code.into(),
        message,
        path: Some(path.to_path_buf()),
    }
}

fn skip_child(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "target" | "dist" | "build")
}

struct RegistryEntry {
    manifest: Manifest,
    file: PathBuf,
    rev: Rev,
}

fn read_registry(cfg: &ScanConfig, issues: &mut Vec<Issue>) -> BTreeMap<PathBuf, RegistryEntry> {
    let mut out = BTreeMap::new();
    let Ok(rd) = fs::read_dir(&cfg.registry_dir) else {
        return out;
    };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    for file in files {
        let bytes = match fs::read(&file) {
            Ok(b) => b,
            Err(e) => {
                issues.push(err(
                    issue_code::MANIFEST_PARSE,
                    format!("cannot read: {e}"),
                    &file,
                ));
                continue;
            }
        };
        let rev = rev_of(&bytes);
        let text = String::from_utf8_lossy(&bytes);
        let m = match manifest::parse(&text, &file) {
            Ok(m) => m,
            Err(i) => {
                issues.push(i);
                continue;
            }
        };
        let Some(path) = m.path.clone() else {
            issues.push(err(
                issue_code::MANIFEST_SCHEMA,
                "a registry manifest needs `path`".into(),
                &file,
            ));
            continue;
        };
        let canonical = match path.canonicalize() {
            Ok(p) => p,
            Err(e) => {
                issues.push(err(
                    issue_code::MANIFEST_SCHEMA,
                    format!("agent folder {}: {e}", path.display()),
                    &file,
                ));
                continue;
            }
        };
        if !cfg.roots.is_inside(&canonical) {
            issues.push(err(
                issue_code::MANIFEST_SCHEMA,
                format!(
                    "agent folder {} is not inside a registered root",
                    path.display()
                ),
                &file,
            ));
            continue;
        }
        out.insert(
            canonical,
            RegistryEntry {
                manifest: m,
                file,
                rev,
            },
        );
    }
    out
}

/// Candidate folders: every root and its direct, non-hidden children (symlinks leading
/// outside the root are skipped), plus registry folders.
fn candidates(
    cfg: &ScanConfig,
    registry: &BTreeMap<PathBuf, RegistryEntry>,
) -> Vec<(PathBuf, Option<RuntimeKind>)> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for root in cfg.roots.roots() {
        // A root is an agent itself only when it is a runtime's global folder, has a
        // manifest, or names its runtime; otherwise it is a folder of agents (its own
        // AGENTS.md is a parent layer, not an agent).
        let root_is_agent = root.runtime.is_some()
            || cfg.adapters.global_of(&root.path).is_some()
            || root.path.join(manifest::FILE_NAME).is_file();
        if root_is_agent && seen.insert(root.path.clone()) {
            out.push((root.path.clone(), root.runtime));
        }
        let Ok(rd) = fs::read_dir(&root.path) else {
            continue;
        };
        let mut children: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        children.sort_by_key(|e| e.file_name());
        for child in children {
            if skip_child(&child.file_name().to_string_lossy()) {
                continue;
            }
            let path = child.path();
            if !path.is_dir() {
                continue;
            }
            let Ok(canonical) = path.canonicalize() else {
                continue;
            };
            if !canonical.starts_with(&root.path) {
                continue; // a symlink out of the root
            }
            if seen.insert(canonical.clone()) {
                out.push((canonical, root.runtime));
            }
        }
    }
    for path in registry.keys() {
        if seen.insert(path.clone()) {
            let rt = cfg.roots.root_of(path).and_then(|r| r.runtime);
            out.push((path.clone(), rt));
        }
    }
    out
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "agent".into())
}

fn runtime_label(k: RuntimeKind) -> &'static str {
    match k {
        RuntimeKind::ClaudeCode => "Claude Code",
        RuntimeKind::Pi => "Pi",
        RuntimeKind::Generic => "Generic",
    }
}

/// Scans every candidate folder.
pub fn scan(cfg: &ScanConfig) -> ScanResult {
    let mut issues = Vec::new();
    let registry = read_registry(cfg, &mut issues);
    let mut agents: Vec<Discovered> = Vec::new();
    // Ephemeral agents wait for ids until every manifest id is known.
    let mut pending: Vec<(Discovered, String)> = Vec::new();

    for (path, preferred) in candidates(cfg, &registry) {
        let writable = cfg.roots.is_writable(&path);
        let inline_path = path.join(manifest::FILE_NAME);
        let has_inline = inline_path.is_file();

        if let Some(entry) = registry.get(&path) {
            let mut agent_issues = vec![];
            if has_inline {
                agent_issues.push(warn(
                    issue_code::MANIFEST_SCHEMA,
                    "both a registry manifest and agent.toml exist; the registry one is used"
                        .into(),
                    &inline_path,
                ));
            }
            agents.push(Discovered {
                id: entry.manifest.id.clone(),
                name: entry.manifest.name.clone(),
                runtime: entry.manifest.runtime,
                path: path.clone(),
                storage: ManifestStorage::Registry,
                manifest: Some(entry.manifest.clone()),
                manifest_path: Some(entry.file.clone()),
                manifest_rev: Some(entry.rev.clone()),
                writable,
                issues: agent_issues,
            });
            continue;
        }

        if has_inline {
            let bytes = fs::read(&inline_path).unwrap_or_default();
            let rev = rev_of(&bytes);
            match manifest::parse(&String::from_utf8_lossy(&bytes), &inline_path) {
                Ok(m) => {
                    let mut agent_issues = vec![];
                    if m.path.is_some() {
                        agent_issues.push(warn(
                            issue_code::MANIFEST_SCHEMA,
                            "`path` is ignored in an inline agent.toml".into(),
                            &inline_path,
                        ));
                    }
                    agents.push(Discovered {
                        id: m.id.clone(),
                        name: m.name.clone(),
                        runtime: m.runtime,
                        path: path.clone(),
                        storage: ManifestStorage::Inline,
                        manifest: Some(m),
                        manifest_path: Some(inline_path),
                        manifest_rev: Some(rev),
                        writable,
                        issues: agent_issues,
                    });
                }
                Err(issue) => {
                    // Still listed, so the user sees the error and can fix the file.
                    let runtime = cfg
                        .adapters
                        .detect(&path, preferred)
                        .unwrap_or(RuntimeKind::Generic);
                    let name = folder_name(&path);
                    pending.push((
                        Discovered {
                            id: AgentId::new("pending").expect("valid"),
                            name: name.clone(),
                            runtime,
                            path: path.clone(),
                            storage: ManifestStorage::Inline,
                            manifest: None,
                            manifest_path: Some(inline_path),
                            manifest_rev: Some(rev),
                            writable,
                            issues: vec![issue],
                        },
                        slugify(&name),
                    ));
                }
            }
            continue;
        }

        if let Some(runtime) = cfg.adapters.detect(&path, preferred) {
            let global = cfg.adapters.global_of(&path) == Some(runtime);
            let (name, slug) = if global {
                (
                    format!("{} (global)", runtime_label(runtime)),
                    format!("{}-global", runtime.as_str()),
                )
            } else {
                let n = folder_name(&path);
                let s = slugify(&n);
                (n, s)
            };
            pending.push((
                Discovered {
                    id: AgentId::new("pending").expect("valid"),
                    name,
                    runtime,
                    path: path.clone(),
                    storage: ManifestStorage::Ephemeral,
                    manifest: None,
                    manifest_path: None,
                    manifest_rev: None,
                    writable,
                    issues: vec![],
                },
                slug,
            ));
        }
    }

    // Duplicate manifest ids are errors on every agent that has them.
    let mut counts: BTreeMap<AgentId, usize> = BTreeMap::new();
    for a in &agents {
        *counts.entry(a.id.clone()).or_default() += 1;
    }
    for a in agents.iter_mut() {
        if counts[&a.id] > 1 {
            let at = a.manifest_path.clone().unwrap_or_else(|| a.path.clone());
            a.issues.push(err(
                issue_code::DUPLICATE_AGENT_ID,
                format!("agent id `{}` is used by more than one manifest", a.id),
                &at,
            ));
        }
    }

    // Derived ids avoid every id already taken.
    let mut taken: BTreeSet<String> = counts.keys().map(|k| k.as_str().to_owned()).collect();
    for (mut d, base) in pending {
        let mut id = base.clone();
        let mut n = 2;
        while taken.contains(&id) {
            let suffix = format!("-{n}");
            let mut b = base.clone();
            b.truncate(64 - suffix.len());
            id = format!("{}{suffix}", b.trim_end_matches('-'));
            n += 1;
        }
        taken.insert(id.clone());
        d.id = AgentId::new(id).expect("slugify yields valid ids");
        agents.push(d);
    }

    agents.sort_by_key(|a| (a.runtime, a.name.to_lowercase()));
    ScanResult { agents, issues }
}
