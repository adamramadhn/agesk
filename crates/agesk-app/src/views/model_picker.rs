//! The model picker: a button showing the chosen model and thinking level, opening a
//! popover with the models of the runtime (searchable, grouped by provider) on the left
//! and the thinking levels on the right. The choices come from the service's
//! [`ModelCatalog`] (agesk's `models.toml`, plus Pi's `models.json` for Pi).

use super::widgets::*;
use crate::state::Ui;
use agesk_protocol::*;
use nsh_base::{PopoverEvent, button, popover, theme};
use nsh_core::element::input;
use nsh_core::prelude::*;

pub fn thinking_label(t: ThinkingLevel) -> &'static str {
    match t {
        ThinkingLevel::Off => "Off",
        ThinkingLevel::Minimal => "Minimal",
        ThinkingLevel::Low => "Low",
        ThinkingLevel::Medium => "Medium",
        ThinkingLevel::High => "High",
        ThinkingLevel::Xhigh => "Extra High",
        ThinkingLevel::Max => "Max",
    }
}

/// `None` when nothing is set, so the manifest gets no `model` table.
fn normalize(spec: ModelSpec) -> Option<ModelSpec> {
    (spec.provider.is_some() || spec.id.is_some() || spec.thinking.is_some()).then_some(spec)
}

/// The name shown for a model id: its catalog label, or the id itself.
fn model_label(catalog: Option<&ModelCatalog>, spec: &ModelSpec) -> String {
    let Some(id) = &spec.id else {
        return "Default model".into();
    };
    catalog
        .and_then(|c| {
            c.providers
                .iter()
                .filter(|p| spec.provider.is_none() || spec.provider.as_ref() == Some(&p.id))
                .flat_map(|p| p.models.iter())
                .find(|m| &m.id == id)
                .map(|m| m.label.clone())
        })
        .unwrap_or_else(|| id.clone())
}

/// A neutral monogram for a provider (its first letter), not a brand logo.
fn monogram(label: &str) -> impl IntoElement {
    let letter = label
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "?".into());
    view()
        .w(px(20.0))
        .h(px(20.0))
        .flex_shrink_0()
        .rounded(px(5.0))
        .items_center()
        .justify_center()
        .bg(move || theme().muted)
        .child(
            text(letter)
                .text_size(px(11.0))
                .text_color(move || theme().muted_foreground),
        )
}

/// A row of the popover's lists: label, optional detail, a check when chosen.
fn choice_row(
    test_id: String,
    lead: Option<AnyElement>,
    label: String,
    detail: String,
    chosen: bool,
    on: impl Fn() + 'static,
) -> AnyElement {
    let mut r = row().flex_1();
    if let Some(lead) = lead {
        r = r.child(lead);
    }
    r = r
        .child(body(label))
        .child(muted(detail).flex_1().truncate())
        .child(
            text(if chosen { "✓" } else { " " })
                .text_size(px(13.0))
                .text_color(move || theme().foreground),
        );
    button()
        .test_id(&test_id)
        .px_3()
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(move || {
            if chosen {
                theme().accent
            } else {
                theme().popover
            }
        })
        .child(r)
        .on_press(on)
        .into_element()
}

/// The picker. `runtime` decides the catalog; `value` is the manifest's `model`
/// (`None`: the runtime's default model and thinking).
pub fn model_picker(
    ui: Ui,
    runtime: Signal<RuntimeKind>,
    value: Signal<Option<ModelSpec>>,
    id_prefix: &str,
) -> impl IntoElement {
    let prefix = id_prefix.to_owned();
    let catalog: Signal<Option<ModelCatalog>> = signal(None);
    let open = signal(false);
    let query = signal(String::new());
    let custom = signal(String::new());

    // (Re)load the catalog for the runtime, and on each opening (models.toml may have
    // been edited since).
    let load = move || {
        let r = runtime.get_untracked();
        ui.call_with(
            move |s| s.model_catalog(r),
            move |res| match res {
                Ok(c) => catalog.set(Some(c)),
                Err(e) => {
                    ui.fail(&e);
                    catalog.set(Some(ModelCatalog {
                        providers: vec![],
                        thinking: agesk_core_levels(),
                    }));
                }
            },
        );
    };
    effect(move || {
        let _ = runtime.get();
        load();
    });

    let spec = move || value.get_untracked().unwrap_or_default();
    let set_model = move |provider: Option<String>, id: Option<String>| {
        let mut s = spec();
        s.provider = provider;
        s.id = id;
        value.set(normalize(s));
    };
    let set_thinking = move |t: Option<ThinkingLevel>| {
        let mut s = spec();
        s.thinking = t;
        value.set(normalize(s));
        open.set(false);
    };

    // The trigger: monogram, model, thinking, chevron.
    let p1 = prefix.clone();
    let trigger = view()
        .test_id(&format!("{p1}-trigger"))
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().input)
        .bg(move || theme().background)
        .child(dynamic(move || {
            let s = value.get().unwrap_or_default();
            let cat = catalog.get();
            let provider_label = s.provider.clone().map(|p| {
                cat.as_ref()
                    .and_then(|c| c.providers.iter().find(|x| x.id == p))
                    .map(|x| x.label.clone())
                    .unwrap_or(p)
            });
            let mut out = Vec::new();
            if let Some(p) = &provider_label {
                out.push(monogram(p).into_element());
            }
            out.push(body(model_label(cat.as_ref(), &s)).into_element());
            if let Some(t) = s.thinking {
                out.push(muted(format!("· {}", thinking_label(t))).into_element());
            }
            out
        }))
        .child(view().flex_1())
        .child(muted("▾"));

    // The left column: search, the models by provider, a custom id.
    let p2 = prefix.clone();
    let list = scroll().flex_1().child(dynamic(move || {
        let cat = catalog.get().unwrap_or_default();
        let q = query.get().trim().to_lowercase();
        let cur = value.get().unwrap_or_default();
        let mut out = Vec::new();
        if q.is_empty() {
            out.push(choice_row(
                format!("{p2}-default"),
                None,
                "Default".into(),
                "the runtime decides".into(),
                cur.id.is_none() && cur.provider.is_none(),
                move || set_model(None, None),
            ));
        }
        for p in cat.providers {
            let matches: Vec<ModelChoice> = p
                .models
                .iter()
                .filter(|m| {
                    q.is_empty()
                        || m.label.to_lowercase().contains(&q)
                        || m.id.to_lowercase().contains(&q)
                        || p.label.to_lowercase().contains(&q)
                })
                .cloned()
                .collect();
            if matches.is_empty() {
                continue;
            }
            let title = if p.from_runtime_config {
                format!("{} · from models.json", p.label.to_uppercase())
            } else {
                p.label.to_uppercase()
            };
            out.push(heading(title).px_3().pt_2().into_element());
            for m in matches {
                let chosen = cur.id.as_deref() == Some(m.id.as_str())
                    && cur.provider.as_deref() == Some(p.id.as_str());
                let (pid, mid) = (p.id.clone(), m.id.clone());
                out.push(choice_row(
                    format!("{p2}-model-{}", m.id),
                    Some(monogram(&p.label).into_element()),
                    m.label.clone(),
                    if m.label == m.id {
                        String::new()
                    } else {
                        m.id.clone()
                    },
                    chosen,
                    move || set_model(Some(pid.clone()), Some(mid.clone())),
                ));
            }
        }
        if out.is_empty() {
            out.push(
                muted("No model matches. Use a custom id below.")
                    .p_3()
                    .into_element(),
            );
        }
        out
    }));
    let use_custom = move || {
        let t = custom.get_untracked();
        let t = t.trim();
        if t.is_empty() {
            return;
        }
        let (provider, id) = match t.split_once('/') {
            Some((p, i)) if !p.trim().is_empty() && !i.trim().is_empty() => {
                (Some(p.trim().to_owned()), i.trim().to_owned())
            }
            _ => (None, t.to_owned()),
        };
        set_model(provider, Some(id));
        custom.set(String::new());
    };
    let p3 = prefix.clone();
    let p4 = prefix.clone();
    let left = view()
        .flex_1()
        .child(
            view().p_2().child(
                input()
                    .test_id(&format!("{p3}-search"))
                    .placeholder("Search models…")
                    .auto_focus(true)
                    .on_change(move |s: &str| query.set(s.to_owned()))
                    .px_2()
                    .py_1()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(move || theme().input)
                    .bg(move || theme().background)
                    .text_size(px(13.0))
                    .text_color(move || theme().foreground),
            ),
        )
        .child(list)
        .child(
            row()
                .p_2()
                .border_t_1()
                .border_color(move || theme().border)
                .child(
                    input()
                        .test_id(&format!("{p4}-custom"))
                        .placeholder("Custom: provider/model-id or model-id")
                        .value(move || custom.get())
                        .on_change(move |s: &str| custom.set(s.to_owned()))
                        .on_submit(move |_: &str| use_custom())
                        .flex_1()
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(move || theme().input)
                        .bg(move || theme().background)
                        .text_size(px(12.0))
                        .text_color(move || theme().foreground),
                )
                .child(btn("Use", use_custom)),
        );

    // The right column: thinking levels the runtime takes.
    let p5 = prefix.clone();
    let right = view()
        .w(px(170.0))
        .flex_shrink_0()
        .border_l_1()
        .border_color(move || theme().border)
        .child(
            row()
                .px_3()
                .py_2()
                .child(heading("THINKING").flex_1())
                .child(muted(move || runtime.get().as_str().to_owned())),
        )
        .child(dynamic(move || {
            let levels = catalog.get().map(|c| c.thinking).unwrap_or_default();
            let cur = value.get().and_then(|s| s.thinking);
            let mut out = vec![choice_row(
                format!("{p5}-thinking-default"),
                None,
                "Default".into(),
                String::new(),
                cur.is_none(),
                move || set_thinking(None),
            )];
            for t in levels {
                out.push(choice_row(
                    format!(
                        "{p5}-thinking-{}",
                        thinking_label(t).to_lowercase().replace(' ', "-")
                    ),
                    None,
                    thinking_label(t).into(),
                    String::new(),
                    cur == Some(t),
                    move || set_thinking(Some(t)),
                ));
            }
            out
        }));

    popover()
        .placement(Placement::Bottom)
        .align(Align::Start)
        .offset(px(4.0))
        .open(move || Some(open.get()))
        .on_open_change(move |e: &PopoverEvent| {
            if let PopoverEvent::OpenChange(next, _) = e {
                if *next {
                    query.set(String::new());
                    load();
                }
                open.set(*next);
            }
        })
        .trigger(trigger)
        .child(
            view()
                .w(px(580.0))
                .h(px(400.0))
                .flex_row()
                .rounded(px(10.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().popover)
                .child(left)
                .child(right),
        )
}

/// Every thinking level, for a catalog that could not be read.
fn agesk_core_levels() -> Vec<ThinkingLevel> {
    vec![
        ThinkingLevel::Off,
        ThinkingLevel::Minimal,
        ThinkingLevel::Low,
        ThinkingLevel::Medium,
        ThinkingLevel::High,
        ThinkingLevel::Xhigh,
        ThinkingLevel::Max,
    ]
}
