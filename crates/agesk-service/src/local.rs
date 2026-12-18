//! [`LocalService`]: `AgeskService` on the local disk, built on `agesk-core`.
//!
//! The scan result lives in memory as an immutable snapshot (`Arc<State>`). Readers take
//! the current snapshot and release the lock at once, so a slow rescan or write never
//! blocks them. Writers are serialized by a separate mutex; after a write that changes
//! what a scan sees (manifests, skills, settings) a new snapshot is built outside the
//! lock and swapped in. Persona text is always read from disk, so a persona save needs
//! no rescan.

use crate::AgeskService;
use crate::templates;
use agesk_core::adapter::{Adapters, AgentTemplate, RuntimeAdapter, ScaffoldItem};
use agesk_core::fsops::{Writer, read_text};
use agesk_core::manifest::{self, Manifest};
use agesk_core::roots::{Root, Roots};
use agesk_core::scan::{Discovered, ScanConfig, scan, slugify};
use agesk_core::secret_policy::{is_secret_path, sensitivity, viewable_format};
use agesk_core::skill::{self, SkillDir};
use agesk_core::{envfile, keychain, launch, lockfile, models, redact, validate};
use agesk_protocol::*;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Instant;

/// File name of agesk's settings in its data folder.
pub const SETTINGS_FILE: &str = "settings.toml";

/// How to start a [`LocalService`].
#[derive(Clone, Debug)]
pub struct ServiceConfig {
    /// agesk's data folder (nsh's `data_dir()` in the app, a temp folder in tests).
    pub data_dir: PathBuf,
    /// The user's home folder: `~/` in settings and the runtimes' global folders.
    pub home: PathBuf,
    /// Settings to start with instead of `<data_dir>/settings.toml` (tests).
    pub settings: Option<Settings>,
    /// Runtime paths instead of the defaults for `home`.
    pub adapters: Option<Adapters>,
}

impl ServiceConfig {
    pub fn new(data_dir: impl Into<PathBuf>, home: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            home: home.into(),
            settings: None,
            adapters: None,
        }
    }
}

/// First-run settings: the runtimes' global folders and the `skills` CLI library, all
/// read-only until the user makes them writable.
pub fn default_settings() -> Settings {
    Settings {
        roots: vec![
            RootSetting {
                path: "~/.claude".into(),
                runtime: None,
                writable: false,
            },
            RootSetting {
                path: "~/.pi/agent".into(),
                runtime: None,
                writable: false,
            },
        ],
        libraries: vec![LibrarySetting {
            path: "~/.agents/skills".into(),
            writable: false,
        }],
        gateway_env_file: Some("~/.config/agesk-gateway/env".into()),
        keep_versions: 20,
        external_editor: None,
    }
}

/// `~/x` → `<home>/x`; other paths unchanged.
pub fn expand_home(home: &Path, p: &Path) -> PathBuf {
    match p.strip_prefix("~") {
        Ok(rest) => home.join(rest),
        Err(_) => p.to_path_buf(),
    }
}

fn io_err(path: &Path, e: std::io::Error) -> AgeskError {
    AgeskError::Io {
        path: path.to_path_buf(),
        cause: e.to_string(),
    }
}

fn issue(severity: Severity, code: &str, message: String, path: Option<&Path>) -> Issue {
    Issue {
        severity,
        code: code.into(),
        message,
        path: path.map(Path::to_path_buf),
    }
}

fn invalid(code: &str, message: String, path: Option<&Path>) -> AgeskError {
    AgeskError::Invalid {
        issues: vec![issue(Severity::Error, code, message, path)],
    }
}

fn not_found(what: &str, id: impl ToString) -> AgeskError {
    AgeskError::NotFound {
        what: what.into(),
        id: id.to_string(),
    }
}

fn read_only(path: &Path, reason: &str) -> AgeskError {
    AgeskError::ReadOnly {
        path: path.to_path_buf(),
        reason: reason.into(),
    }
}

// --- state ---------------------------------------------------------------------

struct Library {
    /// Canonical.
    path: PathBuf,
    writable: bool,
    managed: BTreeSet<String>,
}

struct State {
    settings: Settings,
    adapters: Adapters,
    writer: Writer,
    agents: Vec<Discovered>,
    libraries: Vec<Library>,
    /// Problems not tied to one agent: missing roots, unreadable settings or env file.
    issues: Vec<Issue>,
    env_names: Option<BTreeSet<String>>,
}

/// One skill of the skill list, with where it lives.
struct SkillRecord {
    id: SkillId,
    dir: SkillDir,
    /// Index into `State::libraries` for library skills.
    library: Option<usize>,
    /// The agent owning a local skill.
    agent: Option<AgentId>,
    managed: bool,
    used_by: Vec<AgentId>,
}

/// An entry of an agent's skills folder.
struct Entry {
    id: SkillId,
    path: PathBuf,
    state: AttachState,
}

fn skill_id_for(name: &str) -> SkillId {
    SkillId::new(slugify(name)).expect("slugify yields valid ids")
}

fn unique_id(base: &str, taken: &mut BTreeSet<String>) -> SkillId {
    let mut id = base.to_owned();
    let mut n = 2;
    while taken.contains(&id) {
        let suffix = format!("-{n}");
        let mut b = base.to_owned();
        b.truncate(64 - suffix.len());
        id = format!("{}{suffix}", b.trim_end_matches('-'));
        n += 1;
    }
    taken.insert(id.clone());
    SkillId::new(id).expect("valid")
}

impl State {
    fn build(
        cfg: &ServiceConfig,
        settings: Settings,
        mut issues: Vec<Issue>,
    ) -> Result<Self, AgeskError> {
        let home = &cfg.home;
        let mut roots = Vec::new();
        for r in &settings.roots {
            let path = expand_home(home, &r.path);
            if !path.is_dir() {
                issues.push(issue(
                    Severity::Warning,
                    "root_missing",
                    format!("root {} does not exist; it is skipped", path.display()),
                    Some(&path),
                ));
                continue;
            }
            roots.push(Root {
                path,
                runtime: r.runtime,
                writable: r.writable,
            });
        }
        let mut libraries = Vec::new();
        for l in &settings.libraries {
            let path = expand_home(home, &l.path);
            let Ok(canonical) = path.canonicalize() else {
                issues.push(issue(
                    Severity::Warning,
                    "library_missing",
                    format!(
                        "skill library {} does not exist; it is skipped",
                        path.display()
                    ),
                    Some(&path),
                ));
                continue;
            };
            let managed = match lockfile::lock_path_for(&canonical) {
                Some(lock) => lockfile::managed_skills(&lock).unwrap_or_else(|e| {
                    issues.push(issue(
                        Severity::Warning,
                        "lockfile_unreadable",
                        format!("cannot read {}: {e}", lock.display()),
                        Some(&lock),
                    ));
                    BTreeSet::new()
                }),
                None => BTreeSet::new(),
            };
            libraries.push(Library {
                path: canonical,
                writable: l.writable,
                managed,
            });
        }

        // Libraries are write roots but not scanned for agents.
        let scan_roots = Roots::new(roots.clone(), &cfg.data_dir)?;
        let mut all = roots;
        all.extend(libraries.iter().map(|l| Root {
            path: l.path.clone(),
            runtime: None,
            writable: l.writable,
        }));
        let write_roots = Roots::new(all, &cfg.data_dir)?;
        let adapters = cfg
            .adapters
            .clone()
            .unwrap_or_else(|| Adapters::defaults(home));

        let result = scan(&ScanConfig {
            roots: &scan_roots,
            adapters: &adapters,
            registry_dir: scan_roots.data_dir().join("agents"),
        });
        issues.extend(result.issues);
        let mut agents = result.agents;

        let env_names = match &settings.gateway_env_file {
            Some(p) => {
                let p = expand_home(home, p);
                match envfile::env_names(&p) {
                    Ok(names) => names,
                    Err(e) => {
                        issues.push(issue(
                            Severity::Warning,
                            "env_file_unreadable",
                            format!("cannot read the gateway env file {}: {e}", p.display()),
                            Some(&p),
                        ));
                        None
                    }
                }
            }
            None => None,
        };

        let channels: Vec<(AgentId, Vec<ChannelBinding>)> = agents
            .iter()
            .filter_map(|a| {
                a.manifest
                    .as_ref()
                    .map(|m| (a.id.clone(), m.channels.clone()))
            })
            .collect();
        let mut by_agent = validate::channel_issues(&channels, env_names.as_ref());
        for a in agents.iter_mut() {
            if let Some(list) = by_agent.remove(&a.id) {
                a.issues.extend(list);
            }
        }

        let writer = Writer::new(write_roots, settings.keep_versions);
        Ok(State {
            settings,
            adapters,
            writer,
            agents,
            libraries,
            issues,
            env_names,
        })
    }

    fn agent(&self, id: &AgentId) -> Result<&Discovered, AgeskError> {
        self.agents
            .iter()
            .find(|a| &a.id == id)
            .ok_or_else(|| not_found("agent", id))
    }

    fn adapter(&self, d: &Discovered) -> &dyn RuntimeAdapter {
        self.adapters.get(d.runtime)
    }

    fn library_paths(&self) -> Vec<PathBuf> {
        self.libraries.iter().map(|l| l.path.clone()).collect()
    }

    fn persona_refs(&self, d: &Discovered) -> Vec<PersonaFileRef> {
        let cands: Vec<(String, PathBuf, bool)> = match &d.manifest {
            Some(m) if !m.persona.is_empty() => m
                .persona
                .iter()
                .map(|r| {
                    let p = d.path.join(r);
                    let exists = p.is_file();
                    (r.clone(), p, exists)
                })
                .collect(),
            _ => self
                .adapter(d)
                .persona_files(&d.path)
                .into_iter()
                .map(|c| (c.rel, c.path, c.exists))
                .collect(),
        };
        cands
            .into_iter()
            .map(|(rel, path, exists)| PersonaFileRef {
                id: PersonaFileId(rel),
                editable: d.writable && !is_secret_path(&path),
                path,
                exists,
            })
            .collect()
    }

    fn persona_layers(&self, d: &Discovered) -> Vec<PersonaFileRef> {
        self.adapter(d)
            .persona_layers(&d.path, &d.workdir())
            .into_iter()
            .map(|p| PersonaFileRef {
                id: PersonaFileId(p.to_string_lossy().into_owned()),
                path: p,
                editable: false,
                exists: true,
            })
            .collect()
    }

    fn config_refs(&self, d: &Discovered) -> Vec<ConfigFileRef> {
        self.adapter(d)
            .config_files(&d.path)
            .into_iter()
            .map(|p| {
                let rel = p
                    .strip_prefix(&d.path)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .into_owned();
                ConfigFileRef {
                    id: ConfigFileId(rel),
                    sensitivity: sensitivity(&p),
                    path: p,
                }
            })
            .collect()
    }

    /// The entries of the agent's skills folders: skill folders, links to them, broken links.
    fn entries(&self, d: &Discovered) -> Vec<Entry> {
        let libs = self.library_paths();
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for dir in self.adapter(d).skills_dirs(&d.path) {
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            let mut items: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
            items.sort();
            for p in items {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if name.starts_with('.') {
                    continue;
                }
                let is_link = p
                    .symlink_metadata()
                    .is_ok_and(|m| m.file_type().is_symlink());
                let skill_dir = p.join("SKILL.md").is_file();
                if !(skill_dir || (is_link && !p.exists())) {
                    continue;
                }
                if !seen.insert(name.clone()) {
                    continue;
                }
                out.push(Entry {
                    id: skill_id_for(&name),
                    state: skill::attach_state(&p, &libs),
                    path: p,
                });
            }
        }
        out
    }

    /// Every skill: library skills first, then skills local to one agent.
    fn skills(&self) -> Vec<SkillRecord> {
        let mut taken = BTreeSet::new();
        let mut out: Vec<SkillRecord> = Vec::new();
        for (i, lib) in self.libraries.iter().enumerate() {
            for p in skill::discover(&lib.path, false, 1) {
                let Ok(dir) = skill::load(&p) else { continue };
                let managed = lib.managed.contains(&dir.folder_name)
                    || dir
                        .frontmatter
                        .name
                        .as_ref()
                        .is_some_and(|n| lib.managed.contains(n));
                out.push(SkillRecord {
                    id: unique_id(&slugify(&dir.folder_name), &mut taken),
                    dir,
                    library: Some(i),
                    agent: None,
                    managed,
                    used_by: vec![],
                });
            }
        }
        let lib_count = out.len();
        for a in &self.agents {
            for e in self.entries(a) {
                match &e.state {
                    AttachState::Linked { .. } => {
                        if let Ok(c) = e.path.canonicalize()
                            && let Some(r) =
                                out[..lib_count].iter_mut().find(|r| r.dir.canonical == c)
                        {
                            push_unique(&mut r.used_by, &a.id);
                        }
                    }
                    AttachState::Copied { .. } => {
                        let name = e.path.file_name().map(|n| n.to_string_lossy().into_owned());
                        if let Some(r) = out[..lib_count]
                            .iter_mut()
                            .find(|r| Some(&r.dir.folder_name) == name.as_ref())
                        {
                            push_unique(&mut r.used_by, &a.id);
                        }
                    }
                    AttachState::Local => {
                        let Ok(dir) = skill::load(&e.path) else {
                            continue;
                        };
                        out.push(SkillRecord {
                            id: unique_id(&slugify(&dir.folder_name), &mut taken),
                            dir,
                            library: None,
                            agent: Some(a.id.clone()),
                            managed: false,
                            used_by: vec![a.id.clone()],
                        });
                    }
                    AttachState::Broken { .. } => {}
                }
            }
        }
        // Duplicate names across every folder (after canonicalization).
        let dirs: Vec<SkillDir> = out.iter().map(|r| r.dir.clone()).collect();
        for dup in skill::duplicates(&dirs) {
            if let Some(r) = out
                .iter_mut()
                .find(|r| Some(&r.dir.path) == dup.path.as_ref())
            {
                r.dir.issues.push(dup);
            }
        }
        out
    }

    fn skill(&self, id: &SkillId) -> Result<SkillRecord, AgeskError> {
        self.skills()
            .into_iter()
            .find(|r| &r.id == id)
            .ok_or_else(|| not_found("skill", id))
    }

    /// Whether a skill may be edited, or why not.
    fn skill_editable(&self, r: &SkillRecord) -> Result<(), String> {
        if r.managed {
            return Err("managed by the `skills` CLI; update it with `skills`".into());
        }
        match (r.library, &r.agent) {
            (Some(i), _) if !self.libraries[i].writable => {
                Err("the library is not writable (Settings)".into())
            }
            (None, Some(a)) => match self.agent(a) {
                Ok(d) if d.writable => Ok(()),
                _ => Err("the agent's root is not writable (Settings)".into()),
            },
            _ => Ok(()),
        }
    }

    /// The agent's files, and whether the listing stopped at [`MAX_FILES`].
    fn files(&self, d: &Discovered) -> (Vec<FileEntry>, bool) {
        let mut out = Vec::new();
        let truncated = list_files(&d.path, Path::new(""), 0, &mut out);
        (out, truncated)
    }

    fn detail(&self, d: &Discovered) -> AgentDetail {
        let channels = d
            .manifest
            .as_ref()
            .map(|m| m.channels.clone())
            .unwrap_or_default();
        let mut refs = BTreeSet::new();
        for c in &channels {
            if let ChannelBinding::Telegram(t) = c
                && let Some(r) = &t.bot_token
            {
                refs.insert(r.clone());
            }
        }
        let secrets = refs
            .into_iter()
            .map(|r| SecretCheck {
                status: match &r {
                    SecretRef::Keychain(name) => keychain::status(name),
                    SecretRef::Env(_) => envfile::status(&r, self.env_names.as_ref()),
                },
                reference: r,
            })
            .collect();
        let (files, files_truncated) = self.files(d);
        AgentDetail {
            summary: d.summary(),
            workdir: d
                .manifest
                .as_ref()
                .map(|m| m.workdir.clone())
                .unwrap_or_else(|| PathBuf::from(".")),
            model: d.manifest.as_ref().and_then(|m| m.model.clone()),
            persona_files: self.persona_refs(d),
            persona_layers: self.persona_layers(d),
            skills: self
                .entries(d)
                .into_iter()
                .map(|e| AttachedSkill {
                    skill: e.id,
                    path: e.path,
                    state: e.state,
                })
                .collect(),
            config_files: self.config_refs(d),
            files,
            files_truncated,
            channels,
            secrets,
            manifest_rev: d.manifest.as_ref().and(d.manifest_rev.clone()),
        }
    }

    /// Channel errors if `id` had `channels` (warnings are allowed).
    fn channel_errors(&self, id: &AgentId, channels: &[ChannelBinding]) -> Vec<Issue> {
        let mut all: Vec<(AgentId, Vec<ChannelBinding>)> = self
            .agents
            .iter()
            .filter(|a| &a.id != id)
            .filter_map(|a| {
                a.manifest
                    .as_ref()
                    .map(|m| (a.id.clone(), m.channels.clone()))
            })
            .collect();
        all.push((id.clone(), channels.to_vec()));
        validate::channel_issues(&all, self.env_names.as_ref())
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .filter(|i| i.severity == Severity::Error)
            .collect()
    }

    /// The backups of an editable persona file, newest first.
    fn version_paths(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
    ) -> Result<Vec<PathBuf>, AgeskError> {
        let d = self.agent(id)?;
        let files = self.persona_refs(d);
        let r = find_ref(&files, file).ok_or_else(|| not_found("persona", file))?;
        if is_secret_path(&r.path) {
            return Err(AgeskError::Secret {
                path: r.path.clone(),
            });
        }
        let Ok(target) = r.path.canonicalize() else {
            return Ok(vec![]);
        };
        self.writer.history.versions(&target)
    }

    fn id_taken(&self, id: &AgentId, except: Option<&Path>) -> bool {
        self.agents
            .iter()
            .any(|a| &a.id == id && a.manifest.is_some() && Some(a.path.as_path()) != except)
    }
}

fn push_unique(v: &mut Vec<AgentId>, id: &AgentId) {
    if !v.contains(id) {
        v.push(id.clone());
    }
}

/// Folders the Files tab lists but does not open (large, generated or private).
const NO_DESCEND: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "projects",
    "sessions",
    "npm",
    "cache",
    ".cache",
    "shell-snapshots",
    "todos",
    "statsig",
    "file-history",
    "plugins",
    "ide",
    "logs",
    "debug",
    "mcp-oauth",
    "pairing",
];
const MAX_FILES: usize = 400;
const MAX_DEPTH: usize = 3;

/// Lists `base/rel` into `out`, depth first. Returns `true` when it stopped at
/// [`MAX_FILES`] with entries left unlisted.
fn list_files(base: &Path, rel: &Path, depth: usize, out: &mut Vec<FileEntry>) -> bool {
    let Ok(rd) = fs::read_dir(base.join(rel)) else {
        return false;
    };
    let mut items: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    items.sort_by_key(|e| e.file_name());
    for e in items {
        if out.len() >= MAX_FILES {
            return true;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        if name == ".DS_Store" || name.contains(".agesk-tmp-") {
            continue;
        }
        let r = rel.join(&name);
        let Ok(meta) = e.path().symlink_metadata() else {
            continue;
        };
        let secret = is_secret_path(&r);
        let kind = if meta.file_type().is_symlink() {
            FileKind::Symlink {
                target: fs::read_link(e.path()).unwrap_or_default(),
            }
        } else if meta.is_dir() {
            FileKind::Dir
        } else {
            FileKind::File { size: meta.len() }
        };
        let descend = matches!(kind, FileKind::Dir)
            && !secret
            && depth + 1 < MAX_DEPTH
            && !NO_DESCEND.contains(&name.as_str());
        out.push(FileEntry {
            path: r.clone(),
            kind,
            sensitivity: if secret {
                Sensitivity::Secret
            } else {
                Sensitivity::Normal
            },
        });
        if descend && list_files(base, &r, depth + 1, out) {
            return true;
        }
    }
    false
}

fn load_settings(cfg: &ServiceConfig, issues: &mut Vec<Issue>) -> Settings {
    if let Some(s) = &cfg.settings {
        return s.clone();
    }
    let path = cfg.data_dir.join(SETTINGS_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => match toml::from_str::<Settings>(&text) {
            Ok(s) => s,
            Err(e) => {
                issues.push(issue(
                    Severity::Error,
                    "settings_parse",
                    format!(
                        "{} is not valid; using defaults: {}",
                        path.display(),
                        e.message()
                    ),
                    Some(&path),
                ));
                default_settings()
            }
        },
        Err(_) => default_settings(),
    }
}

// --- the service -----------------------------------------------------------------

/// `AgeskService` on the local disk.
pub struct LocalService {
    cfg: ServiceConfig,
    /// The current snapshot. Held only long enough to clone or replace the `Arc`.
    state: RwLock<Arc<State>>,
    /// Serializes writes (and rescans) so two of them never build on the same snapshot.
    write: Mutex<()>,
}

impl LocalService {
    /// Loads settings (or the defaults) and scans.
    pub fn new(cfg: ServiceConfig) -> Result<Self, AgeskError> {
        fs::create_dir_all(&cfg.data_dir).map_err(|e| io_err(&cfg.data_dir, e))?;
        let mut issues = Vec::new();
        let settings = load_settings(&cfg, &mut issues);
        let state = State::build(&cfg, settings, issues)?;
        Ok(Self {
            cfg,
            state: RwLock::new(Arc::new(state)),
            write: Mutex::new(()),
        })
    }

    /// The current snapshot, for reading.
    fn snapshot(&self) -> Arc<State> {
        self.state.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Starts a write: the writer lock, and the snapshot to write from.
    fn begin(&self) -> (MutexGuard<'_, ()>, Arc<State>) {
        let guard = self.write.lock().unwrap_or_else(|e| e.into_inner());
        (guard, self.snapshot())
    }

    fn install(&self, state: State) -> Arc<State> {
        let state = Arc::new(state);
        *self.state.write().unwrap_or_else(|e| e.into_inner()) = state.clone();
        state
    }

    /// Rebuilds the state from disk (after a write) and makes it current. Call with the
    /// writer lock held.
    fn refresh(&self, st: &State) -> Result<Arc<State>, AgeskError> {
        let settings = st.settings.clone();
        let mut issues = Vec::new();
        if self.cfg.settings.is_none() {
            // Keep a settings parse error visible across rescans.
            let _ = load_settings(&self.cfg, &mut issues);
        }
        Ok(self.install(State::build(&self.cfg, settings, issues)?))
    }
}

fn find_ref<'a>(refs: &'a [PersonaFileRef], file: &PersonaFileId) -> Option<&'a PersonaFileRef> {
    refs.iter().find(|r| &r.id == file)
}

impl AgeskService for LocalService {
    fn list_agents(&self) -> Result<Vec<AgentSummary>, AgeskError> {
        Ok(self.snapshot().agents.iter().map(|a| a.summary()).collect())
    }

    fn get_agent(&self, id: &AgentId) -> Result<AgentDetail, AgeskError> {
        let st = self.snapshot();
        let d = st.agent(id)?;
        Ok(st.detail(d))
    }

    fn read_persona(&self, id: &AgentId, file: &PersonaFileId) -> Result<PersonaDoc, AgeskError> {
        let st = self.snapshot();
        let d = st.agent(id)?;
        let files = st.persona_refs(d);
        let layers = st.persona_layers(d);
        let r = find_ref(&files, file)
            .or_else(|| find_ref(&layers, file))
            .ok_or_else(|| not_found("persona", file))?;
        if is_secret_path(&r.path) {
            return Err(AgeskError::Secret {
                path: r.path.clone(),
            });
        }
        let (text, rev) = read_text(&r.path)?.unwrap_or_else(|| (String::new(), Rev::absent()));
        Ok(PersonaDoc {
            file: r.id.clone(),
            path: r.path.clone(),
            text,
            rev,
        })
    }

    fn save_persona(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
        text: &str,
        expected_rev: Rev,
    ) -> Result<Rev, AgeskError> {
        let (_w, st) = self.begin();
        let d = st.agent(id)?;
        let files = st.persona_refs(d);
        let r = match find_ref(&files, file) {
            Some(r) => r,
            None if find_ref(&st.persona_layers(d), file).is_some() => {
                return Err(read_only(
                    Path::new(file.as_str()),
                    "a persona layer from another folder is shown read-only",
                ));
            }
            None => return Err(not_found("persona", file)),
        };
        if !r.editable {
            return Err(read_only(&r.path, "the agent's root is not writable"));
        }
        st.writer.write_text(&r.path, text, &expected_rev)
    }

    fn save_persona_copy(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
        text: &str,
    ) -> Result<PathBuf, AgeskError> {
        let (_w, st) = self.begin();
        let d = st.agent(id)?;
        let files = st.persona_refs(d);
        let r = find_ref(&files, file).ok_or_else(|| not_found("persona", file))?;
        if !r.editable {
            return Err(read_only(&r.path, "the agent's root is not writable"));
        }
        let stem = r
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "persona".into());
        let ext = r
            .path
            .extension()
            .map(|s| format!(".{}", s.to_string_lossy()))
            .unwrap_or_default();
        let dir = r.path.parent().unwrap_or(&d.path);
        let mut n = 1;
        let target = loop {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!("-{n}")
            };
            let t = dir.join(format!("{stem}.copy{suffix}{ext}"));
            if t.symlink_metadata().is_err() {
                break t;
            }
            n += 1;
        };
        st.writer.write_text(&target, text, &Rev::absent())?;
        Ok(target)
    }

    fn persona_versions(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
    ) -> Result<Vec<FileVersion>, AgeskError> {
        let st = self.snapshot();
        Ok(st
            .version_paths(id, file)?
            .into_iter()
            .map(|path| {
                let saved_at_ms = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.split('-').next())
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
                FileVersion { path, saved_at_ms }
            })
            .collect())
    }

    fn read_persona_version(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
        version: &Path,
    ) -> Result<String, AgeskError> {
        let st = self.snapshot();
        if !st.version_paths(id, file)?.iter().any(|v| v == version) {
            return Err(not_found("persona version", version.display()));
        }
        read_text(version)?
            .map(|(text, _)| text)
            .ok_or_else(|| not_found("persona version", version.display()))
    }

    fn create_agent(&self, req: CreateAgentRequest) -> Result<AgentId, AgeskError> {
        let (_w, st) = self.begin();
        let name = req.name.trim().to_owned();
        if name.is_empty() {
            return Err(invalid("agent_name", "the agent needs a name".into(), None));
        }
        let id = match req.id {
            Some(id) => id,
            None => AgentId::new(slugify(&name)).expect("slugify yields valid ids"),
        };
        if st.agents.iter().any(|a| a.id == id) {
            return Err(invalid(
                issue_code::DUPLICATE_AGENT_ID,
                format!("agent id `{id}` is already used"),
                None,
            ));
        }
        let parent_dir = expand_home(&self.cfg.home, &req.parent_dir);
        let parent = parent_dir
            .canonicalize()
            .map_err(|e| io_err(&parent_dir, e))?;
        // The scan finds agents in a root or one level below it.
        let root = st
            .writer
            .roots
            .roots()
            .iter()
            .find(|r| r.path == parent && !st.libraries.iter().any(|l| l.path == r.path))
            .cloned();
        let Some(root) = root else {
            return Err(invalid(
                "agent_parent",
                format!(
                    "{} is not a registered root; create agents directly inside a root",
                    req.parent_dir.display()
                ),
                Some(&req.parent_dir),
            ));
        };
        if !root.writable {
            return Err(read_only(&parent, "the root is not writable (Settings)"));
        }
        let dir = parent.join(id.as_str());
        if dir.symlink_metadata().is_ok() {
            return Err(invalid(
                "agent_exists",
                format!("{} already exists", dir.display()),
                Some(&dir),
            ));
        }
        let errors = st.channel_errors(&id, &req.channels);
        if !errors.is_empty() {
            return Err(AgeskError::Invalid { issues: errors });
        }
        let records = st.skills();
        let mut skills = Vec::new();
        for s in &req.skills {
            let r = records
                .iter()
                .find(|r| &r.id == s && r.library.is_some())
                .ok_or_else(|| not_found("skill", s))?;
            skills.push(r.dir.path.clone());
        }

        let adapter = st.adapters.get(req.runtime);
        let plan = adapter.scaffold_plan(
            &dir,
            &AgentTemplate {
                name: name.clone(),
                persona: Some(templates::persona_text(
                    req.persona_template.as_deref(),
                    &name,
                )),
            },
        );
        let skills_dir = adapter.paths().project.skills.first().map(|s| dir.join(s));
        for item in plan {
            match item {
                ScaffoldItem::Dir(p) => {
                    st.writer.create_dir(&p)?;
                }
                ScaffoldItem::File { path, text } => {
                    st.writer.write_text(&path, &text, &Rev::absent())?;
                }
            }
        }
        let mut m = Manifest::new(id.clone(), name, req.runtime);
        m.model = req.model;
        m.channels = req.channels;
        st.writer.write_text(
            &dir.join(manifest::FILE_NAME),
            &manifest::render(&m),
            &Rev::absent(),
        )?;
        if let Some(sd) = skills_dir {
            for src in skills {
                let name = src.file_name().expect("skill folders have names");
                st.writer.symlink_relative(&sd.join(name), &src)?;
            }
        }
        self.refresh(&st)?;
        Ok(id)
    }

    fn adopt_agent(&self, req: AdoptRequest) -> Result<AgentId, AgeskError> {
        let (_w, st) = self.begin();
        if req.storage == ManifestStorage::Ephemeral {
            return Err(invalid(
                "adopt_storage",
                "choose inline (agent.toml in the folder) or registry (agesk's data folder)".into(),
                None,
            ));
        }
        let req_path = expand_home(&self.cfg.home, &req.path);
        let path = req_path.canonicalize().map_err(|e| io_err(&req_path, e))?;
        let d = st
            .agents
            .iter()
            .find(|a| a.path == path)
            .ok_or_else(|| not_found("agent folder", path.display()))?;
        if d.storage != ManifestStorage::Ephemeral {
            return Err(invalid(
                "adopt_adopted",
                format!("{} already has a manifest", path.display()),
                Some(&path),
            ));
        }
        if st.id_taken(&req.id, Some(&path)) {
            return Err(invalid(
                issue_code::DUPLICATE_AGENT_ID,
                format!("agent id `{}` is already used", req.id),
                None,
            ));
        }
        let name = req.name.trim();
        if name.is_empty() {
            return Err(invalid("agent_name", "the agent needs a name".into(), None));
        }

        // Plan the skill copies before writing anything.
        let mut copies = Vec::new();
        if let Some(lib) = &req.copy_skills_to {
            let lib = expand_home(&self.cfg.home, lib);
            let lib = lib.canonicalize().map_err(|e| io_err(&lib, e))?;
            let l = st
                .libraries
                .iter()
                .find(|l| l.path == lib)
                .ok_or_else(|| not_found("library", lib.display()))?;
            if !l.writable {
                return Err(read_only(&lib, "the library is not writable (Settings)"));
            }
            for e in st.entries(d) {
                if e.state != AttachState::Local {
                    continue;
                }
                let name = e.path.file_name().expect("entries have names").to_owned();
                let dest = lib.join(&name);
                if dest.symlink_metadata().is_ok() {
                    return Err(invalid(
                        issue_code::SKILL_DUPLICATE,
                        format!("the library already has {}", dest.display()),
                        Some(&dest),
                    ));
                }
                copies.push((e.path, dest));
            }
        }

        let mut m = Manifest::new(req.id.clone(), name, req.runtime);
        let file = match req.storage {
            ManifestStorage::Inline => {
                if !d.writable {
                    return Err(read_only(
                        &path,
                        "the root is not writable; adopt into the registry instead",
                    ));
                }
                path.join(manifest::FILE_NAME)
            }
            _ => {
                m.path = Some(path.clone());
                let f = st
                    .writer
                    .roots
                    .data_dir()
                    .join("agents")
                    .join(format!("{}.toml", req.id));
                if f.exists() {
                    return Err(invalid(
                        issue_code::DUPLICATE_AGENT_ID,
                        format!("{} already exists", f.display()),
                        Some(&f),
                    ));
                }
                f
            }
        };
        st.writer
            .write_text(&file, &manifest::render(&m), &Rev::absent())?;
        for (src, dest) in copies {
            st.writer.copy_dir(&src, &dest)?;
        }
        self.refresh(&st)?;
        Ok(req.id)
    }

    fn set_channels(
        &self,
        id: &AgentId,
        channels: Vec<ChannelBinding>,
        expected_rev: Rev,
    ) -> Result<Rev, AgeskError> {
        let (_w, st) = self.begin();
        let d = st.agent(id)?;
        let (Some(m), Some(file)) = (&d.manifest, &d.manifest_path) else {
            return Err(invalid(
                "agent_not_adopted",
                format!("{} has no manifest yet; adopt it first", d.path.display()),
                Some(&d.path),
            ));
        };
        if d.storage == ManifestStorage::Inline && !d.writable {
            return Err(read_only(file, "the agent's root is not writable"));
        }
        let errors = st.channel_errors(id, &channels);
        if !errors.is_empty() {
            return Err(AgeskError::Invalid { issues: errors });
        }
        let (text, current) =
            read_text(file)?.ok_or_else(|| not_found("manifest", file.display()))?;
        if current != expected_rev {
            return Err(AgeskError::Conflict {
                path: file.clone(),
                current_rev: current,
            });
        }
        let mut new = m.clone();
        new.channels = channels;
        let new_text = manifest::update(&text, &new, file)
            .map_err(|i| AgeskError::Invalid { issues: vec![i] })?;
        let file = file.clone();
        let rev = st.writer.write_text(&file, &new_text, &expected_rev)?;
        self.refresh(&st)?;
        Ok(rev)
    }

    fn update_agent(
        &self,
        id: &AgentId,
        edit: AgentEdit,
        expected_rev: Rev,
    ) -> Result<Rev, AgeskError> {
        let (_w, st) = self.begin();
        let d = st.agent(id)?;
        let (Some(m), Some(file)) = (&d.manifest, &d.manifest_path) else {
            return Err(invalid(
                "agent_not_adopted",
                format!("{} has no manifest yet; adopt it first", d.path.display()),
                Some(&d.path),
            ));
        };
        if d.storage == ManifestStorage::Inline && !d.writable {
            return Err(read_only(file, "the agent's root is not writable"));
        }
        let name = edit.name.trim();
        if name.is_empty() {
            return Err(invalid("agent_name", "the agent needs a name".into(), None));
        }
        let workdir = if edit.workdir.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            edit.workdir.clone()
        };
        if workdir.is_absolute()
            || workdir
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(invalid(
                "agent_workdir",
                "the workdir is a folder inside the agent's folder, such as `.` or `app`".into(),
                Some(&workdir),
            ));
        }
        let model = edit
            .model
            .filter(|m| m.provider.is_some() || m.id.is_some() || m.thinking.is_some());
        let (text, current) =
            read_text(file)?.ok_or_else(|| not_found("manifest", file.display()))?;
        if current != expected_rev {
            return Err(AgeskError::Conflict {
                path: file.clone(),
                current_rev: current,
            });
        }
        let mut new = m.clone();
        new.name = name.to_owned();
        new.workdir = workdir;
        new.model = model;
        let new_text = manifest::update(&text, &new, file)
            .map_err(|i| AgeskError::Invalid { issues: vec![i] })?;
        let file = file.clone();
        let rev = st.writer.write_text(&file, &new_text, &expected_rev)?;
        self.refresh(&st)?;
        Ok(rev)
    }

    fn prepare_launch(&self, id: &AgentId) -> Result<LaunchScript, AgeskError> {
        let st = self.snapshot();
        let d = st.agent(id)?;
        let model = d.manifest.as_ref().and_then(|m| m.model.as_ref());
        let cwd = d.path.join(d.workdir());
        let command = launch::command(d.runtime, model, &cwd).ok_or_else(|| {
            AgeskError::Unsupported {
                what: format!(
                    "starting a {} agent (only Claude Code and Pi agents can be opened in a terminal)",
                    d.runtime.as_str()
                ),
            }
        })?;
        if !cwd.is_dir() {
            return Err(AgeskError::Io {
                path: cwd,
                cause: "the agent's workdir does not exist".into(),
            });
        }
        // agesk's own throwaway file in its data folder: rewritten on each launch, so no
        // backup in history/.
        let dir = st.writer.roots.data_dir().join("launch");
        fs::create_dir_all(&dir).map_err(|e| io_err(&dir, e))?;
        let path = dir.join(format!("{id}.{}", launch::SCRIPT_EXT));
        let name = d.name.replace(['\n', '\r'], " ");
        fs::write(&path, launch::script(&name, &command)).map_err(|e| io_err(&path, e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .map_err(|e| io_err(&path, e))?;
        }
        Ok(LaunchScript {
            shell_line: launch::shell_line(&command),
            command,
            script: path,
        })
    }

    fn read_config(&self, id: &AgentId, file: &ConfigFileId) -> Result<RedactedDoc, AgeskError> {
        let st = self.snapshot();
        let d = st.agent(id)?;
        let refs = st.config_refs(d);
        let r = refs
            .iter()
            .find(|r| &r.id == file)
            .ok_or_else(|| not_found("config", file))?;
        if r.sensitivity == Sensitivity::Secret {
            return Err(AgeskError::Secret {
                path: r.path.clone(),
            });
        }
        let format = viewable_format(&r.path).ok_or_else(|| AgeskError::Unsupported {
            what: format!("showing {}", r.path.display()),
        })?;
        let (text, _) = read_text(&r.path)?.ok_or_else(|| not_found("config", file))?;
        let (text, redacted) = redact::redact(format, &text);
        Ok(RedactedDoc {
            file: r.id.clone(),
            path: r.path.clone(),
            format,
            text,
            redacted,
        })
    }

    fn persona_templates(&self) -> Vec<PersonaTemplate> {
        templates::persona_templates()
    }

    fn model_catalog(&self, runtime: RuntimeKind) -> Result<ModelCatalog, AgeskError> {
        let st = self.snapshot();
        let path = st.writer.roots.data_dir().join(models::FILE_NAME);
        let text = match read_text(&path)? {
            Some((text, _)) => text,
            None => {
                // First use: write the defaults so the user has a file to edit. A
                // concurrent first use finds the file there (Conflict) and reads it.
                let _w = self.write.lock().unwrap_or_else(|e| e.into_inner());
                match st
                    .writer
                    .write_text(&path, models::DEFAULT_TEXT, &Rev::absent())
                {
                    Ok(_) | Err(AgeskError::Conflict { .. }) => {}
                    Err(e) => return Err(e),
                }
                read_text(&path)?
                    .map(|(t, _)| t)
                    .unwrap_or_else(|| models::DEFAULT_TEXT.to_owned())
            }
        };
        let mut catalog = models::parse(&text, runtime).map_err(|message| {
            invalid(
                "models_parse",
                format!("{} is not valid: {message}", path.display()),
                Some(&path),
            )
        })?;
        if runtime == RuntimeKind::Pi
            && let Some(dir) = &st.adapters.get(RuntimeKind::Pi).paths().global_dir
        {
            models::merge_pi_models(&mut catalog, &dir.join("models.json"));
        }
        Ok(catalog)
    }

    fn list_skills(&self) -> Result<Vec<SkillSummary>, AgeskError> {
        let st = self.snapshot();
        Ok(st
            .skills()
            .into_iter()
            .map(|r| SkillSummary {
                id: r.id,
                description: r.dir.frontmatter.description.clone().unwrap_or_default(),
                path: r.dir.path.clone(),
                source: match (r.library, r.agent) {
                    (Some(i), _) => SkillSource::Library {
                        library: st.libraries[i].path.clone(),
                        managed_externally: r.managed,
                    },
                    (None, Some(agent)) => SkillSource::Agent { agent },
                    (None, None) => unreachable!("a skill is in a library or an agent"),
                },
                issues: r.dir.issues,
                used_by: r.used_by,
            })
            .collect())
    }

    fn validate_skill(&self, id: &SkillId) -> Result<Vec<SkillIssue>, AgeskError> {
        Ok(self.snapshot().skill(id)?.dir.issues)
    }

    fn read_skill(&self, id: &SkillId) -> Result<SkillDoc, AgeskError> {
        let st = self.snapshot();
        let r = st.skill(id)?;
        let path = r.dir.path.join("SKILL.md");
        let (text, rev) = read_text(&path)?.unwrap_or_else(|| (String::new(), Rev::absent()));
        let editable = st.skill_editable(&r);
        Ok(SkillDoc {
            id: r.id,
            path,
            text,
            rev,
            editable: editable.is_ok(),
            read_only_reason: editable.err(),
        })
    }

    fn save_skill(&self, id: &SkillId, text: &str, expected_rev: Rev) -> Result<Rev, AgeskError> {
        let (_w, st) = self.begin();
        let r = st.skill(id)?;
        let path = r.dir.path.join("SKILL.md");
        if let Err(reason) = st.skill_editable(&r) {
            return Err(read_only(&path, &reason));
        }
        let rev = st.writer.write_text(&path, text, &expected_rev)?;
        self.refresh(&st)?;
        Ok(rev)
    }

    fn create_skill(&self, req: CreateSkillRequest) -> Result<SkillId, AgeskError> {
        let (_w, st) = self.begin();
        let lib =
            match &req.library {
                Some(p) => {
                    let p = &expand_home(&self.cfg.home, p);
                    let c = p.canonicalize().map_err(|e| io_err(p, e))?;
                    st.libraries
                        .iter()
                        .find(|l| l.path == c)
                        .ok_or_else(|| not_found("library", p.display()))?
                }
                None => st.libraries.iter().find(|l| l.writable).ok_or_else(|| {
                    AgeskError::ReadOnly {
                        path: st
                            .libraries
                            .first()
                            .map(|l| l.path.clone())
                            .unwrap_or_default(),
                        reason: "no skill library is writable (Settings)".into(),
                    }
                })?,
            };
        if !lib.writable {
            return Err(read_only(
                &lib.path,
                "the library is not writable (Settings)",
            ));
        }
        let dir = lib.path.join(req.name.as_str());
        let md = dir.join("SKILL.md");
        let fm = skill::Frontmatter {
            name: Some(req.name.to_string()),
            description: Some(req.description.trim().to_owned()),
        };
        let errors: Vec<Issue> = skill::validate(&fm, req.name.as_str(), &md)
            .into_iter()
            .filter(|i| i.severity == Severity::Error)
            .collect();
        if !errors.is_empty() {
            return Err(AgeskError::Invalid { issues: errors });
        }
        if dir.symlink_metadata().is_ok()
            || st
                .skills()
                .iter()
                .any(|r| r.library.is_some() && r.dir.name() == req.name.as_str())
        {
            return Err(invalid(
                issue_code::SKILL_DUPLICATE,
                format!("a skill named `{}` already exists", req.name),
                Some(&dir),
            ));
        }
        st.writer.create_dir(&dir)?;
        st.writer.write_text(
            &md,
            &skill::template(req.name.as_str(), req.description.trim()),
            &Rev::absent(),
        )?;
        let st = self.refresh(&st)?;
        // The id of the new skill (normally its name).
        let id = st
            .skills()
            .into_iter()
            .find(|r| r.dir.canonical == dir)
            .map(|r| r.id)
            .unwrap_or(req.name);
        Ok(id)
    }

    fn delete_skill(&self, id: &SkillId) -> Result<PathBuf, AgeskError> {
        let (_w, st) = self.begin();
        let r = st.skill(id)?;
        if r.library.is_none() {
            return Err(AgeskError::Unsupported {
                what: "deleting a skill that is not in a library (use the agent's Files tab)"
                    .into(),
            });
        }
        if let Err(reason) = st.skill_editable(&r) {
            return Err(read_only(&r.dir.path, &reason));
        }
        let to = st.writer.trash(&r.dir.path)?;
        self.refresh(&st)?;
        Ok(to)
    }

    fn attach_skill(
        &self,
        agent: &AgentId,
        skill: &SkillId,
        mode: AttachMode,
    ) -> Result<(), AgeskError> {
        let (_w, st) = self.begin();
        let d = st.agent(agent)?;
        if !d.writable {
            return Err(read_only(&d.path, "the agent's root is not writable"));
        }
        let r = st.skill(skill)?;
        if r.library.is_none() {
            return Err(invalid(
                "skill_not_in_library",
                format!("`{skill}` is not in a library; only library skills can be attached"),
                Some(&r.dir.path),
            ));
        }
        let dir = st
            .adapter(d)
            .skills_dirs(&d.path)
            .into_iter()
            .next()
            .ok_or_else(|| AgeskError::Unsupported {
                what: format!("{} agents have no skills folder", d.runtime.as_str()),
            })?;
        let entry = dir.join(&r.dir.folder_name);
        let name = r.dir.name().to_owned();
        let clash = st.entries(d).into_iter().find(|e| {
            e.path.file_name() == entry.file_name()
                || skill::load(&e.path).is_ok_and(|s| s.name() == name)
        });
        if let Some(e) = clash {
            return Err(invalid(
                issue_code::SKILL_DUPLICATE,
                format!(
                    "{} already has a skill named `{name}` ({})",
                    d.id,
                    e.path.display()
                ),
                Some(&e.path),
            ));
        }
        if entry.symlink_metadata().is_ok() {
            return Err(invalid(
                issue_code::SKILL_DUPLICATE,
                format!("{} already exists", entry.display()),
                Some(&entry),
            ));
        }
        match mode {
            AttachMode::Symlink => st.writer.symlink_relative(&entry, &r.dir.canonical)?,
            AttachMode::Copy => st.writer.copy_dir(&r.dir.canonical, &entry)?,
        };
        self.refresh(&st).map(|_| ())
    }

    fn detach_skill(&self, agent: &AgentId, skill: &SkillId) -> Result<(), AgeskError> {
        let (_w, st) = self.begin();
        let d = st.agent(agent)?;
        if !d.writable {
            return Err(read_only(&d.path, "the agent's root is not writable"));
        }
        let e = st
            .entries(d)
            .into_iter()
            .find(|e| &e.id == skill)
            .ok_or_else(|| not_found("skill", skill))?;
        match e.state {
            AttachState::Linked { .. } | AttachState::Broken { .. } => {
                st.writer.remove_symlink(&e.path)?
            }
            AttachState::Copied { .. } => {
                st.writer.trash(&e.path)?;
            }
            AttachState::Local => {
                return Err(invalid(
                    "skill_local",
                    format!(
                        "{} exists only in this agent; agesk detaches only skills attached from a library",
                        e.path.display()
                    ),
                    Some(&e.path),
                ));
            }
        }
        self.refresh(&st).map(|_| ())
    }

    fn settings(&self) -> Result<Settings, AgeskError> {
        Ok(self.snapshot().settings.clone())
    }

    fn save_settings(&self, settings: Settings) -> Result<(), AgeskError> {
        if settings.keep_versions == 0 {
            return Err(invalid(
                "settings_keep_versions",
                "keep at least one backup per file".into(),
                None,
            ));
        }
        let (_w, st) = self.begin();
        let text = toml::to_string_pretty(&settings).map_err(|e| AgeskError::Internal {
            message: format!("cannot write settings: {e}"),
        })?;
        let path = st.writer.roots.data_dir().join(SETTINGS_FILE);
        let current = read_text(&path)?
            .map(|(_, r)| r)
            .unwrap_or_else(Rev::absent);
        // Build first: settings that cannot be applied are not saved.
        let new_state = State::build(&self.cfg, settings, Vec::new())?;
        st.writer.write_text(&path, &text, &current)?;
        self.install(new_state);
        Ok(())
    }

    fn data_dir(&self) -> PathBuf {
        self.snapshot().writer.roots.data_dir().to_path_buf()
    }

    fn watch_paths(&self) -> Vec<PathBuf> {
        let st = self.snapshot();
        let mut out: Vec<PathBuf> = st
            .writer
            .roots
            .roots()
            .iter()
            .map(|r| r.path.clone())
            .collect();
        // Registry manifests of adopted global agents.
        out.push(st.writer.roots.data_dir().join("agents"));
        out
    }

    fn rescan(&self) -> Result<ScanReport, AgeskError> {
        let start = Instant::now();
        let (_w, st) = self.begin();
        let st = self.refresh(&st)?;
        let skills = st.skills().len();
        let mut issues = st.issues.clone();
        issues.extend(st.agents.iter().flat_map(|a| {
            a.issues
                .iter()
                .filter(|i| i.severity == Severity::Error)
                .cloned()
        }));
        Ok(ScanReport {
            agents: st.agents.len(),
            skills,
            issues,
            duration_ms: start.elapsed().as_millis() as u64,
        })
    }
}
