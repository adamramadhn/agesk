//! Skill pickers: a dropdown with a search field over the library's skills, instead of
//! a wall of chips or rows. Two uses:
//!
//! - [`skill_multi_picker`] (New agent): choose several; the chosen ones show as
//!   removable chips under the button.
//! - [`skill_attach_picker`] (an agent's Skills tab): Link or Copy one skill straight
//!   from the list.

use super::widgets::*;
use agesk_protocol::*;
use nsh_base::{PopoverEvent, button, popover, theme};
use nsh_core::element::input;
use nsh_core::prelude::*;

/// Whether `s` matches the search text (name or description).
fn matches(s: &SkillSummary, q: &str) -> bool {
    q.is_empty() || s.id.as_str().contains(q) || s.description.to_lowercase().contains(q)
}

/// The dropdown button: a label and a chevron.
fn trigger(test_id: &str, label: impl Fn() -> String + 'static) -> View {
    view()
        .test_id(test_id)
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().input)
        .bg(move || theme().background)
        .child(body(label))
        .child(view().flex_1())
        .child(muted("▾"))
}

/// The search field at the top of a picker.
fn search(test_id: &str, placeholder: String, query: Signal<String>) -> impl IntoElement {
    view().p_2().child(
        input()
            .test_id(test_id)
            .placeholder(placeholder)
            .auto_focus(true)
            .on_change(move |s: &str| query.set(s.to_lowercase()))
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

/// The popup's box.
fn panel() -> View {
    view()
        .w(px(560.0))
        .h(px(420.0))
        .rounded(px(10.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().popover)
}

/// A controlled popover: opening clears the search.
fn picker_popover(
    open: Signal<bool>,
    query: Signal<String>,
    trigger: View,
    content: View,
) -> impl IntoElement {
    popover()
        .placement(Placement::Bottom)
        .align(Align::Start)
        .offset(px(4.0))
        .open(move || Some(open.get()))
        .on_open_change(move |e: &PopoverEvent| {
            if let PopoverEvent::OpenChange(next, _) = e {
                if *next {
                    query.set(String::new());
                }
                open.set(*next);
            }
        })
        .trigger(trigger)
        .child(content)
}

/// Choose several library skills. `chosen` holds their ids.
pub fn skill_multi_picker(
    options: Vec<SkillSummary>,
    chosen: Signal<Vec<String>>,
    id_prefix: &str,
) -> impl IntoElement {
    let prefix = id_prefix.to_owned();
    let open = signal(false);
    let query = signal(String::new());
    let total = options.len();
    let toggle = move |k: String| {
        chosen.update(|v| {
            if let Some(i) = v.iter().position(|x| *x == k) {
                v.remove(i);
            } else {
                v.push(k);
            }
        })
    };

    let p1 = prefix.clone();
    let list = scroll().flex_1().child(dynamic(move || {
        let q = query.get().trim().to_owned();
        let shown: Vec<SkillSummary> = options.iter().filter(|s| matches(s, &q)).cloned().collect();
        if shown.is_empty() {
            return vec![muted("No skill matches.").p_3().into_element()];
        }
        shown
            .into_iter()
            .map(|s| {
                let k = s.id.to_string();
                let (k1, k2) = (k.clone(), k.clone());
                button()
                    .test_id(&format!("{p1}-{k}"))
                    .px_3()
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(move || {
                        if chosen.with(|v| v.contains(&k1)) {
                            theme().accent
                        } else {
                            theme().popover
                        }
                    })
                    .child(
                        row()
                            .child(
                                text(move || {
                                    if chosen.with(|v| v.contains(&k2)) {
                                        "✓"
                                    } else {
                                        " "
                                    }
                                    .to_owned()
                                })
                                .w(px(14.0))
                                .text_size(px(13.0))
                                .text_color(move || theme().foreground),
                            )
                            .child(body(k.clone()))
                            .child(muted(s.description.clone()).flex_1().truncate()),
                    )
                    .on_press(move || toggle(k.clone()))
                    .into_element()
            })
            .collect()
    }));
    let p2 = prefix.clone();
    let content = panel()
        .child(search(
            &format!("{p2}s-search"),
            format!("Search {total} skills by name or description"),
            query,
        ))
        .child(list)
        .child(
            row()
                .p_2()
                .border_t_1()
                .border_color(move || theme().border)
                .child(muted(move || match chosen.with(|v| v.len()) {
                    0 => "Click skills to choose them.".to_owned(),
                    n => format!("{n} chosen"),
                }))
                .child(view().flex_1())
                .child(btn_as(&format!("{p2}s-clear"), "Clear", move || {
                    chosen.set(vec![])
                }))
                .child(btn_as(&format!("{p2}s-done"), "Done", move || {
                    open.set(false)
                })),
        );

    let p3 = prefix.clone();
    let p4 = prefix.clone();
    view()
        .gap_2()
        .child(picker_popover(
            open,
            query,
            trigger(&format!("{p3}s-trigger"), move || {
                match chosen.with(|v| v.len()) {
                    0 => "Choose skills…".to_owned(),
                    1 => "1 skill chosen".to_owned(),
                    n => format!("{n} skills chosen"),
                }
            }),
            content,
        ))
        // The chosen skills, each removable.
        .child(dynamic(move || {
            let list = chosen.get();
            if list.is_empty() {
                return vec![];
            }
            vec![
                row()
                    .flex_wrap()
                    .children(list.into_iter().map(|k| {
                        let k2 = k.clone();
                        row()
                            .gap_1()
                            .pl_2()
                            .rounded(px(6.0))
                            .bg(move || theme().secondary)
                            .child(
                                text(k.clone())
                                    .text_size(px(12.0))
                                    .text_color(move || theme().secondary_foreground),
                            )
                            .child(
                                button()
                                    .test_id(&format!("{p4}-remove-{k}"))
                                    .accessibility_label(SharedString::from(format!("Remove {k}")))
                                    .px_2()
                                    .child(muted("×"))
                                    .on_press(move || toggle(k2.clone())),
                            )
                            .into_element()
                    }))
                    .into_element(),
            ]
        }))
}

/// Link or Copy library skills into an agent, from a searchable dropdown.
pub fn skill_attach_picker(
    candidates: Vec<SkillSummary>,
    on_attach: impl Fn(SkillId, AttachMode) + Clone + 'static,
) -> impl IntoElement {
    let open = signal(false);
    let query = signal(String::new());
    let total = candidates.len();
    let list = scroll().flex_1().child(dynamic(move || {
        let q = query.get().trim().to_owned();
        let shown: Vec<SkillSummary> = candidates
            .iter()
            .filter(|s| matches(s, &q))
            .cloned()
            .collect();
        if shown.is_empty() {
            return vec![muted("No library skill matches.").p_3().into_element()];
        }
        shown
            .into_iter()
            .map(|s| {
                let (k1, k2) = (s.id.clone(), s.id.clone());
                let (f1, f2) = (on_attach.clone(), on_attach.clone());
                row()
                    .px_3()
                    .py(px(6.0))
                    .child(body(s.id.to_string()))
                    .child(muted(s.description.clone()).flex_1().truncate())
                    .child(btn_as(&format!("btn-link-{}", s.id), "Link", move || {
                        open.set(false);
                        f1(k1.clone(), AttachMode::Symlink)
                    }))
                    .child(btn_as(&format!("btn-copy-{}", s.id), "Copy", move || {
                        open.set(false);
                        f2(k2.clone(), AttachMode::Copy)
                    }))
                    .into_element()
            })
            .collect()
    }));
    let content = panel()
        .child(search(
            "attach-search",
            format!("Search {total} library skills"),
            query,
        ))
        .child(list)
        .child(
            view()
                .p_2()
                .border_t_1()
                .border_color(move || theme().border)
                .child(muted(
                    "Link: uses the library's skill, so later edits reach this agent. Copy: an independent copy in the agent's folder.",
                )),
        );
    picker_popover(
        open,
        query,
        trigger("attach-trigger", move || {
            format!("Add a skill from the library ({total} available)")
        }),
        content,
    )
}
