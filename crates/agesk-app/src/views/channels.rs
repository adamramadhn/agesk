//! The Channels tab: `[[channels]]` of the manifest as a form.
//!
//! Secrets are references only: the token field accepts `env:NAME` or `keychain:name`
//! (`SecretRef` refuses anything else, without echoing it). Unknown fields and channel
//! kinds are kept as they are.

use super::widgets::*;
use crate::state::{Modal, Ui};
use agesk_protocol::*;
use nsh_base::theme;
use nsh_core::element::input;
use nsh_core::prelude::*;

/// One channel being edited.
#[derive(Clone)]
enum Draft {
    Telegram {
        enabled: Signal<bool>,
        token: Signal<String>,
        users: Signal<String>,
        groups: Signal<bool>,
        extra: Extra,
    },
    Native {
        enabled: Signal<bool>,
        clients: Signal<String>,
        extra: Extra,
    },
    Other(ChannelBinding),
}

fn draft_of(c: &ChannelBinding) -> Draft {
    match c {
        ChannelBinding::Telegram(t) => Draft::Telegram {
            enabled: signal(t.enabled),
            token: signal(
                t.bot_token
                    .as_ref()
                    .map(|r| r.to_string())
                    .unwrap_or_default(),
            ),
            users: signal(
                t.allowed_user_ids
                    .iter()
                    .map(|u| u.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            groups: signal(t.allow_groups),
            extra: t.extra.clone(),
        },
        ChannelBinding::Native(n) => Draft::Native {
            enabled: signal(n.enabled),
            clients: signal(n.allowed_clients.join(", ")),
            extra: n.extra.clone(),
        },
        other => Draft::Other(other.clone()),
    }
}

fn list(s: &str) -> Vec<String> {
    s.split([',', ' ', '\n'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The binding a draft stands for, or what is wrong with it.
fn binding_of(d: &Draft) -> Result<ChannelBinding, String> {
    Ok(match d {
        Draft::Telegram {
            enabled,
            token,
            users,
            groups,
            extra,
        } => {
            let token = token.get_untracked();
            let bot_token = if token.trim().is_empty() {
                None
            } else {
                Some(
                    token
                        .trim()
                        .parse::<SecretRef>()
                        .map_err(|e| format!("Telegram bot token: {e}"))?,
                )
            };
            let mut ids = Vec::new();
            for u in list(&users.get_untracked()) {
                ids.push(
                    u.parse::<i64>()
                        .map_err(|_| format!("Telegram user id `{u}` is not a number"))?,
                );
            }
            ChannelBinding::Telegram(TelegramChannel {
                enabled: enabled.get_untracked(),
                bot_token,
                allowed_user_ids: ids,
                allow_groups: groups.get_untracked(),
                extra: extra.clone(),
            })
        }
        Draft::Native {
            enabled,
            clients,
            extra,
        } => ChannelBinding::Native(NativeChannel {
            enabled: enabled.get_untracked(),
            allowed_clients: list(&clients.get_untracked()),
            extra: extra.clone(),
        }),
        Draft::Other(b) => b.clone(),
    })
}

/// What the token field holds: a valid reference, nothing, or a refusal.
fn token_hint(text: &str, secrets: &[SecretCheck]) -> (String, Tone) {
    let t = text.trim();
    if t.is_empty() {
        return ("no token reference".into(), Tone::Neutral);
    }
    match t.parse::<SecretRef>() {
        Err(e) => (e.to_string(), Tone::Error),
        Ok(r) => match secrets.iter().find(|s| s.reference == r).map(|s| s.status) {
            Some(SecretStatus::Present) => match r {
                SecretRef::Keychain(_) => (
                    format!(
                        "{r}: an item with this name is in {}",
                        crate::platform::KEYCHAIN
                    ),
                    Tone::Info,
                ),
                SecretRef::Env(_) => (format!("{r}: present in the gateway env file"), Tone::Info),
            },
            Some(SecretStatus::Missing) => match r {
                SecretRef::Keychain(_) => (
                    format!(
                        "{r}: no item with this name in {}",
                        crate::platform::KEYCHAIN
                    ),
                    Tone::Warn,
                ),
                SecretRef::Env(_) => (
                    format!("{r}: missing from the gateway env file"),
                    Tone::Warn,
                ),
            },
            Some(SecretStatus::Unknown) => (
                format!("{r}: cannot be checked on this machine"),
                Tone::Neutral,
            ),
            None => (format!("{r}: checked after saving"), Tone::Neutral),
        },
    }
}

fn text_input(
    value: Signal<String>,
    placeholder: &str,
    test_id: &str,
    enabled: bool,
) -> impl IntoElement {
    input()
        .test_id(test_id)
        .default_value(value.get_untracked())
        .placeholder(placeholder.to_owned())
        .readonly(!enabled)
        .on_change(move |s: &str| value.set(s.to_owned()))
        .px_2()
        .py_1()
        .rounded(px(6.0))
        .border_1()
        .border_color(move || theme().input)
        .text_size(px(13.0))
        .text_color(move || theme().foreground)
}

pub fn channels_form(ui: Ui) -> impl IntoElement {
    scroll().flex_1().child(dynamic(move || {
        let Some(d) = ui.detail.get() else { return vec![] };
        if !d.summary.adopted() {
            let id = d.summary.id.clone();
            return vec![
                view()
                    .p_4()
                    .gap_2()
                    .child(body("Channels say how people reach this agent (a Telegram bot, the agesk-chat app). They are kept in its manifest, and this agent has none yet: adopt it first."))
                    .child(row().child(primary_btn("Adopt This Agent…", move || ui.modal.set(Some(Modal::Adopt(id.clone()))))))
                    .into_element(),
            ];
        }
        let editable = d.summary.writable || d.summary.storage == ManifestStorage::Registry;
        let drafts: Stored<Vec<Draft>> = stored(d.channels.iter().map(draft_of).collect());
        let shape = signal(0u64);
        let secrets = d.secrets.clone();
        let agent = d.summary.id.clone();
        let rev = d.manifest_rev.clone().unwrap_or_else(Rev::absent);

        let mut top = view().px_4().py_2().gap_2().child(muted(
            "How people reach this agent once agesk-gateway runs it. agesk only saves the settings here; nothing is sent yet. A Telegram bot serves one agent, and its token is never stored: write where the gateway finds it (env:NAME or keychain:name).",
        ));
        if !editable {
            top = top.child(badge_tip("read-only", Tone::Neutral, "The manifest is in a read-only root. Mark the root writable in Settings to change channels."));
        } else {
            top = top.child(
                row()
                    .child(btn("Add Telegram", move || {
                        drafts.with(|v| v.push(draft_of(&ChannelBinding::Telegram(Default::default()))));
                        shape.update(|n| *n += 1);
                    }))
                    .child(btn("Add agesk-chat", move || {
                        drafts.with(|v| v.push(draft_of(&ChannelBinding::Native(Default::default()))));
                        shape.update(|n| *n += 1);
                    }))
                    .child(view().flex_1())
                    .child(primary_btn("Save Channels", move || {
                        let list: Result<Vec<ChannelBinding>, String> =
                            drafts.with(|v| v.iter().map(binding_of).collect());
                        let list = match list {
                            Ok(l) => l,
                            Err(e) => {
                                ui.error.set(Some(e));
                                return;
                            }
                        };
                        let (a, r) = (agent.clone(), rev.clone());
                        ui.call_with(
                            move |s| s.set_channels(&a, list, r),
                            move |res| match res {
                                Ok(_) => {
                                    ui.tell("Channels saved to the manifest");
                                    ui.load_agents();
                                }
                                Err(AgeskError::Conflict { path, .. }) => {
                                    ui.error.set(Some(format!(
                                        "{} changed on disk; the form was reloaded, make your change again",
                                        path.display()
                                    )));
                                    ui.load_agents();
                                }
                                Err(e) => ui.fail(&e),
                            },
                        );
                    })),
            );
        }

        let cards = dynamic(move || {
            let _ = shape.get();
            let n = drafts.with(|v| v.len());
            if n == 0 {
                return vec![view().px_4().py_2().child(muted("No channels yet. Add a Telegram bot or the agesk-chat app above.")).into_element()];
            }
            (0..n)
                .map(|i| channel_card(i, drafts, shape, secrets.clone(), editable).into_element())
                .collect()
        });
        vec![top.into_element(), cards]
    }))
}

fn channel_card(
    i: usize,
    drafts: Stored<Vec<Draft>>,
    shape: Signal<u64>,
    secrets: Vec<SecretCheck>,
    editable: bool,
) -> impl IntoElement {
    let d = drafts.with(|v| v[i].clone());
    let remove = move || {
        drafts.with(|v| {
            v.remove(i);
        });
        shape.update(|n| *n += 1);
    };
    let card = view()
        .mx_4()
        .my_2()
        .p_3()
        .gap_2()
        .rounded(px(8.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().card);
    match d {
        Draft::Telegram {
            enabled,
            token,
            users,
            groups,
            ..
        } => {
            let hint = computed(move || token_hint(&token.get(), &secrets));
            let mut head = row()
                .child(title("Telegram"))
                .child(view().flex_1())
                .child(check("Enabled", enabled, &format!("ch-{i}-enabled")));
            if editable {
                head = head.child(btn_as(&format!("btn-remove-{i}"), "Remove", remove));
            }
            card.child(head)
                .child(heading(
                    "BOT TOKEN: WHERE THE GATEWAY FINDS IT (env:NAME or keychain:name)",
                ))
                .child(text_input(
                    token,
                    "env:TELEGRAM_BOT_TOKEN_MYAGENT",
                    &format!("ch-{i}-token"),
                    editable,
                ))
                .child(dynamic(move || {
                    let (msg, tone) = hint.get();
                    vec![
                        row()
                            .child(badge(
                                match tone {
                                    Tone::Error => "refused",
                                    Tone::Info => "present",
                                    Tone::Warn => "missing",
                                    _ => "not checked",
                                },
                                tone,
                            ))
                            .child(muted(msg).test_id(&format!("ch-{i}-token-status")))
                            .into_element(),
                    ]
                }))
                .child(heading(
                    "TELEGRAM USERS ALLOWED TO TALK TO IT (numeric user ids, comma separated)",
                ))
                .child(text_input(
                    users,
                    "123456789, 987654321",
                    &format!("ch-{i}-users"),
                    editable,
                ))
                .child(check(
                    "Allow group chats",
                    groups,
                    &format!("ch-{i}-groups"),
                ))
        }
        Draft::Native {
            enabled, clients, ..
        } => {
            let mut head = row()
                .child(title("agesk-chat app"))
                .child(view().flex_1())
                .child(check("Enabled", enabled, &format!("ch-{i}-enabled")));
            if editable {
                head = head.child(btn_as(&format!("btn-remove-{i}"), "Remove", remove));
            }
            card.child(head)
                .child(heading("DEVICES ALLOWED TO CHAT (names, comma separated)"))
                .child(text_input(
                    clients,
                    "my-macbook, my-android",
                    &format!("ch-{i}-clients"),
                    editable,
                ))
        }
        Draft::Other(b) => {
            let mut head = row()
                .child(title(b.kind().to_string()))
                .child(badge(
                    if b.enabled() { "enabled" } else { "disabled" },
                    Tone::Neutral,
                ))
                .child(view().flex_1());
            if editable {
                head = head.child(btn_as(&format!("btn-remove-{i}"), "Remove", remove));
            }
            card.child(head).child(muted(
                "A channel kind this agesk does not know; it is kept in the manifest as it is.",
            ))
        }
    }
}
