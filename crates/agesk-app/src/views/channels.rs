//! The Channels tab.

use super::widgets::*;
use crate::state::Ui;
use nsh_core::prelude::*;

pub fn channels_form(ui: Ui) -> impl IntoElement {
    scroll().flex_1().child(dynamic(move || {
        let Some(d) = ui.detail.get() else {
            return vec![];
        };
        if d.channels.is_empty() {
            return vec![view().p_4().child(muted("No channels.")).into_element()];
        }
        d.channels
            .iter()
            .map(|c| {
                view()
                    .px_4()
                    .py_2()
                    .child(body(format!(
                        "{} · {}",
                        c.kind(),
                        if c.enabled() { "enabled" } else { "disabled" }
                    )))
                    .into_element()
            })
            .collect()
    }))
}
