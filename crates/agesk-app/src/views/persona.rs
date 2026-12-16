//! The Persona tab: the agent's persona files in an editor, and the read-only layers.

use super::widgets::*;
use crate::state::{ConflictState, Editing, Ui};
use agesk_protocol::*;
use nsh_base::{alert_dialog, button, editor, theme};
use nsh_core::prelude::*;

fn file_chip(ui: Ui, agent: AgentId, f: PersonaFileRef, layer: bool) -> impl IntoElement {
    let id = f.id.clone();
    let id2 = f.id.clone();
    let label = if layer {
        // `<parent folder>/<file>`: enough to tell layers apart.
        let parent = f
            .path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = f
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("{parent}/{name}")
    } else if f.exists {
        f.id.to_string()
    } else {
        format!("{} (new)", f.id)
    };
    let editable = f.editable;
    button()
        .test_id(&format!("persona-{}", f.id))
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .bg(move || {
            if ui
                .editing
                .with(|e| e.as_ref().is_some_and(|e| e.doc.file == id2))
            {
                theme().accent
            } else {
                theme().secondary
            }
        })
        .child(body(label))
        .on_press(move || {
            let (a, f) = (agent.clone(), id.clone());
            ui.guard(move || ui.open_persona(a, f, editable))
        })
}

pub fn persona_tab(ui: Ui) -> impl IntoElement {
    view()
        .flex_1()
        .child(dynamic(move || {
            let Some(d) = ui.detail.get() else {
                return vec![];
            };
            let agent = d.summary.id.clone();
            let a2 = agent.clone();
            let mut col = view().px_4().py_2().gap_2().child(
                row().flex_wrap().child(heading("FILES")).children(
                    d.persona_files
                        .into_iter()
                        .map(move |f| file_chip(ui, agent.clone(), f, false)),
                ),
            );
            if !d.persona_layers.is_empty() {
                col = col.child(
                    row()
                        .flex_wrap()
                        .child(heading("ALSO LOADED (READ-ONLY)"))
                        .children(
                            d.persona_layers
                                .into_iter()
                                .map(move |f| file_chip(ui, a2.clone(), f, true)),
                        ),
                );
            }
            vec![col.into_element()]
        }))
        .child(toolbar(ui))
        .child(view().flex_1().child(dynamic(move || {
            // Re-made when a file is loaded; typing only updates the draft.
            let _ = ui.loaded.get();
            let Some(e) = ui.editing.get_untracked() else {
                return vec![empty("No persona file", "Choose a file above.").into_element()];
            };
            vec![
                editor()
                    .test_id("persona-editor")
                    .accessibility_label("Persona")
                    .language(Some(SharedString::from("markdown")))
                    .read_only(!e.editable)
                    .soft_wrap(true)
                    .default_value(e.doc.text.clone())
                    .on_change(move |t: &SharedString| ui.draft.set(t.to_string()))
                    .flex_1()
                    .into_element(),
            ]
        })))
}

/// Path, state (read-only, new, unsaved), Save and Revert.
fn toolbar(ui: Ui) -> impl IntoElement {
    row()
        .px_4()
        .pb_2()
        .child(
            muted(move || {
                ui.editing
                    .with(|e| e.as_ref().map(|e| e.doc.path.display().to_string()))
                    .unwrap_or_default()
            })
            .flex_1()
            .truncate(),
        )
        .child(dynamic(move || {
            let Some((editable, new)) = ui
                .editing
                .with(|e| e.as_ref().map(|e| (e.editable, e.doc.rev.is_absent())))
            else {
                return vec![];
            };
            let mut out = Vec::new();
            if !editable {
                out.push(badge("read-only", Tone::Neutral).into_element());
            } else if new {
                out.push(badge("new file", Tone::Neutral).into_element());
            }
            if ui.dirty() {
                out.push(
                    badge("unsaved", Tone::Warn)
                        .test_id("persona-dirty")
                        .into_element(),
                );
            }
            out
        }))
        .child(btn_if("Revert", move || ui.dirty(), move || revert(ui)))
        .child(btn_if("Save  ⌘S", move || ui.dirty(), move || save(ui)))
}

/// Reloads the open file, dropping the draft.
pub fn revert(ui: Ui) {
    if let Some(e) = ui.editing.get_untracked() {
        ui.open_persona(e.agent, e.doc.file, e.editable);
    }
}

/// Saves the open persona file (Cmd+S). On a conflict, asks what to do.
pub fn save(ui: Ui) {
    let Some(e) = ui.editing.get_untracked() else {
        return;
    };
    if !e.editable || !ui.dirty() {
        return;
    }
    let text = ui.draft.get_untracked();
    write(ui, e, text, None);
}

/// Writes `text` over the file expected at `rev` (the loaded one when `None`).
fn write(ui: Ui, e: Editing, text: String, rev: Option<Rev>) {
    let (agent, file) = (e.agent.clone(), e.doc.file.clone());
    let expected = rev.unwrap_or_else(|| e.doc.rev.clone());
    let t2 = text.clone();
    ui.call_with(
        move |s| s.save_persona(&agent, &file, &t2, expected),
        move |r| match r {
            Ok(rev) => {
                ui.editing.update(|cur| {
                    if let Some(cur) = cur
                        && cur.doc.file == e.doc.file
                        && cur.agent == e.agent
                    {
                        cur.doc.text = text.clone();
                        cur.doc.rev = rev.clone();
                    }
                });
                ui.conflict.set(None);
                ui.tell(format!(
                    "Saved {} (backup kept in agesk's history)",
                    e.doc.path.display()
                ));
                ui.load_detail(e.agent.clone());
            }
            Err(AgeskError::Conflict { current_rev, path }) => {
                ui.conflict.set(Some(ConflictState {
                    path: path.display().to_string(),
                    current_rev: current_rev.clone(),
                }));
                ask_conflict(ui, e, text, current_rev);
            }
            Err(err) => ui.fail(&err),
        },
    );
}

fn ask_conflict(ui: Ui, e: Editing, text: String, current: Rev) {
    let shown = alert_dialog()
        .title("The file changed on disk")
        .description(format!(
            "{} was changed by something else since it was opened. Reload it (your edits are lost), overwrite it with your version, or save your version as a copy next to it.",
            e.doc.path.display()
        ))
        .cancel("cancel", "Cancel")
        .action("reload", "Reload")
        .action("copy", "Save as Copy")
        .destructive("overwrite", "Overwrite")
        .show();
    spawn(async move {
        let action = shown.await.ok().and_then(|r| r.action);
        match action.as_deref() {
            Some("reload") => {
                ui.conflict.set(None);
                ui.open_persona(e.agent, e.doc.file, e.editable);
            }
            Some("overwrite") => write(ui, e, text, Some(current)),
            Some("copy") => {
                let (agent, file) = (e.agent.clone(), e.doc.file.clone());
                ui.call(
                    move |s| s.save_persona_copy(&agent, &file, &text),
                    move |path| {
                        ui.tell(format!("Saved your version as {}", path.display()));
                        ui.conflict.set(None);
                        ui.open_persona(e.agent.clone(), e.doc.file, e.editable);
                        ui.load_detail(e.agent);
                    },
                );
            }
            _ => {}
        }
    });
}
