//! Small building blocks: buttons, badges, headings, empty states.

use nsh_base::{button, theme};
use nsh_core::element::input;
use nsh_core::prelude::*;

/// The test id of a button: `btn-` and its label in kebab case, without a shortcut hint
/// ("Save  ⌘S" → `btn-save`).
pub fn btn_id(label: &str) -> String {
    let label = label.split("  ").next().unwrap_or(label);
    let words: Vec<String> = label
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect();
    format!("btn-{}", words.join("-"))
}

/// A plain push button.
pub fn btn(label: impl Into<String>, on: impl Fn() + 'static) -> impl IntoElement {
    let label: String = label.into();
    button()
        .test_id(&btn_id(&label))
        .accessibility_label(SharedString::from(label.clone()))
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().secondary)
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || theme().secondary_foreground),
        )
        .on_press(on)
}

/// The main action of a pane.
pub fn primary_btn(label: impl Into<String>, on: impl Fn() + 'static) -> impl IntoElement {
    let label: String = label.into();
    button()
        .test_id(&btn_id(&label))
        .accessibility_label(SharedString::from(label.clone()))
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .bg(move || theme().primary)
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || theme().primary_foreground),
        )
        .on_press(on)
}

/// A button that may be disabled.
pub fn btn_if(
    label: impl Into<String>,
    enabled: impl Fn() -> bool + 'static,
    on: impl Fn() + 'static,
) -> impl IntoElement {
    let label: String = label.into();
    let enabled = std::rc::Rc::new(enabled);
    let e2 = enabled.clone();
    let e3 = enabled.clone();
    button()
        .test_id(&btn_id(&label))
        .accessibility_label(SharedString::from(label.clone()))
        .disabled(move || !e2())
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().secondary)
        .opacity(move || if e3() { 1.0_f32 } else { 0.45_f32 })
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || theme().secondary_foreground),
        )
        .on_press(move || {
            if enabled() {
                on()
            }
        })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Neutral,
    Warn,
    Error,
    Info,
}

/// A small label: "not adopted", "read-only", "error".
pub fn badge(label: impl Into<String>, tone: Tone) -> View {
    let label: String = label.into();
    view()
        .px_2()
        .rounded(px(4.0))
        .bg(move || match tone {
            Tone::Error => theme().destructive,
            Tone::Info => theme().primary,
            _ => theme().muted,
        })
        .child(
            text(label)
                .text_size(px(10.0))
                .text_color(move || match tone {
                    Tone::Error => theme().primary_foreground,
                    Tone::Info => theme().primary_foreground,
                    Tone::Warn => theme().foreground,
                    Tone::Neutral => theme().muted_foreground,
                }),
        )
}

pub fn heading(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .text_size(px(11.0))
        .text_color(move || theme().muted_foreground)
}

pub fn title(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .text_size(px(18.0))
        .text_color(move || theme().foreground)
}

pub fn muted(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .text_size(px(12.0))
        .text_color(move || theme().muted_foreground)
}

pub fn body(label: impl IntoReactive<SharedString>) -> Text {
    text(label)
        .text_size(px(13.0))
        .text_color(move || theme().foreground)
}

/// A centered message for a pane with nothing to show.
pub fn empty(title_text: &str, hint: &str) -> impl IntoElement {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .p_4()
        .child(
            text(title_text.to_owned())
                .text_size(px(15.0))
                .text_color(move || theme().foreground),
        )
        .child(
            text(hint.to_owned())
                .text_size(px(12.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// A horizontal row of children.
pub fn row() -> View {
    view().flex_row().items_center().gap_2()
}

/// A labelled text field.
pub fn field(
    label: &str,
    value: Signal<String>,
    placeholder: &str,
    test_id: &str,
) -> impl IntoElement {
    view().gap_1().child(heading(label.to_owned())).child(
        input()
            .test_id(test_id)
            .default_value(value.get_untracked())
            .placeholder(placeholder.to_owned())
            .on_change(move |s: &str| value.set(s.to_owned()))
            .px_2()
            .py_1()
            .rounded(px(6.0))
            .border_1()
            .border_color(move || theme().input)
            .bg(move || theme().background)
            .text_size(px(13.0))
            .text_color(move || theme().foreground),
    )
}

/// A two-state choice shown as a button ("[x] label").
pub fn check(label: &str, value: Signal<bool>, test_id: &str) -> impl IntoElement {
    let label = label.to_owned();
    button()
        .test_id(test_id)
        .accessibility_label(SharedString::from(label.clone()))
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            text(move || if value.get() { "☑" } else { "☐" }.to_owned())
                .text_size(px(14.0))
                .text_color(move || theme().foreground),
        )
        .child(body(label))
        .on_press(move || value.update(|v| *v = !*v))
}

/// The content of a hover hint: a short plain-language explanation.
pub fn tip(message: impl Into<String>) -> AnyElement {
    let message: String = message.into();
    view()
        .max_w(px(320.0))
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().popover)
        .child(
            text(message)
                .text_size(px(12.0))
                .text_color(move || theme().popover_foreground),
        )
        .into_element()
}

/// A badge that explains itself on hover.
pub fn badge_tip(label: impl Into<String>, tone: Tone, explain: impl Into<String>) -> View {
    badge(label, tone).tooltip(tip(explain))
}

/// An explanation in a pane: what this state means, and optionally the one action that
/// changes it.
pub fn note(message: impl Into<String>, action: Option<(String, Box<dyn Fn()>)>) -> View {
    let message: String = message.into();
    let mut r = row()
        .items_start()
        .px_3()
        .py_2()
        .rounded(px(8.0))
        .bg(move || theme().muted)
        .child(
            text(message)
                .flex_1()
                .text_size(px(12.0))
                .text_color(move || theme().foreground),
        );
    if let Some((label, on)) = action {
        r = r.child(btn(label, on));
    }
    r
}

/// A push button whose test id is given, for labels that repeat (one per row).
pub fn btn_as(
    test_id: &str,
    label: impl Into<String>,
    on: impl Fn() + 'static,
) -> impl IntoElement {
    let label: String = label.into();
    button()
        .test_id(test_id)
        .accessibility_label(SharedString::from(label.clone()))
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().secondary)
        .child(
            text(label)
                .text_size(px(12.0))
                .text_color(move || theme().secondary_foreground),
        )
        .on_press(on)
}

/// `name` as agesk turns it into an id and folder name (lowercase ASCII letters and
/// digits, `-` between words, at most 64 characters; `agent` when nothing is left).
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let mut out = out.trim_end_matches('-').to_owned();
    out.truncate(64);
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "agent".into() } else { out }
}
