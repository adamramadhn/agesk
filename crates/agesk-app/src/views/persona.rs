//! The Persona tab: the agent's persona files in an editor, and the read-only layers.

use super::widgets::*;
use crate::state::Ui;
use agesk_protocol::*;
use nsh_base::{button, editor, theme};
use nsh_core::prelude::*;

fn file_chip(ui: Ui, agent: AgentId, f: PersonaFileRef, layer: bool) -> impl IntoElement {
    let id = f.id.clone();
    let id2 = f.id.clone();
    let label = if layer {
        f.path.display().to_string()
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
        .on_press(move || ui.open_persona(agent.clone(), id.clone(), editable))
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
                row().child(heading("FILES")).children(
                    d.persona_files
                        .into_iter()
                        .map(move |f| file_chip(ui, agent.clone(), f, false)),
                ),
            );
            if !d.persona_layers.is_empty() {
                col = col.child(
                    row().child(heading("ALSO LOADED (READ-ONLY)")).children(
                        d.persona_layers
                            .into_iter()
                            .map(move |f| file_chip(ui, a2.clone(), f, true)),
                    ),
                );
            }
            vec![col.into_element()]
        }))
        .child(view().flex_1().child(dynamic(move || {
            let _ = ui.loaded.get();
            let Some(e) = ui.editing.get_untracked() else {
                return vec![empty("No persona file", "Choose a file above.").into_element()];
            };
            let path = e.doc.path.display().to_string();
            let status = if !e.editable {
                "read-only".to_owned()
            } else if e.doc.rev.is_absent() {
                "new file".to_owned()
            } else {
                String::new()
            };
            vec![
                row()
                    .px_4()
                    .pb_2()
                    .child(muted(path))
                    .child(muted(status))
                    .into_element(),
                editor()
                    .test_id("persona-editor")
                    .language(Some(SharedString::from("markdown")))
                    .read_only(true)
                    .soft_wrap(true)
                    .default_value(e.doc.text.clone())
                    .flex_1()
                    .into_element(),
            ]
        })))
}

/// Saves the open persona file (Cmd+S). Filled in by milestone 5.
pub fn save(_ui: Ui) {}
