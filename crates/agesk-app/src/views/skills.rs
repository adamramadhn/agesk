//! The Skill Library section (list + detail) and the attach list of an agent's Skills tab.

use super::widgets::*;
use crate::state::{Modal, Section, Ui};
use agesk_protocol::*;
use nsh_base::{alert_dialog, button, editor, theme};
use nsh_core::prelude::*;

fn issue_counts(issues: &[Issue]) -> (usize, usize) {
    let errors = issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .count();
    (errors, issues.len() - errors)
}

fn source_badges(s: &SkillSummary) -> View {
    let mut r = row().gap_1();
    match &s.source {
        SkillSource::Library {
            managed_externally: true,
            ..
        } => r = r.child(badge("managed by skills CLI", Tone::Neutral)),
        SkillSource::Agent { agent } => {
            r = r.child(badge(format!("local to {agent}"), Tone::Neutral))
        }
        _ => {}
    }
    let (errors, warnings) = issue_counts(&s.issues);
    if errors > 0 {
        r = r.child(badge(format!("{errors} error"), Tone::Error));
    }
    if warnings > 0 {
        r = r.child(badge(format!("{warnings} warning"), Tone::Warn));
    }
    r
}

/// The middle pane of the Skill Library section.
pub fn library(ui: Ui) -> impl IntoElement {
    view()
        .flex_1()
        .bg(move || theme().background)
        .child(
            row()
                .p_2()
                .border_b_1()
                .border_color(move || theme().border)
                .child(primary_btn("New skill", move || {
                    ui.modal.set(Some(Modal::NewSkill))
                })),
        )
        .child(scroll().flex_1().child(dynamic(move || {
            let skills = ui.skills.get();
            if skills.is_empty() {
                return vec![
                    empty(
                        "No skills",
                        "Add a skill library in Settings (default ~/.agents/skills).",
                    )
                    .into_element(),
                ];
            }
            let mut out = Vec::new();
            let mut last: Option<String> = None;
            for s in skills {
                let group = match &s.source {
                    SkillSource::Library { library, .. } => library.display().to_string(),
                    SkillSource::Agent { .. } => "AGENT-LOCAL SKILLS".to_owned(),
                };
                if last.as_ref() != Some(&group) {
                    out.push(
                        view()
                            .px_3()
                            .pt_3()
                            .pb_1()
                            .child(heading(group.clone()))
                            .into_element(),
                    );
                    last = Some(group);
                }
                out.push(skill_row(ui, s).into_element());
            }
            out
        })))
}

fn skill_row(ui: Ui, s: SkillSummary) -> impl IntoElement {
    let id = s.id.clone();
    let id2 = s.id.clone();
    button()
        .test_id(&format!("skill-{}", s.id))
        .px_3()
        .py_2()
        .gap_1()
        .bg(move || {
            if ui.skill.with(|x| x.as_ref() == Some(&id2)) {
                theme().accent
            } else {
                theme().background
            }
        })
        .child(
            row()
                .child(body(s.id.to_string()))
                .child(view().flex_1())
                .child(muted(if s.used_by.is_empty() {
                    String::new()
                } else {
                    format!("used by {}", s.used_by.len())
                })),
        )
        .child(muted(s.description.clone()).truncate())
        .child(source_badges(&s))
        .on_press(move || ui.select_skill(id.clone()))
}

/// The right pane of the Skill Library section.
pub fn skill_detail(ui: Ui) -> impl IntoElement {
    let summary = computed(move || {
        let id = ui.skill.get()?;
        ui.skills.with(|l| l.iter().find(|s| s.id == id).cloned())
    });
    view().flex_1().child(dynamic(move || {
        let Some(s) = summary.get() else {
            return vec![
                empty(
                    "No skill selected",
                    "Choose a skill. Library skills can be attached to agents from their Skills tab.",
                )
                .into_element(),
            ];
        };
        vec![
            skill_header(ui, &s).into_element(),
            skill_editor(ui).into_element(),
        ]
    }))
}

fn skill_header(ui: Ui, s: &SkillSummary) -> impl IntoElement {
    let path = s.path.clone();
    let id = s.id.clone();
    let in_library = matches!(
        s.source,
        SkillSource::Library {
            managed_externally: false,
            ..
        }
    );
    let used_by = s.used_by.clone();
    let mut actions = row().child(btn("Reveal in Finder", move || {
        let p = path.clone();
        spawn(async move {
            if let Err(e) = reveal_path(p).await {
                ui.error.set(Some(e));
            }
        });
    }));
    if in_library {
        let used = used_by.clone();
        actions = actions.child(btn("Delete…", move || {
            delete_skill(ui, id.clone(), used.clone())
        }));
    }
    let mut col = view()
        .p_4()
        .gap_2()
        .border_b_1()
        .border_color(move || theme().border)
        .child(
            row()
                .child(title(s.id.to_string()))
                .child(source_badges(s))
                .child(view().flex_1())
                .child(actions),
        )
        .child(muted(s.path.display().to_string()).truncate())
        .child(body(s.description.clone()));
    if let SkillSource::Library {
        managed_externally: true,
        ..
    } = s.source
    {
        col = col.child(muted(
            "Installed by the `skills` CLI: agesk links it but does not edit or delete it. Update it with `skills`.",
        ));
    }
    let agents = row()
        .flex_wrap()
        .child(heading("USED BY"))
        .children(used_by.into_iter().map(move |a| {
            let a2 = a.clone();
            button()
                .px_2()
                .rounded(px(4.0))
                .bg(move || theme().secondary)
                .child(body(a.to_string()))
                .on_press(move || {
                    ui.section.set(Section::Agents);
                    ui.select_agent(a2.clone());
                })
        }));
    col = col.child(agents);
    for i in &s.issues {
        let tone = if i.severity == Severity::Error {
            Tone::Error
        } else {
            Tone::Warn
        };
        col = col.child(
            row()
                .child(badge(
                    if i.severity == Severity::Error {
                        "error"
                    } else {
                        "warning"
                    },
                    tone,
                ))
                .child(body(i.message.clone()).flex_1()),
        );
    }
    col
}

fn skill_editor(ui: Ui) -> impl IntoElement {
    view()
        .flex_1()
        .child(
            row()
                .px_4()
                .py_2()
                .child(heading("SKILL.MD"))
                .child(dynamic(move || {
                    let mut out = Vec::new();
                    if let Some(reason) = ui
                        .skill_doc
                        .with(|d| d.as_ref().and_then(|d| d.read_only_reason.clone()))
                    {
                        out.push(badge("read-only", Tone::Neutral).into_element());
                        out.push(muted(reason).into_element());
                    }
                    if ui.skill_dirty() {
                        out.push(
                            badge("unsaved", Tone::Warn)
                                .test_id("skill-dirty")
                                .into_element(),
                        );
                    }
                    out
                }))
                .child(view().flex_1())
                .child(btn_if(
                    "Save Skill",
                    move || ui.skill_dirty(),
                    move || save_skill(ui),
                )),
        )
        .child(view().flex_1().child(dynamic(move || {
            let _ = ui.skill_loaded.get();
            let Some(doc) = ui.skill_doc.get_untracked() else {
                return vec![];
            };
            vec![
                editor()
                    .test_id("skill-editor")
                    .language(Some(SharedString::from("markdown")))
                    .read_only(!doc.editable)
                    .soft_wrap(true)
                    .default_value(ui.skill_draft.get_untracked())
                    .on_change(move |t: &SharedString| ui.skill_draft.set(t.to_string()))
                    .flex_1()
                    .into_element(),
            ]
        })))
}

fn save_skill(ui: Ui) {
    let Some(doc) = ui.skill_doc.get_untracked() else {
        return;
    };
    let text = ui.skill_draft.get_untracked();
    let id = doc.id.clone();
    ui.call(
        move |s| s.save_skill(&doc.id, &text, doc.rev.clone()),
        move |_| {
            ui.tell("Skill saved");
            ui.skills_changed();
            ui.select_skill(id);
        },
    );
}

fn delete_skill(ui: Ui, id: SkillId, used_by: Vec<AgentId>) {
    let users = if used_by.is_empty() {
        "No registered agent uses it.".to_owned()
    } else {
        format!(
            "Used by: {}. Their links will break.",
            used_by
                .iter()
                .map(|a| a.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let shown = alert_dialog()
        .title(format!("Delete the skill `{id}`?"))
        .description(format!(
            "{users} Tools outside agesk's roots may also link to it. The folder is moved to agesk's trash."
        ))
        .cancel("cancel", "Cancel")
        .destructive("delete", "Delete")
        .show();
    spawn(async move {
        if shown.await.ok().and_then(|r| r.action).as_deref() != Some("delete") {
            return;
        }
        ui.call(
            move |s| s.delete_skill(&id),
            move |to| {
                ui.tell(format!("Moved to {}", to.display()));
                ui.skill.set(None);
                ui.skill_doc.set(None);
                ui.skills_changed();
            },
        );
    });
}

/// The Skills tab's attach list: library skills not attached yet, with Link and Copy.
/// Rows shown without a filter; the rest are found by typing.
const ATTACH_SHOWN: usize = 30;

/// The Skills tab's "add from library" list: filterable, Link or Copy per skill.
pub fn attach_bar(ui: Ui, d: &AgentDetail) -> impl IntoElement {
    let col = view()
        .px_4()
        .pt_4()
        .pb_3()
        .gap_2()
        .child(heading("ADD FROM THE LIBRARY"));
    if !d.summary.writable {
        return col.child(muted(
            "This agent's folder is in a read-only root, so skills cannot be added here. Mark the root writable in Settings.",
        ));
    }
    let attached: Vec<String> = d.skills.iter().map(|s| s.skill.to_string()).collect();
    let agent = d.summary.id.clone();
    // Tracked: the tab is rebuilt when the skill list arrives.
    let candidates: Vec<SkillSummary> = ui
        .skills
        .get()
        .into_iter()
        .filter(|s| matches!(s.source, SkillSource::Library { .. }))
        .filter(|s| !attached.contains(&s.id.to_string()))
        .collect();
    if candidates.is_empty() {
        return col.child(muted("Every library skill is already in this agent."));
    }
    let total = candidates.len();
    let query = signal(String::new());
    col.child(muted(
        "Link uses the library's skill, so later edits to it reach this agent (recommended). Copy puts an independent copy in the agent's folder that you can change on its own.",
    ))
    .child(field(
        "",
        query,
        &format!("Filter {total} skills by name or description"),
        "attach-filter",
    ))
    .child(dynamic(move || {
        let q = query.get().trim().to_lowercase();
        let matches: Vec<&SkillSummary> = candidates
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.id.as_str().contains(&q)
                    || s.description.to_lowercase().contains(&q)
            })
            .collect();
        let mut out = Vec::new();
        if matches.is_empty() {
            out.push(muted("No library skill matches.").into_element());
        }
        let hidden = matches.len().saturating_sub(ATTACH_SHOWN);
        for s in matches.into_iter().take(ATTACH_SHOWN) {
            let (a1, a2) = (agent.clone(), agent.clone());
            let (k1, k2) = (s.id.clone(), s.id.clone());
            out.push(
                row()
                    .py_1()
                    .child(body(s.id.to_string()))
                    .child(muted(s.description.clone()).flex_1().truncate())
                    .child(btn_as(&format!("btn-link-{}", s.id), "Link", move || {
                        attach(ui, a1.clone(), k1.clone(), AttachMode::Symlink)
                    }))
                    .child(btn_as(&format!("btn-copy-{}", s.id), "Copy", move || {
                        attach(ui, a2.clone(), k2.clone(), AttachMode::Copy)
                    }))
                    .into_element(),
            );
        }
        if hidden > 0 {
            out.push(muted(format!("{hidden} more: type to find them.")).into_element());
        }
        out
    }))
}

fn attach(ui: Ui, agent: AgentId, skill: SkillId, mode: AttachMode) {
    ui.call(
        move |s| s.attach_skill(&agent, &skill, mode),
        move |_| {
            ui.tell(match mode {
                AttachMode::Symlink => "Skill linked",
                AttachMode::Copy => "Skill copied",
            });
            ui.skills_changed();
        },
    );
}
