//! UI state: one `Copy` bundle of signals ([`Ui`]) shared by every view, and the one way
//! views reach the disk: [`Ui::call`], which runs an `AgeskService` method on a worker
//! thread (`blocking`) and writes signals back on the engine thread.

use agesk_protocol::*;
use agesk_service::AgeskService;
use nsh_core::prelude::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The service, as the context value the root provides (tests inject a `LocalService`
/// on a temp folder through it).
#[derive(Clone)]
pub struct Svc(pub Arc<dyn AgeskService>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Agents,
    Skills,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Persona,
    Skills,
    Channels,
    Files,
    Config,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Persona,
        Tab::Skills,
        Tab::Channels,
        Tab::Files,
        Tab::Config,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Tab::Persona => "Persona",
            Tab::Skills => "Skills",
            Tab::Channels => "Channels",
            Tab::Files => "Files",
            Tab::Config => "Config",
        }
    }
}

/// The open persona file in the editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Editing {
    pub agent: AgentId,
    pub doc: PersonaDoc,
    pub editable: bool,
}

/// The persona history panel: the backups of the open file and the one being looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryView {
    pub versions: Vec<FileVersion>,
    /// Index into `versions` and that backup's text.
    pub selected: Option<(usize, String)>,
}

/// A save refused because the file changed on disk.
#[derive(Clone, Debug, PartialEq)]
pub struct ConflictState {
    pub path: String,
    pub current_rev: Rev,
}

/// Every piece of UI state. `Copy`: views capture it freely.
#[derive(Clone, Copy)]
pub struct Ui {
    svc: Stored<Arc<dyn AgeskService>>,
    /// The shell's owner: tasks run under it so a view that is rebuilt does not cancel them.
    owner: Stored<Owner>,
    pub section: Signal<Section>,
    pub tab: Signal<Tab>,
    pub filter: Signal<String>,
    pub agents: Signal<Vec<AgentSummary>>,
    pub agent: Signal<Option<AgentId>>,
    pub detail: Signal<Option<AgentDetail>>,
    pub skills: Signal<Vec<SkillSummary>>,
    pub skill: Signal<Option<SkillId>>,
    /// The last error, shown in the status bar until dismissed.
    pub error: Signal<Option<String>>,
    pub notice: Signal<Option<String>>,
    pub busy: Signal<u32>,
    /// Persona editor: the file shown, its draft, and a counter the editor's `value` follows
    /// (bumped when a file is loaded, so typing does not reset the editor).
    pub editing: Signal<Option<Editing>>,
    pub draft: Signal<String>,
    pub loaded: Signal<u64>,
    pub conflict: Signal<Option<ConflictState>>,
    /// Persona history panel, shown instead of the editor while `Some`.
    pub history: Signal<Option<HistoryView>>,
    /// Config tab: the redacted file shown.
    pub config: Signal<Option<RedactedDoc>>,
    /// Bumped by Cmd+F to focus the search field.
    pub focus_search: Signal<u64>,
    /// A form shown in the detail pane (wizard, adopt, new skill).
    pub modal: Signal<Option<Modal>>,
    /// Skill Library: the open `SKILL.md`, its draft, and a load counter.
    pub skill_doc: Signal<Option<SkillDoc>>,
    pub skill_draft: Signal<String>,
    pub skill_loaded: Signal<u64>,
    pub settings: Signal<Option<Settings>>,
    /// Bumped to start a new file watcher; a running watch loop stops when it changes.
    watch_gen: Signal<u64>,
}

/// A form shown over the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    NewAgent,
    Adopt(AgentId),
    EditAgent(AgentId),
    NewSkill,
}

/// A readable message for an error: the path and the cause.
pub fn describe(e: &AgeskError) -> String {
    match e {
        AgeskError::Invalid { issues } => {
            let parts: Vec<String> = issues
                .iter()
                .map(|i| match &i.path {
                    Some(p) => format!("{} ({})", i.message, p.display()),
                    None => i.message.clone(),
                })
                .collect();
            parts.join("; ")
        }
        other => other.to_string(),
    }
}

impl Ui {
    pub fn new(svc: Arc<dyn AgeskService>) -> Self {
        Ui {
            svc: stored(svc),
            owner: stored(Owner::current()),
            section: signal(Section::Agents),
            tab: signal(Tab::Persona),
            filter: signal(String::new()),
            agents: signal(Vec::new()),
            agent: signal(None),
            detail: signal(None),
            skills: signal(Vec::new()),
            skill: signal(None),
            error: signal(None),
            notice: signal(None),
            busy: signal(0),
            editing: signal(None),
            draft: signal(String::new()),
            loaded: signal(0),
            conflict: signal(None),
            history: signal(None),
            config: signal(None),
            focus_search: signal(0),
            modal: signal(None),
            skill_doc: signal(None),
            skill_draft: signal(String::new()),
            skill_loaded: signal(0),
            settings: signal(None),
            watch_gen: signal(0),
        }
    }

    pub fn service(&self) -> Arc<dyn AgeskService> {
        self.svc.get()
    }

    /// Runs `f` on a worker thread; `done` gets its result on the engine thread.
    pub fn call_with<T: Send + 'static>(
        self,
        f: impl FnOnce(&dyn AgeskService) -> Result<T, AgeskError> + Send + 'static,
        done: impl FnOnce(Result<T, AgeskError>) + 'static,
    ) {
        let svc = self.svc.get();
        let owner = self.owner.get();
        self.busy.update(|n| *n += 1);
        owner.run(move || {
            spawn(async move {
                let r = blocking(move || f(svc.as_ref())).await;
                self.busy.update(|n| *n = n.saturating_sub(1));
                done(r.unwrap_or_else(|e| {
                    Err(AgeskError::Internal {
                        message: e.to_string(),
                    })
                }));
            });
        });
    }

    /// [`Self::call_with`] that reports errors in the status bar and calls `done` on success.
    pub fn call<T: Send + 'static>(
        self,
        f: impl FnOnce(&dyn AgeskService) -> Result<T, AgeskError> + Send + 'static,
        done: impl FnOnce(T) + 'static,
    ) {
        self.call_with(f, move |r| match r {
            Ok(v) => done(v),
            Err(e) => self.fail(&e),
        });
    }

    pub fn fail(self, e: &AgeskError) {
        self.error.set(Some(describe(e)));
    }

    /// Shows a confirmation in the status bar; it goes away by itself after a few seconds
    /// (errors stay until dismissed).
    pub fn tell(self, msg: impl Into<String>) {
        let msg: String = msg.into();
        self.notice.set(Some(msg.clone()));
        self.error.set(None);
        self.owner.get().run(move || {
            set_timeout(Duration::from_secs(6), move || {
                if self
                    .notice
                    .with_untracked(|n| n.as_deref() == Some(msg.as_str()))
                {
                    self.notice.set(None);
                }
            });
        });
    }

    /// Reloads the agent list, and the open agent's detail.
    pub fn load_agents(self) {
        self.call(
            |s| s.list_agents(),
            move |list| {
                self.agents.set(list);
                if let Some(id) = self.agent.get_untracked() {
                    self.load_detail(id);
                }
            },
        );
    }

    pub fn load_settings(self) {
        self.call(|s| s.settings(), move |st| self.settings.set(Some(st)));
    }

    pub fn load_skills(self) {
        self.call(|s| s.list_skills(), move |list| self.skills.set(list));
    }

    /// Rescans the disk, then reloads everything.
    pub fn rescan(self) {
        self.call(
            |s| s.rescan(),
            move |r| {
                self.tell(format!(
                    "Rescanned: {} agents, {} skills in {} ms{}",
                    r.agents,
                    r.skills,
                    r.duration_ms,
                    if r.issues.is_empty() {
                        String::new()
                    } else {
                        format!(", {} issue(s)", r.issues.len())
                    }
                ));
                self.load_agents();
                self.load_skills();
            },
        );
    }

    pub fn select_agent(self, id: AgentId) {
        if self.agent.get_untracked().as_ref() != Some(&id) {
            self.editing.set(None);
            self.config.set(None);
            self.conflict.set(None);
            self.history.set(None);
        }
        self.agent.set(Some(id.clone()));
        self.load_detail(id);
    }

    pub fn load_detail(self, id: AgentId) {
        let id2 = id.clone();
        self.call_with(
            move |s| s.get_agent(&id2),
            move |r| match r {
                Ok(d) => {
                    if self.agent.get_untracked().as_ref() == Some(&id) {
                        let first = d.persona_files.first().map(|f| (f.id.clone(), f.editable));
                        let open_same = self
                            .editing
                            .get_untracked()
                            .is_some_and(|e| e.agent == d.summary.id);
                        self.detail.set(Some(d));
                        if !open_same && let Some((file, editable)) = first {
                            self.open_persona(id, file, editable);
                        }
                    }
                }
                Err(AgeskError::NotFound { .. }) => {
                    self.agent.set(None);
                    self.detail.set(None);
                    self.editing.set(None);
                }
                Err(e) => self.fail(&e),
            },
        );
    }

    /// Loads a persona file into the editor (discarding the draft).
    pub fn open_persona(self, agent: AgentId, file: PersonaFileId, editable: bool) {
        let a = agent.clone();
        self.call(
            move |s| s.read_persona(&a, &file),
            move |doc| {
                self.draft.set(doc.text.clone());
                self.editing.set(Some(Editing {
                    agent,
                    doc,
                    editable,
                }));
                self.conflict.set(None);
                self.history.set(None);
                self.loaded.update(|n| *n += 1);
            },
        );
    }

    /// Opens the history panel for the persona file in the editor.
    pub fn open_history(self) {
        let Some(e) = self.editing.get_untracked() else {
            return;
        };
        let (agent, file) = (e.agent, e.doc.file);
        self.call(
            move |s| s.persona_versions(&agent, &file),
            move |versions| {
                self.history.set(Some(HistoryView {
                    versions,
                    selected: None,
                }))
            },
        );
    }

    /// Loads one backup of the open persona file into the history panel.
    pub fn pick_version(self, index: usize) {
        let Some(e) = self.editing.get_untracked() else {
            return;
        };
        let Some(v) = self
            .history
            .with_untracked(|h| h.as_ref().and_then(|h| h.versions.get(index).cloned()))
        else {
            return;
        };
        let (agent, file) = (e.agent, e.doc.file);
        self.call(
            move |s| s.read_persona_version(&agent, &file, &v.path),
            move |text| {
                self.history.update(|h| {
                    if let Some(h) = h {
                        h.selected = Some((index, text));
                    }
                })
            },
        );
    }

    /// Puts a backup's text in the editor as an unsaved draft (saved with ⌘S like any
    /// edit, which also backs up the text it replaces).
    pub fn load_version_into_editor(self, text: String) {
        self.draft.set(text);
        self.history.set(None);
        self.loaded.update(|n| *n += 1);
        self.tell("Loaded an earlier version into the editor. Save (⌘S) to keep it, or Revert.");
    }

    /// Whether the draft differs from the file as loaded.
    pub fn dirty(self) -> bool {
        self.editing.with(|e| {
            e.as_ref()
                .is_some_and(|e| e.editable && e.doc.text != self.draft.get())
        })
    }

    /// Runs `then` now, or after the user agrees to drop unsaved persona edits.
    pub fn guard(self, then: impl FnOnce() + 'static) {
        if !self.dirty() {
            then();
            return;
        }
        let shown = nsh_base::alert_dialog()
            .title("Discard unsaved changes?")
            .description("The persona file you are editing has changes that are not saved.")
            .cancel("cancel", "Keep Editing")
            .destructive("discard", "Discard")
            .show();
        self.owner.get().run(move || {
            spawn(async move {
                if shown.await.ok().and_then(|r| r.action).as_deref() == Some("discard") {
                    self.editing.set(None);
                    then();
                }
            });
        });
    }

    pub fn open_config(self, agent: AgentId, file: ConfigFileId) {
        self.call(
            move |s| s.read_config(&agent, &file),
            move |doc| self.config.set(Some(doc)),
        );
    }

    pub fn select_skill(self, id: SkillId) {
        self.skill.set(Some(id.clone()));
        self.modal.set(None);
        self.call(
            move |s| s.read_skill(&id),
            move |doc| {
                self.skill_draft.set(doc.text.clone());
                self.skill_doc.set(Some(doc));
                self.skill_loaded.update(|n| *n += 1);
            },
        );
    }

    pub fn skill_dirty(self) -> bool {
        self.skill_doc.with(|d| {
            d.as_ref()
                .is_some_and(|d| d.editable && d.text != self.skill_draft.get())
        })
    }

    /// Reloads agents and skills after a change to skills.
    pub fn skills_changed(self) {
        self.load_skills();
        self.load_agents();
    }

    // --- outside changes ---------------------------------------------------------

    /// Watches the service's folders and rescans when something changes outside agesk.
    /// Calling it again (after the settings changed the roots) replaces the running watch.
    pub fn start_watch(self) {
        self.watch_gen.update(|n| *n += 1);
        let generation = self.watch_gen.get_untracked();
        let svc = self.svc.get();
        let current = move || self.watch_gen.get_untracked() == generation;
        self.owner.get().run(move || {
            spawn(async move {
                let started = blocking(move || {
                    let paths = svc.watch_paths();
                    if paths.is_empty() {
                        return Ok(None);
                    }
                    agesk_service::watch::FsWatch::start(&paths).map(Some)
                })
                .await;
                let mut w = match started {
                    Ok(Ok(Some(w))) => w,
                    Ok(Ok(None)) => return,
                    Ok(Err(e)) => {
                        self.fail(&e);
                        return;
                    }
                    Err(_) => return,
                };
                loop {
                    if !current() {
                        return;
                    }
                    let next = blocking(move || {
                        let batch = w.next_batch(
                            Duration::from_secs(2),
                            Duration::from_millis(400),
                            Duration::from_secs(2),
                        );
                        (w, batch)
                    })
                    .await;
                    let Ok((back, batch)) = next else { return };
                    w = back;
                    match batch {
                        None => return,
                        Some(changed) if !changed.is_empty() && current() => {
                            self.outside_change(changed)
                        }
                        Some(_) => {}
                    }
                }
            });
        });
    }

    /// Something changed on disk outside agesk: rescan quietly, then bring the open
    /// persona, skill and config file up to date.
    fn outside_change(self, _changed: Vec<PathBuf>) {
        self.call(
            |s| s.rescan(),
            move |_| {
                self.load_agents();
                self.load_skills();
                self.recheck_persona();
                self.recheck_skill();
                if let (Some(agent), Some(doc)) =
                    (self.agent.get_untracked(), self.config.get_untracked())
                {
                    self.open_config(agent, doc.file);
                }
            },
        );
    }

    /// Reloads the open persona file if it changed on disk; keeps unsaved edits.
    fn recheck_persona(self) {
        let Some(e) = self.editing.get_untracked() else {
            return;
        };
        let (agent, file) = (e.agent.clone(), e.doc.file.clone());
        self.call_with(
            move |s| s.read_persona(&agent, &file),
            move |r| {
                let Ok(doc) = r else { return };
                let still_open = self.editing.with_untracked(|cur| {
                    cur.as_ref()
                        .is_some_and(|c| c.agent == e.agent && c.doc.file == e.doc.file)
                });
                if !still_open || self.editing.with_untracked(|c| {
                    c.as_ref().is_some_and(|c| c.doc.rev == doc.rev)
                }) {
                    return;
                }
                if !self.dirty() || self.draft.get_untracked() == doc.text {
                    let reload = self.draft.get_untracked() != doc.text;
                    self.editing.update(|c| {
                        if let Some(c) = c {
                            c.doc = doc.clone();
                        }
                    });
                    if reload {
                        self.draft.set(doc.text.clone());
                        self.history.set(None);
                        self.loaded.update(|n| *n += 1);
                        self.tell(format!("Reloaded {}: it changed on disk", doc.path.display()));
                    }
                } else {
                    self.tell(format!(
                        "{} changed on disk. Your unsaved edits are kept; saving will ask what to do.",
                        doc.path.display()
                    ));
                }
            },
        );
    }

    /// Reloads the open `SKILL.md` if it changed on disk; keeps unsaved edits.
    fn recheck_skill(self) {
        let Some(id) = self.skill.get_untracked() else {
            return;
        };
        let Some(old) = self.skill_doc.get_untracked() else {
            return;
        };
        self.call_with(
            move |s| s.read_skill(&id),
            move |r| {
                let Ok(doc) = r else { return };
                if doc.rev == old.rev
                    || self
                        .skill_doc
                        .with_untracked(|d| d.as_ref().map(|d| d.id.clone()))
                        != Some(doc.id.clone())
                {
                    return;
                }
                if !self.skill_dirty() || self.skill_draft.get_untracked() == doc.text {
                    let reload = self.skill_draft.get_untracked() != doc.text;
                    self.skill_doc.set(Some(doc.clone()));
                    if reload {
                        self.skill_draft.set(doc.text.clone());
                        self.skill_loaded.update(|n| *n += 1);
                        self.tell(format!(
                            "Reloaded {}: it changed on disk",
                            doc.path.display()
                        ));
                    }
                } else {
                    self.tell(format!(
                        "{} changed on disk. Your unsaved edits are kept.",
                        doc.path.display()
                    ));
                }
            },
        );
    }
}
