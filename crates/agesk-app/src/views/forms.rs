//! Forms shown in the detail pane: new skill, new agent (wizard), adopt.

use super::widgets::*;
use crate::state::{Modal, Section, Ui};
use agesk_protocol::*;
use nsh_base::theme;
use nsh_core::prelude::*;

/// The open form.
pub fn form_pane(ui: Ui) -> impl IntoElement {
    let modal = ui.modal.get_untracked();
    let body = match modal {
        Some(Modal::NewSkill) => new_skill(ui).into_element(),
        Some(Modal::NewAgent) => super::wizard::new_agent(ui).into_element(),
        Some(Modal::Adopt(id)) => super::wizard::adopt(ui, id).into_element(),
        Some(Modal::EditAgent(id)) => super::wizard::edit_agent(ui, id).into_element(),
        None => view().into_element(),
    };
    scroll().flex_1().bg(move || theme().background).child(body)
}

/// The frame of a form: title, intro, fields, Cancel + the main action.
pub fn form_frame(
    ui: Ui,
    title_text: impl Into<String>,
    intro: impl Into<String>,
    fields: Vec<AnyElement>,
    action: impl Into<String>,
    on_submit: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .p_4()
        .gap_3()
        .max_w(px(640.0))
        .child(title(title_text.into()))
        .child(muted(intro.into()))
        .children(fields)
        .child(
            row()
                .pt_2()
                .child(btn("Cancel", move || ui.modal.set(None)))
                .child(primary_btn(action.into(), on_submit)),
        )
}

fn new_skill(ui: Ui) -> impl IntoElement {
    let name = signal(String::new());
    let description = signal(String::new());
    let libraries: Vec<String> = ui
        .settings
        .get_untracked()
        .map(|s| {
            s.libraries
                .iter()
                .filter(|l| l.writable)
                .map(|l| l.path.display().to_string())
                .collect()
        })
        .unwrap_or_default();
    let where_ = if libraries.is_empty() {
        "It is created in the first writable skill library.".to_owned()
    } else {
        format!("It is created in {}.", libraries[0])
    };
    form_frame(
        ui,
        "New skill",
        format!(
            "A folder with a SKILL.md from the template. {where_} Name: lowercase letters, digits and '-', at most 64 characters."
        ),
        vec![
            field("NAME", name, "e.g. summarize-pdf", "new-skill-name").into_element(),
            field(
                "DESCRIPTION",
                description,
                "What it does and when to use it",
                "new-skill-description",
            )
            .into_element(),
        ],
        "Create Skill",
        move || {
            let id = match SkillId::new(name.get_untracked().trim()) {
                Ok(id) => id,
                Err(e) => {
                    ui.error.set(Some(format!("Skill name {e}")));
                    return;
                }
            };
            let req = CreateSkillRequest {
                name: id,
                description: description.get_untracked(),
                library: None,
            };
            ui.call(
                move |s| s.create_skill(req),
                move |id| {
                    ui.tell(format!("Created skill {id}"));
                    ui.modal.set(None);
                    ui.section.set(Section::Skills);
                    ui.skills_changed();
                    ui.select_skill(id);
                },
            );
        },
    )
}
