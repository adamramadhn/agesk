//! The Skill Library section and the attach bar of an agent's Skills tab.

use super::widgets::*;
use crate::state::Ui;
use agesk_protocol::*;
use nsh_base::theme;
use nsh_core::prelude::*;

/// Attach a library skill to the agent (filled in by milestone 6).
pub fn attach_bar(_ui: Ui, _d: &AgentDetail) -> impl IntoElement {
    view()
}

/// The Skill Library section.
pub fn library(ui: Ui) -> impl IntoElement {
    scroll()
        .flex_1()
        .bg(move || theme().background)
        .child(dynamic(move || {
            let skills = ui.skills.get();
            if skills.is_empty() {
                return vec![empty("No skills", "Add a library in Settings.").into_element()];
            }
            skills
                .into_iter()
                .map(|s| {
                    view()
                        .px_3()
                        .py_2()
                        .child(body(s.id.to_string()))
                        .child(muted(s.description.clone()))
                        .into_element()
                })
                .collect()
        }))
}

/// The detail pane of the Skill Library section.
pub fn skill_detail(_ui: Ui) -> impl IntoElement {
    empty("No skill selected", "Choose a skill from the library.")
}
