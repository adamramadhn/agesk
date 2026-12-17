//! The Agents section: the list (grouped by runtime, filtered) and the detail pane.

use super::widgets::*;
use crate::state::{Modal, Section, Tab, Ui};
use agesk_protocol::*;
use nsh_base::{button, theme};
use nsh_core::element::input;
use nsh_core::prelude::*;

fn runtime_label(k: RuntimeKind) -> &'static str {
    match k {
        RuntimeKind::ClaudeCode => "CLAUDE CODE",
        RuntimeKind::Pi => "PI",
        RuntimeKind::Generic => "GENERIC",
    }
}

fn has_error(issues: &[Issue]) -> bool {
    issues.iter().any(|i| i.severity == Severity::Error)
}

/// The badges of an agent.
pub fn agent_badges(a: &AgentSummary) -> View {
    let mut r = row().gap_1();
    if !a.adopted() {
        r = r.child(badge_tip(
            "not adopted",
            Tone::Neutral,
            "No agesk manifest yet. Persona and skills work without one; adopt the agent to give it channels and a model.",
        ));
    }
    if !a.writable {
        r = r.child(badge_tip(
            "read-only",
            Tone::Neutral,
            "Its folder is in a root agesk may not write to: you can look, not edit. Mark the root writable in Settings to edit it.",
        ));
    }
    if has_error(&a.issues) {
        r = r.child(badge_tip(
            "error",
            Tone::Error,
            "Something is wrong with this agent. Open it to see the problem under its name.",
        ));
    }
    r
}

/// The middle pane: search, "New agent", the grouped list.
pub fn agent_list(ui: Ui) -> impl IntoElement {
    view()
        .flex_1()
        .bg(move || theme().background)
        .child(
            view()
                .p_2()
                .gap_2()
                .border_b_1()
                .border_color(move || theme().border)
                .child(
                    input()
                        .test_id("search")
                        .placeholder("Search agents")
                        .auto_focus(move || ui.focus_search.get() > 0)
                        .on_change(move |s: &str| ui.filter.set(s.to_owned()))
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(move || theme().input)
                        .text_size(px(13.0))
                        .text_color(move || theme().foreground),
                )
                .child(row().child(primary_btn("New agent", move || {
                    ui.modal.set(Some(Modal::NewAgent))
                }))),
        )
        // First run: nothing is writable, so say why nothing can be edited yet.
        .child(dynamic(move || {
            let read_only = ui.settings.with(|s| {
                s.as_ref()
                    .is_some_and(|s| !s.roots.iter().any(|r| r.writable))
            });
            if !read_only {
                return vec![];
            }
            vec![
                view()
                    .p_2()
                    .child(note(
                        "agesk is only reading your folders. To create or edit agents, mark a folder writable in Settings (start with one project folder).",
                        Some((
                            "Open Settings".into(),
                            Box::new(move || ui.section.set(Section::Settings)),
                        )),
                    ))
                    .into_element(),
            ]
        }))
        .child(scroll().flex_1().child(dynamic(move || {
            let q = ui.filter.get().to_lowercase();
            let agents: Vec<AgentSummary> = ui
                .agents
                .get()
                .into_iter()
                .filter(|a| {
                    q.is_empty()
                        || a.name.to_lowercase().contains(&q)
                        || a.id.as_str().contains(&q)
                        || a.path.to_string_lossy().to_lowercase().contains(&q)
                })
                .collect();
            if agents.is_empty() {
                let msg = if ui.agents.with(|a| a.is_empty()) {
                    "No agents yet. agesk looks for them in the roots listed in Settings: add the folder that holds your agents there, or create one with New agent."
                } else {
                    "No agent matches the search. It looks in names, ids and paths."
                };
                return vec![view().p_4().child(muted(msg)).into_element()];
            }
            let mut out = Vec::new();
            let mut last = None;
            for a in agents {
                if last != Some(a.runtime) {
                    last = Some(a.runtime);
                    out.push(
                        view()
                            .px_3()
                            .pt_3()
                            .pb_1()
                            .child(heading(runtime_label(a.runtime)))
                            .into_element(),
                    );
                }
                out.push(agent_row(ui, a).into_element());
            }
            out
        })))
}

fn agent_row(ui: Ui, a: AgentSummary) -> impl IntoElement {
    let id = a.id.clone();
    let id2 = a.id.clone();
    let path = a.path.display().to_string();
    button()
        .test_id(&format!("agent-{}", a.id))
        .accessibility_label(SharedString::from(a.name.clone()))
        .px_3()
        .py_2()
        .gap_1()
        .bg(move || {
            if ui.agent.with(|s| s.as_ref() == Some(&id2)) {
                theme().accent
            } else {
                theme().background
            }
        })
        .child(
            row()
                .child(body(a.name.clone()))
                .child(view().flex_1())
                .child(agent_badges(&a)),
        )
        .child(muted(path).truncate())
        .on_press(move || {
            let id = id.clone();
            ui.guard(move || ui.select_agent(id))
        })
}

/// The right pane.
pub fn agent_detail(ui: Ui) -> impl IntoElement {
    // Re-made only when another agent is shown or its summary changes.
    let summary = computed(move || ui.detail.with(|d| d.as_ref().map(|d| d.summary.clone())));
    view().flex_1().child(dynamic(move || match summary.get() {
        None => vec![
            empty(
                "No agent selected",
                "Choose an agent from the list, or press ⌘N to create one.",
            )
            .into_element(),
        ],
        Some(s) => vec![
            header(ui, &s).into_element(),
            tabs(ui).into_element(),
            tab_body(ui).into_element(),
        ],
    }))
}

fn header(ui: Ui, s: &AgentSummary) -> impl IntoElement {
    let path = s.path.clone();
    let id = s.id.clone();
    let storage = match s.storage {
        ManifestStorage::Inline => "agent.toml in the folder",
        ManifestStorage::Registry => "manifest in agesk's registry",
        ManifestStorage::Ephemeral => "no manifest yet",
    };
    let mut actions = row().flex_wrap();
    if s.runtime != RuntimeKind::Generic {
        let (lid, cli) = (
            s.id.clone(),
            match s.runtime {
                RuntimeKind::Pi => "pi",
                _ => "claude",
            },
        );
        actions = actions.child(
            view()
                .tooltip(tip(format!(
                    "Opens your terminal app in this agent's folder and runs `{cli}` with the model and thinking level from Edit…. Close the agent and the window stays open."
                )))
                .child(primary_btn("Open in Terminal", move || open_terminal(ui, lid.clone()))),
        );
    }
    actions = actions.child(btn("Reveal in Finder", move || {
        let p = path.clone();
        spawn(async move {
            if let Err(e) = reveal_path(p).await {
                ui.error.set(Some(e));
            }
        });
    }));
    if !s.adopted() {
        actions = actions.child(primary_btn("Adopt…", move || {
            ui.modal.set(Some(Modal::Adopt(id.clone())))
        }));
    } else if s.writable || s.storage == ManifestStorage::Registry {
        actions = actions.child(btn("Edit…", move || {
            ui.guard({
                let id = id.clone();
                move || ui.modal.set(Some(Modal::EditAgent(id)))
            })
        }));
    }
    let issues: Vec<Issue> = s.issues.clone();
    view()
        .p_4()
        .gap_2()
        .border_b_1()
        .border_color(move || theme().border)
        .child(
            row()
                .flex_wrap()
                .child(title(s.name.clone()))
                .child(badge(s.runtime.as_str(), Tone::Info))
                .child(agent_badges(s)),
        )
        .child(muted(format!(
            "{} · {} · id {}",
            s.path.display(),
            storage,
            s.id
        )))
        .children(access_notes(ui, s))
        // The actions on their own row, so a narrow pane wraps them instead of pushing
        // them out of view.
        .child(actions)
        .children(issues.into_iter().map(|i| {
            let tone = if i.severity == Severity::Error {
                Tone::Error
            } else {
                Tone::Warn
            };
            row()
                .child(badge(
                    if i.severity == Severity::Error {
                        "error"
                    } else {
                        "warning"
                    },
                    tone,
                ))
                .child(body(match &i.path {
                    Some(p) => format!("{} — {}", i.message, p.display()),
                    None => i.message.clone(),
                }))
        }))
}

/// Starts the agent's runtime in the user's terminal app (the `.command` script the
/// service writes, opened like a double-click in Finder).
fn open_terminal(ui: Ui, id: AgentId) {
    ui.call(
        move |s| {
            let launch = s.prepare_launch(&id)?;
            let status = std::process::Command::new("/usr/bin/open")
                .arg(&launch.script)
                .status()
                .map_err(|e| AgeskError::Io {
                    path: launch.script.clone(),
                    cause: e.to_string(),
                })?;
            if !status.success() {
                return Err(AgeskError::Io {
                    path: launch.script.clone(),
                    cause: format!("`open` failed ({status})"),
                });
            }
            Ok(launch)
        },
        move |launch| {
            ui.tell(format!(
                "Opened in your terminal: {} (in {})",
                launch.shell_line,
                launch.command.cwd.display()
            ))
        },
    );
}

/// What the user can do with this agent, when something holds them back.
fn access_notes(ui: Ui, s: &AgentSummary) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if !s.writable {
        out.push(
            note(
                "Read-only: agesk does not write in this folder, so its persona and skills can be viewed but not edited.",
                Some((
                    "Change in Settings".into(),
                    Box::new(move || ui.section.set(Section::Settings)),
                )),
            )
            .into_element(),
        );
    }
    if !s.adopted() {
        out.push(
            note(
                if s.writable {
                    "Not adopted yet. Its persona and skills can be edited now; Adopt adds an agent.toml so it can also have channels and a model."
                } else {
                    "Not adopted yet. Adopt keeps a manifest in agesk's registry (nothing is written in this folder) so it can have channels and a model."
                },
                None,
            )
            .into_element(),
        );
    }
    out
}

fn tabs(ui: Ui) -> impl IntoElement {
    view()
        .flex_row()
        .px_4()
        .gap_1()
        .border_b_1()
        .border_color(move || theme().border)
        .children(Tab::ALL.into_iter().map(move |t| {
            button()
                .test_id(&format!("tab-{}", t.label().to_lowercase()))
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(move || {
                    if ui.tab.get() == t {
                        theme().primary
                    } else {
                        theme().background
                    }
                })
                .child(text(t.label()).text_size(px(13.0)).text_color(move || {
                    if ui.tab.get() == t {
                        theme().foreground
                    } else {
                        theme().muted_foreground
                    }
                }))
                .on_press(move || ui.tab.set(t))
        }))
}

fn tab_body(ui: Ui) -> impl IntoElement {
    view().flex_1().child(dynamic(move || {
        let el = match ui.tab.get() {
            Tab::Persona => super::persona::persona_tab(ui).into_element(),
            Tab::Skills => super::agent_tabs::skills_tab(ui).into_element(),
            Tab::Channels => super::agent_tabs::channels_tab(ui).into_element(),
            Tab::Files => super::agent_tabs::files_tab(ui).into_element(),
            Tab::Config => super::agent_tabs::config_tab(ui).into_element(),
        };
        vec![el]
    }))
}
