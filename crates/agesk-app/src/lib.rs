//! agesk UI: the root component that `nsh run`, `nsh package` and `cargo run` mount.
//!
//! Milestone 0: an empty window. The real shell (sidebar / list / detail) arrives in milestone 4.

use nsh_base::theme;
use nsh_core::element::desktop::window as app_window;
use nsh_core::prelude::*;

/// The crate's exports for a TSX entry (unused: agesk is Rust only).
#[native_module("agesk/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let content = move || {
        view()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_2()
            .bg(move || theme().background)
            .text_color(move || theme().foreground)
            .child(text("agesk").text_size(px(28.0)))
            .child(text("Milestone 0").text_color(move || theme().muted_foreground))
    };
    app_window().id("main").content(content)
}
