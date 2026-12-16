//! UI state: one `Copy` bundle of signals ([`Ui`]) shared by every view, and the one way
//! views reach the disk: [`Ui::call`], which runs an `AgeskService` method on a worker
//! thread (`blocking`) and writes signals back on the engine thread.

use agesk_protocol::*;
use agesk_service::AgeskService;
use nsh_core::prelude::*;
use std::sync::Arc;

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
}

/// A form shown over the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Modal {
    NewAgent,
    Adopt(AgentId),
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
            config: signal(None),
            focus_search: signal(0),
            modal: signal(None),
            skill_doc: signal(None),
            skill_draft: signal(String::new()),
            skill_loaded: signal(0),
            settings: signal(None),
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

    pub fn tell(self, msg: impl Into<String>) {
        self.notice.set(Some(msg.into()));
        self.error.set(None);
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
                self.loaded.update(|n| *n += 1);
            },
        );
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
}
