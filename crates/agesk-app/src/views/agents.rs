//! The Agents section: the list (grouped by runtime, filtered) and the detail pane.

use super::widgets::*;
use crate::state::{Modal, Tab, Ui};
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
        r = r.child(badge("not adopted", Tone::Neutral));
    }
    if !a.writable {
        r = r.child(badge("read-only", Tone::Neutral));
    }
    if has_error(&a.issues) {
        r = r.child(badge("error", Tone::Error));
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
                    "No agents found. Add a root in Settings, or create one."
                } else {
                    "No agent matches the search."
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
                "Choose an agent from the list, or press Cmd+N to create one.",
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
    let mut actions = row().child(btn("Reveal in Finder", move || {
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
                .child(title(s.name.clone()))
                .child(badge(s.runtime.as_str(), Tone::Info))
                .child(agent_badges(s))
                .child(view().flex_1())
                .child(actions),
        )
        .child(muted(format!(
            "{} · {} · id {}",
            s.path.display(),
            storage,
            s.id
        )))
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
