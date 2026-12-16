//! The Settings section.

use super::widgets::*;
use crate::state::Ui;
use nsh_core::prelude::*;

pub fn settings_view(_ui: Ui) -> impl IntoElement {
    view().p_4().child(muted("Settings"))
}

pub fn settings_help(_ui: Ui) -> impl IntoElement {
    view()
}
