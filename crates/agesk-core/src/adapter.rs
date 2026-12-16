//! Runtime adapters: where each runtime keeps persona, skills and config.
//!
//! Every path list is data ([`AdapterPaths`]), overridable from settings. Defaults follow
//! `docs/ADAPTERS.md`. An adapter knows two layouts: the runtime's global folder
//! (`~/.claude`, `~/.pi/agent`) and a project folder.

use agesk_protocol::RuntimeKind;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file and folder names of one layout, relative to the agent's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// Context/persona files, most preferred first. See [`Layout::exclusive_persona`].
    pub persona: Vec<String>,
    /// When `true`, the runtime loads only the first persona file that exists (Pi's
    /// `AGENTS.override.md` > `AGENTS.md` > `CLAUDE.md`); when `false`, all that exist.
    #[serde(default)]
    pub exclusive_persona: bool,
    /// Extra persona-like files that are always shown when they exist (`SYSTEM.md`).
    #[serde(default)]
    pub extra_persona: Vec<String>,
    pub skills: Vec<String>,
    pub config: Vec<String>,
    /// Files whose presence marks a folder as this runtime's.
    pub markers: Vec<String>,
}

/// Paths of one runtime. `global_dir` is absolute; layouts are relative.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterPaths {
    pub global_dir: Option<PathBuf>,
    pub global: Layout,
    pub project: Layout,
    /// Whether the runtime discovers skills recursively below its skills folders.
    #[serde(default)]
    pub recursive_skills: bool,
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

impl AdapterPaths {
    pub fn claude_code(home: &Path) -> Self {
        Self {
            global_dir: Some(home.join(".claude")),
            global: Layout {
                persona: s(&["CLAUDE.md"]),
                exclusive_persona: false,
                extra_persona: vec![],
                skills: s(&["skills"]),
                config: s(&["settings.json"]),
                markers: vec![],
            },
            project: Layout {
                persona: s(&["CLAUDE.md", ".claude/CLAUDE.md", "CLAUDE.local.md"]),
                exclusive_persona: false,
                extra_persona: vec![],
                skills: s(&[".claude/skills"]),
                config: s(&[".claude/settings.json", ".claude/settings.local.json"]),
                markers: s(&[
                    "CLAUDE.md",
                    ".claude/CLAUDE.md",
                    ".claude/settings.json",
                    ".claude/skills",
                ]),
            },
            recursive_skills: false,
        }
    }

    pub fn pi(home: &Path) -> Self {
        let context = s(&[
            "AGENTS.override.md",
            "AGENTS.md",
            "AGENTS.MD",
            "CLAUDE.md",
            "CLAUDE.MD",
        ]);
        Self {
            global_dir: Some(home.join(".pi/agent")),
            global: Layout {
                persona: context.clone(),
                exclusive_persona: true,
                extra_persona: s(&["SYSTEM.md", "APPEND_SYSTEM.md"]),
                skills: s(&["skills"]),
                config: s(&[
                    "settings.json",
                    "models.json",
                    "mcp.json",
                    "keybindings.json",
                ]),
                markers: vec![],
            },
            project: Layout {
                persona: context,
                exclusive_persona: true,
                extra_persona: s(&[".pi/SYSTEM.md", ".pi/APPEND_SYSTEM.md"]),
                skills: s(&[".pi/skills", ".agents/skills"]),
                config: s(&[".pi/settings.json", ".pi/mcp.json"]),
                markers: s(&[".pi", "AGENTS.md", "AGENTS.override.md"]),
            },
            recursive_skills: true,
        }
    }

    pub fn generic() -> Self {
        let layout = Layout {
            persona: s(&["persona.md"]),
            exclusive_persona: false,
            extra_persona: vec![],
            skills: s(&["skills"]),
            config: vec![],
            markers: s(&["persona.md"]),
        };
        Self {
            global_dir: None,
            global: layout.clone(),
            project: layout,
            recursive_skills: false,
        }
    }
}

/// A persona file as an adapter sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersonaCandidate {
    /// Relative to the agent's folder.
    pub rel: String,
    pub path: PathBuf,
    pub exists: bool,
}

/// One file or folder to create when scaffolding an agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScaffoldItem {
    Dir(PathBuf),
    File { path: PathBuf, text: String },
}

/// What the new-agent wizard chose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentTemplate {
    pub name: String,
    /// The persona's text; a short default when `None`.
    pub persona: Option<String>,
}

/// A runtime's knowledge of folders. Scaffolding returns a plan; the service executes it
/// through the write boundary, so adapters never touch the disk for writing.
pub trait RuntimeAdapter: Send + Sync {
    fn kind(&self) -> RuntimeKind;
    fn paths(&self) -> &AdapterPaths;

    /// Whether `dir` is the runtime's global folder.
    fn is_global(&self, dir: &Path) -> bool {
        match &self.paths().global_dir {
            Some(g) => same_path(g, dir),
            None => false,
        }
    }

    fn layout(&self, dir: &Path) -> &Layout {
        if self.is_global(dir) {
            &self.paths().global
        } else {
            &self.paths().project
        }
    }

    /// Whether `dir` looks like an agent folder of this runtime.
    fn detect(&self, dir: &Path) -> bool {
        self.is_global(dir)
            || self
                .paths()
                .project
                .markers
                .iter()
                .any(|m| dir.join(m).exists())
    }

    /// The persona files agesk edits, preferred first. For an exclusive runtime, the one
    /// file the runtime loads (or the default it would load, when none exists).
    fn persona_files(&self, agent: &Path) -> Vec<PersonaCandidate> {
        let layout = self.layout(agent);
        let cand = |rel: &String| {
            let path = agent.join(rel);
            PersonaCandidate {
                rel: rel.clone(),
                exists: path.is_file(),
                path,
            }
        };
        let mut out: Vec<PersonaCandidate> = if layout.exclusive_persona {
            let all: Vec<_> = layout.persona.iter().map(cand).collect();
            let chosen = all
                .iter()
                .find(|c| c.exists)
                .cloned()
                .or_else(|| all.iter().find(|c| c.rel == "AGENTS.md").cloned())
                .or_else(|| all.first().cloned());
            chosen.into_iter().collect()
        } else {
            let all: Vec<_> = layout.persona.iter().map(cand).collect();
            let existing: Vec<_> = all.iter().filter(|c| c.exists).cloned().collect();
            if existing.is_empty() {
                all.into_iter().take(1).collect()
            } else {
                existing
            }
        };
        out.extend(layout.extra_persona.iter().map(cand).filter(|c| c.exists));
        out
    }

    /// Other persona files the runtime also loads for `workdir`, shown read-only: the
    /// global folder's and those of every parent folder.
    fn persona_layers(&self, agent: &Path, workdir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if !self.is_global(agent)
            && let Some(g) = &self.paths().global_dir
        {
            let gl = &self.paths().global;
            out.extend(first_or_all(g, &gl.persona, gl.exclusive_persona));
        }
        if self.paths().global_dir.is_none() || self.is_global(agent) {
            return out;
        }
        // Parent folders of the workdir, from the filesystem root down to the nearest.
        // Only top-level context files count there (not `.claude/CLAUDE.md`).
        let top_level: Vec<String> = self
            .paths()
            .project
            .persona
            .iter()
            .filter(|n| !n.contains('/'))
            .cloned()
            .collect();
        let exclusive = self.paths().project.exclusive_persona;
        let mut parents = Vec::new();
        let mut dir = workdir.parent();
        while let Some(d) = dir {
            if !same_path(d, agent) {
                parents.extend(first_or_all(d, &top_level, exclusive).into_iter().rev());
            }
            dir = d.parent();
        }
        parents.reverse();
        out.extend(parents);
        out
    }

    fn skills_dirs(&self, agent: &Path) -> Vec<PathBuf> {
        self.layout(agent)
            .skills
            .iter()
            .map(|s| agent.join(s))
            .collect()
    }

    fn config_files(&self, agent: &Path) -> Vec<PathBuf> {
        self.layout(agent)
            .config
            .iter()
            .map(|s| agent.join(s))
            .filter(|p| p.is_file())
            .collect()
    }

    /// Files and folders of a new agent at `agent`.
    fn scaffold_plan(&self, agent: &Path, tpl: &AgentTemplate) -> Vec<ScaffoldItem> {
        let layout = &self.paths().project;
        let mut plan = vec![ScaffoldItem::Dir(agent.to_path_buf())];
        let persona_rel = if layout.exclusive_persona {
            layout
                .persona
                .iter()
                .find(|p| *p == "AGENTS.md")
                .or(layout.persona.first())
        } else {
            layout.persona.first()
        };
        if let Some(rel) = persona_rel {
            let text = tpl
                .persona
                .clone()
                .unwrap_or_else(|| format!("# {}\n\nDescribe this agent's role here.\n", tpl.name));
            plan.push(ScaffoldItem::File {
                path: agent.join(rel),
                text,
            });
        }
        if let Some(skills) = layout.skills.first() {
            plan.push(ScaffoldItem::Dir(agent.join(skills)));
        }
        plan
    }
}

fn first_or_all(dir: &Path, names: &[String], exclusive: bool) -> Vec<PathBuf> {
    let existing = names.iter().map(|n| dir.join(n)).filter(|p| p.is_file());
    if exclusive {
        existing.take(1).collect()
    } else {
        existing.collect()
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

/// An adapter driven entirely by its [`AdapterPaths`].
#[derive(Clone, Debug)]
pub struct Adapter {
    kind: RuntimeKind,
    paths: AdapterPaths,
}

impl Adapter {
    pub fn new(kind: RuntimeKind, paths: AdapterPaths) -> Self {
        Self { kind, paths }
    }
}

impl RuntimeAdapter for Adapter {
    fn kind(&self) -> RuntimeKind {
        self.kind
    }
    fn paths(&self) -> &AdapterPaths {
        &self.paths
    }
}

/// The adapters of every supported runtime.
#[derive(Clone, Debug)]
pub struct Adapters {
    pub claude_code: Adapter,
    pub pi: Adapter,
    pub generic: Adapter,
}

impl Adapters {
    /// The defaults for a user whose home folder is `home`.
    pub fn defaults(home: &Path) -> Self {
        Self {
            claude_code: Adapter::new(RuntimeKind::ClaudeCode, AdapterPaths::claude_code(home)),
            pi: Adapter::new(RuntimeKind::Pi, AdapterPaths::pi(home)),
            generic: Adapter::new(RuntimeKind::Generic, AdapterPaths::generic()),
        }
    }

    pub fn get(&self, kind: RuntimeKind) -> &Adapter {
        match kind {
            RuntimeKind::ClaudeCode => &self.claude_code,
            RuntimeKind::Pi => &self.pi,
            RuntimeKind::Generic => &self.generic,
        }
    }

    /// The runtime of a folder without a manifest: `preferred` first, then Claude Code,
    /// Pi, generic.
    pub fn detect(&self, dir: &Path, preferred: Option<RuntimeKind>) -> Option<RuntimeKind> {
        let order = [
            RuntimeKind::ClaudeCode,
            RuntimeKind::Pi,
            RuntimeKind::Generic,
        ];
        preferred
            .into_iter()
            .chain(order)
            .find(|k| self.get(*k).detect(dir))
    }

    /// The runtime whose global folder `dir` is.
    pub fn global_of(&self, dir: &Path) -> Option<RuntimeKind> {
        [RuntimeKind::ClaudeCode, RuntimeKind::Pi]
            .into_iter()
            .find(|k| self.get(*k).is_global(dir))
    }
}
