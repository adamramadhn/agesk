//! The new-agent wizard and Adopt (milestone 7).

use super::forms::form_frame;
use crate::state::Ui;
use agesk_protocol::*;
use nsh_core::prelude::*;

pub fn new_agent(ui: Ui) -> impl IntoElement {
    form_frame(
        ui,
        "New agent",
        "Coming in milestone 7.",
        vec![],
        "Close",
        move || ui.modal.set(None),
    )
}

pub fn adopt(ui: Ui, _id: AgentId) -> impl IntoElement {
    form_frame(
        ui,
        "Adopt",
        "Coming in milestone 7.",
        vec![],
        "Close",
        move || ui.modal.set(None),
    )
}
