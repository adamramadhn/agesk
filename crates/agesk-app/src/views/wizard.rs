//! The new-agent wizard and Adopt.

use super::forms::form_frame;
use super::widgets::*;
use crate::state::{Section, Ui};
use agesk_protocol::*;
use nsh_base::{button, theme};
use nsh_core::prelude::*;
use std::path::PathBuf;

/// A row of choices; the chosen one is highlighted.
fn choices<T: Clone + PartialEq + 'static>(
    value: Signal<T>,
    options: Vec<(T, String)>,
    id_prefix: &str,
) -> impl IntoElement {
    let prefix = id_prefix.to_owned();
    row()
        .flex_wrap()
        .children(options.into_iter().map(move |(v, label)| {
            let (v1, v2) = (v.clone(), v.clone());
            button()
                .test_id(&format!(
                    "{prefix}-{}",
                    btn_id(&label).trim_start_matches("btn-")
                ))
                .px_3()
                .py_1()
                .rounded(px(6.0))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || {
                    if value.with(|x| *x == v1) {
                        theme().primary
                    } else {
                        theme().secondary
                    }
                })
                .child(text(label).text_size(px(12.0)).text_color(move || {
                    if value.with(|x| *x == v2) {
                        theme().primary_foreground
                    } else {
                        theme().secondary_foreground
                    }
                }))
                .on_press(move || value.set(v.clone()))
        }))
}

fn runtime_options() -> Vec<(RuntimeKind, String)> {
    vec![
        (RuntimeKind::ClaudeCode, "Claude Code".into()),
        (RuntimeKind::Pi, "Pi".into()),
        (RuntimeKind::Generic, "Generic".into()),
    ]
}

fn section(label: &str, child: impl IntoElement) -> AnyElement {
    view()
        .gap_1()
        .child(heading(label.to_owned()))
        .child(child)
        .into_element()
}

/// The new-agent wizard: name, runtime, folder, persona template, skills, first channels.
pub fn new_agent(ui: Ui) -> impl IntoElement {
    let name = signal(String::new());
    let id = signal(String::new());
    let runtime = signal(RuntimeKind::ClaudeCode);
    let template = signal("blank".to_owned());
    let templates: Signal<Vec<PersonaTemplate>> = signal(vec![]);
    let skills: Signal<Vec<String>> = signal(vec![]);
    let telegram = signal(false);
    let token = signal(String::new());
    let native = signal(false);
    let clients = signal(String::new());
    let provider = signal(String::new());
    let model = signal(String::new());

    let roots: Vec<(PathBuf, String)> = ui
        .settings
        .get_untracked()
        .map(|s| {
            s.roots
                .iter()
                .filter(|r| r.writable)
                .map(|r| (r.path.clone(), r.path.display().to_string()))
                .collect()
        })
        .unwrap_or_default();
    let parent = signal(roots.first().map(|r| r.0.clone()).unwrap_or_default());
    ui.call(|s| Ok(s.persona_templates()), move |t| templates.set(t));

    let library: Vec<SkillId> = ui
        .skills
        .get_untracked()
        .into_iter()
        .filter(|s| matches!(s.source, SkillSource::Library { .. }))
        .map(|s| s.id)
        .collect();

    let mut fields = vec![
        field("NAME", name, "e.g. Research Agent", "wizard-name").into_element(),
        field(
            "ID (optional)",
            id,
            "derived from the name: research-agent",
            "wizard-id",
        )
        .into_element(),
        section(
            "RUNTIME",
            choices(runtime, runtime_options(), "wizard-runtime"),
        ),
    ];
    if roots.is_empty() {
        fields.push(section(
            "FOLDER",
            muted("No writable root. Add a root in Settings and mark it writable first."),
        ));
    } else {
        fields.push(section(
            "CREATE INSIDE (a writable root)",
            choices(parent, roots, "wizard-root"),
        ));
    }
    fields.push(section(
        "PERSONA TEMPLATE",
        view().child(dynamic(move || {
            let opts: Vec<(String, String)> = templates
                .get()
                .into_iter()
                .map(|t| (t.id, t.name))
                .collect();
            vec![choices(template, opts, "wizard-template").into_element()]
        })),
    ));
    if !library.is_empty() {
        fields.push(section(
            "SKILLS FROM THE LIBRARY (linked)",
            row()
                .flex_wrap()
                .children(library.into_iter().map(move |s| {
                    let (k1, k2, k3) = (s.to_string(), s.to_string(), s.to_string());
                    button()
                        .test_id(&format!("wizard-skill-{s}"))
                        .px_3()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(move || {
                            if skills.with(|v| v.contains(&k1)) {
                                theme().primary
                            } else {
                                theme().secondary
                            }
                        })
                        .child(text(k3).text_size(px(12.0)).text_color(move || {
                            if skills.with(|v| v.contains(&k2)) {
                                theme().primary_foreground
                            } else {
                                theme().secondary_foreground
                            }
                        }))
                        .on_press(move || {
                            let k = s.to_string();
                            skills.update(|v| {
                                if let Some(i) = v.iter().position(|x| *x == k) {
                                    v.remove(i);
                                } else {
                                    v.push(k);
                                }
                            })
                        })
                })),
        ));
    }
    fields.push(section(
        "CHANNELS (saved disabled; enable them in the Channels tab)",
        view()
            .gap_2()
            .child(check("Telegram bot", telegram, "wizard-telegram"))
            .child(field(
                "BOT TOKEN REFERENCE",
                token,
                "env:TELEGRAM_BOT_TOKEN_MYAGENT",
                "wizard-token",
            ))
            .child(check("Native (agesk-chat)", native, "wizard-native"))
            .child(field(
                "ALLOWED CLIENTS",
                clients,
                "my-macbook",
                "wizard-clients",
            )),
    ));
    fields.push(section(
        "MODEL (optional)",
        row()
            .child(view().flex_1().child(field(
                "PROVIDER",
                provider,
                "anthropic",
                "wizard-provider",
            )))
            .child(view().flex_1().child(field(
                "MODEL ID",
                model,
                "claude-sonnet-5-5",
                "wizard-model",
            ))),
    ));

    form_frame(
        ui,
        "New agent",
        "Creates a folder with a persona file, a skills folder and agent.toml. Nothing outside the chosen root is touched.",
        fields,
        "Create Agent",
        move || {
            let n = name.get_untracked().trim().to_owned();
            let id_text = id.get_untracked().trim().to_owned();
            let id = if id_text.is_empty() {
                None
            } else {
                match AgentId::new(id_text) {
                    Ok(id) => Some(id),
                    Err(e) => {
                        ui.error.set(Some(format!("Agent id {e}")));
                        return;
                    }
                }
            };
            let mut channels = Vec::new();
            if telegram.get_untracked() {
                let t = token.get_untracked();
                let bot_token = if t.trim().is_empty() {
                    None
                } else {
                    match t.trim().parse::<SecretRef>() {
                        Ok(r) => Some(r),
                        Err(e) => {
                            ui.error.set(Some(format!("Bot token: {e}")));
                            return;
                        }
                    }
                };
                channels.push(ChannelBinding::Telegram(TelegramChannel {
                    bot_token,
                    ..Default::default()
                }));
            }
            if native.get_untracked() {
                channels.push(ChannelBinding::Native(NativeChannel {
                    allowed_clients: clients
                        .get_untracked()
                        .split([',', ' '])
                        .filter(|c| !c.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    ..Default::default()
                }));
            }
            let opt = |s: String| {
                let s = s.trim().to_owned();
                (!s.is_empty()).then_some(s)
            };
            let model_spec = match (opt(provider.get_untracked()), opt(model.get_untracked())) {
                (None, None) => None,
                (provider, id) => Some(ModelSpec {
                    provider,
                    id,
                    thinking: None,
                }),
            };
            let skills: Vec<SkillId> = skills
                .get_untracked()
                .into_iter()
                .filter_map(|s| SkillId::new(s).ok())
                .collect();
            let req = CreateAgentRequest {
                name: n,
                id,
                runtime: runtime.get_untracked(),
                parent_dir: parent.get_untracked(),
                persona_template: Some(template.get_untracked()),
                skills,
                channels,
                model: model_spec,
            };
            ui.call(
                move |s| s.create_agent(req),
                move |id| {
                    ui.tell(format!("Created agent {id}"));
                    ui.modal.set(None);
                    ui.section.set(Section::Agents);
                    ui.skills_changed();
                    ui.select_agent(id);
                },
            );
        },
    )
}

/// Adopt: write a manifest for an agent found on disk.
pub fn adopt(ui: Ui, agent: AgentId) -> AnyElement {
    let summary = ui
        .agents
        .get_untracked()
        .into_iter()
        .find(|a| a.id == agent);
    let Some(s) = summary else {
        return form_frame(
            ui,
            "Adopt",
            "The agent is gone; rescan.",
            vec![],
            "Close",
            move || ui.modal.set(None),
        )
        .into_element();
    };
    let detail = ui.detail.get_untracked().filter(|d| d.summary.id == agent);
    let local_skills = detail
        .map(|d| {
            d.skills
                .iter()
                .filter(|k| k.state == AttachState::Local)
                .count()
        })
        .unwrap_or(0);
    let name = signal(s.name.clone());
    let id = signal(s.id.to_string());
    let runtime = signal(s.runtime);
    let storage = signal(if s.writable {
        ManifestStorage::Inline
    } else {
        ManifestStorage::Registry
    });
    let copy = signal(false);
    let library: Option<PathBuf> = ui.settings.get_untracked().and_then(|st| {
        st.libraries
            .iter()
            .find(|l| l.writable)
            .map(|l| l.path.clone())
    });

    let mut storages = vec![(
        ManifestStorage::Registry,
        "Registry (agesk's data folder)".to_owned(),
    )];
    if s.writable {
        storages.insert(
            0,
            (
                ManifestStorage::Inline,
                "Inline (agent.toml in the folder)".to_owned(),
            ),
        );
    }
    let mut fields = vec![
        field("NAME", name, "Agent name", "adopt-name").into_element(),
        field("ID", id, "kebab-case id", "adopt-id").into_element(),
        section(
            "RUNTIME",
            choices(runtime, runtime_options(), "adopt-runtime"),
        ),
        section(
            "WHERE THE MANIFEST LIVES",
            choices(storage, storages, "adopt-storage"),
        ),
    ];
    if !s.writable {
        fields.push(muted(
            "The folder's root is read-only, so the manifest goes to agesk's registry and nothing is written in the folder.",
        ).into_element());
    }
    if local_skills > 0 {
        match &library {
            Some(lib) => fields.push(
                check(
                    &format!(
                        "Copy its {local_skills} local skill(s) into {} (copy, not move)",
                        lib.display()
                    ),
                    copy,
                    "adopt-copy-skills",
                )
                .into_element(),
            ),
            None => fields.push(
                muted(
                    "It has local skills; mark a library writable in Settings to copy them there.",
                )
                .into_element(),
            ),
        }
    }
    let path = s.path.clone();
    form_frame(
        ui,
        format!("Adopt {}", s.name),
        format!(
            "{} has no manifest yet. Adopting writes one.",
            s.path.display()
        ),
        fields,
        "Adopt Agent",
        move || {
            let id = match AgentId::new(id.get_untracked().trim()) {
                Ok(id) => id,
                Err(e) => {
                    ui.error.set(Some(format!("Agent id {e}")));
                    return;
                }
            };
            let req = AdoptRequest {
                path: path.clone(),
                runtime: runtime.get_untracked(),
                id,
                name: name.get_untracked(),
                storage: storage.get_untracked(),
                copy_skills_to: if copy.get_untracked() {
                    library.clone()
                } else {
                    None
                },
            };
            ui.call(
                move |s| s.adopt_agent(req),
                move |id| {
                    ui.tell(format!("Adopted {id}"));
                    ui.modal.set(None);
                    ui.skills_changed();
                    ui.select_agent(id);
                },
            );
        },
    )
    .into_element()
}

fn thinking_options() -> Vec<(Option<ThinkingLevel>, String)> {
    vec![
        (None, "Default".into()),
        (Some(ThinkingLevel::Off), "Off".into()),
        (Some(ThinkingLevel::Minimal), "Minimal".into()),
        (Some(ThinkingLevel::Low), "Low".into()),
        (Some(ThinkingLevel::Medium), "Medium".into()),
        (Some(ThinkingLevel::High), "High".into()),
        (Some(ThinkingLevel::Xhigh), "Xhigh".into()),
        (Some(ThinkingLevel::Max), "Max".into()),
    ]
}

/// Edits an adopted agent's manifest: name, workdir, model. Comments and keys agesk does
/// not know are kept.
pub fn edit_agent(ui: Ui, agent: AgentId) -> impl IntoElement {
    let detail = ui.detail.get_untracked().filter(|d| d.summary.id == agent);
    let Some(d) = detail else {
        return view()
            .p_4()
            .child(muted("Select the agent again to edit it."))
            .into_element();
    };
    let Some(rev) = d.manifest_rev.clone() else {
        return view()
            .p_4()
            .child(muted("This agent has no manifest yet; adopt it first."))
            .into_element();
    };
    let model = d.model.clone().unwrap_or_default();
    let name = signal(d.summary.name.clone());
    let workdir = signal(d.workdir.display().to_string());
    let provider = signal(model.provider.clone().unwrap_or_default());
    let model_id = signal(model.id.clone().unwrap_or_default());
    let thinking = signal(model.thinking);
    let file = match d.summary.storage {
        ManifestStorage::Registry => "its manifest in agesk's registry",
        _ => "agent.toml",
    };

    let fields = vec![
        field("NAME", name, "Research assistant", "edit-name").into_element(),
        field(
            "WORKDIR",
            workdir,
            ". (the agent's folder) or a folder inside it",
            "edit-workdir",
        )
        .into_element(),
        section(
            "MODEL (optional)",
            view()
                .gap_2()
                .child(
                    row()
                        .child(view().flex_1().child(field(
                            "PROVIDER",
                            provider,
                            "anthropic",
                            "edit-provider",
                        )))
                        .child(view().flex_1().child(field(
                            "MODEL ID",
                            model_id,
                            "claude-sonnet-5-5",
                            "edit-model",
                        ))),
                )
                .child(heading("THINKING"))
                .child(choices(thinking, thinking_options(), "edit-thinking")),
        ),
    ];

    form_frame(
        ui,
        format!("Edit {}", d.summary.name),
        format!(
            "Changes {file}. Comments and keys agesk does not know are kept, and the previous version goes to agesk's history. Channels are edited in the Channels tab."
        ),
        fields,
        "Save Changes",
        move || {
            let opt = |s: String| {
                let s = s.trim().to_owned();
                (!s.is_empty()).then_some(s)
            };
            let wd = workdir.get_untracked();
            let edit = AgentEdit {
                name: name.get_untracked(),
                workdir: PathBuf::from(opt(wd).unwrap_or_else(|| ".".into())),
                model: Some(ModelSpec {
                    provider: opt(provider.get_untracked()),
                    id: opt(model_id.get_untracked()),
                    thinking: thinking.get_untracked(),
                }),
            };
            let (agent, rev) = (agent.clone(), rev.clone());
            let a2 = agent.clone();
            ui.call(
                move |s| s.update_agent(&agent, edit, rev),
                move |_| {
                    ui.tell(format!("Saved {a2}'s manifest"));
                    ui.modal.set(None);
                    ui.load_agents();
                },
            );
        },
    )
    .into_element()
}
