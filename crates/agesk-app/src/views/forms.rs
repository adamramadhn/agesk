//! Forms shown over the window: new agent, adopt, new skill.

use crate::state::Ui;
use nsh_core::prelude::*;

pub fn modal_layer(_ui: Ui) -> impl IntoElement {
    view()
}
