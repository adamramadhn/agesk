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

/// The library skills as chips to choose, filtered by `query`.
fn skill_chips(
    library: Vec<SkillId>,
    chosen: Signal<Vec<String>>,
    query: Signal<String>,
) -> impl IntoElement {
    view().child(dynamic(move || {
        let q = query.get().trim().to_lowercase();
        let shown: Vec<SkillId> = library
            .iter()
            .filter(|s| q.is_empty() || s.as_str().contains(&q))
            .cloned()
            .collect();
        if shown.is_empty() {
            return vec![muted("No skill matches the filter.").into_element()];
        }
        vec![
            row()
                .flex_wrap()
                .children(shown.into_iter().map(move |s| {
                    let (k1, k2, k3) = (s.to_string(), s.to_string(), s.to_string());
                    button()
                        .test_id(&format!("wizard-skill-{s}"))
                        .px_3()
                        .py_1()
                        .rounded(px(6.0))
                        .bg(move || {
                            if chosen.with(|v| v.contains(&k1)) {
                                theme().primary
                            } else {
                                theme().secondary
                            }
                        })
                        .child(text(k3).text_size(px(12.0)).text_color(move || {
                            if chosen.with(|v| v.contains(&k2)) {
                                theme().primary_foreground
                            } else {
                                theme().secondary_foreground
                            }
                        }))
                        .on_press(move || {
                            let k = s.to_string();
                            chosen.update(|v| {
                                if let Some(i) = v.iter().position(|x| *x == k) {
                                    v.remove(i);
                                } else {
                                    v.push(k);
                                }
                            })
                        })
                }))
                .into_element(),
        ]
    }))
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
    let model: Signal<Option<ModelSpec>> = signal(None);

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
            "leave empty to make it from the name",
            "wizard-id",
        )
        .into_element(),
        section(
            "RUNTIME",
            view()
                .gap_1()
                .child(choices(runtime, runtime_options(), "wizard-runtime"))
                .child(muted(move || {
                    match runtime.get() {
                        RuntimeKind::ClaudeCode => {
                            "For the Claude Code CLI: a CLAUDE.md persona and .claude/skills/."
                        }
                        RuntimeKind::Pi => "For Pi: an AGENTS.md persona and .pi/skills/.",
                        RuntimeKind::Generic => "Not tied to a runtime: a persona.md and skills/.",
                    }
                    .to_owned()
                })),
        ),
    ];
    if roots.is_empty() {
        fields.push(section(
            "FOLDER",
            note(
                "No folder is writable yet, so agesk has nowhere to create the agent. Mark a root writable in Settings first.",
                Some((
                    "Open Settings".into(),
                    Box::new(move || {
                        ui.modal.set(None);
                        ui.section.set(Section::Settings);
                    }),
                )),
            ),
        ));
    } else {
        fields.push(section(
            "CREATE INSIDE (a writable root)",
            view()
                .gap_1()
                .child(choices(parent, roots, "wizard-root"))
                .child(
                    muted(move || {
                        let n = name.get();
                        let given = id.get();
                        if n.trim().is_empty() && given.trim().is_empty() {
                            return "Type a name to see where the agent goes.".to_owned();
                        }
                        let folder = match given.trim() {
                            "" => slug(&n),
                            g => g.to_owned(),
                        };
                        let (persona, skills_dir) = match runtime.get() {
                            RuntimeKind::ClaudeCode => ("CLAUDE.md", ".claude/skills/"),
                            RuntimeKind::Pi => ("AGENTS.md", ".pi/skills/"),
                            RuntimeKind::Generic => ("persona.md", "skills/"),
                        };
                        format!(
                            "Creates the folder {}/{folder}/ with {persona}, {skills_dir} and agent.toml.",
                            parent.get().display()
                        )
                    })
                    .test_id("wizard-preview"),
                ),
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
        let query = signal(String::new());
        let total = library.len();
        fields.push(section(
            "SKILLS FROM THE LIBRARY (optional)",
            view()
                .gap_2()
                .child(muted(
                    "Chosen skills are linked, not copied: the agent uses the library's version, so later edits to a skill reach it too. Change them any time in the Skills tab.",
                ))
                .child(
                    row()
                        .child(view().flex_1().child(field(
                            "",
                            query,
                            &format!("Filter {total} skills"),
                            "wizard-skill-filter",
                        )))
                        .child(muted(move || match skills.with(|v| v.len()) {
                            0 => "none chosen".to_owned(),
                            n => format!("{n} chosen"),
                        })),
                )
                .child(skill_chips(library, skills, query)),
        ));
    }
    // A token reference that names this agent, as an example.
    let token_example = move || {
        let folder = match id.get_untracked().trim() {
            "" => slug(&name.get_untracked()),
            g => g.to_owned(),
        };
        format!(
            "env:TELEGRAM_BOT_TOKEN_{}",
            folder.to_uppercase().replace('-', "_")
        )
    };
    fields.push(section(
        "CHANNELS (optional)",
        view()
            .gap_2()
            .child(muted(
                "How people will reach this agent once agesk-gateway runs it. They are saved switched off; turn them on in the Channels tab when the gateway is ready.",
            ))
            .child(check("Telegram bot", telegram, "wizard-telegram"))
            .child(dynamic(move || {
                if !telegram.get() {
                    return vec![];
                }
                vec![
                    view()
                        .pl_6()
                        .gap_1()
                        .child(field(
                            "BOT TOKEN: WHERE THE GATEWAY FINDS IT",
                            token,
                            &token_example(),
                            "wizard-token",
                        ))
                        .child(muted(
                            "Write env:NAME (a variable in the gateway env file) or keychain:name. Never paste the token itself: agesk refuses it.",
                        ))
                        .into_element(),
                ]
            }))
            .child(check("agesk-chat app", native, "wizard-native"))
            .child(dynamic(move || {
                if !native.get() {
                    return vec![];
                }
                vec![
                    view()
                        .pl_6()
                        .child(field(
                            "DEVICES ALLOWED TO CHAT (names, comma separated)",
                            clients,
                            "my-macbook, my-android",
                            "wizard-clients",
                        ))
                        .into_element(),
                ]
            })),
    ));
    fields.push(section(
        "MODEL (optional)",
        super::model_picker::model_picker(ui, runtime, model, "wizard-model"),
    ));

    form_frame(
        ui,
        "New agent",
        "A new agent gets its own folder inside a writable root, with a persona file, a skills folder and agent.toml. Nothing outside that folder is touched.",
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
            let model_spec = model.get_untracked();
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
        field(
            "ID (lowercase letters, digits and -; how the gateway and other tools name it)",
            id,
            "e.g. research",
            "adopt-id",
        )
        .into_element(),
        section(
            "RUNTIME",
            choices(runtime, runtime_options(), "adopt-runtime"),
        ),
        section(
            "WHERE THE MANIFEST LIVES",
            view()
                .gap_1()
                .child(choices(storage, storages, "adopt-storage"))
                .child(muted(move || {
                    match storage.get() {
                        ManifestStorage::Inline => "agent.toml goes in the agent's folder, next to its persona. Commit it with the project.",
                        _ => "The manifest stays in agesk's data folder and nothing is written in the agent's folder. Best for ~/.claude and other folders you keep read-only.",
                    }
                    .to_owned()
                })),
        ),
    ];
    if !s.writable {
        fields
            .push(muted("Its root is read-only, so only the registry is offered.").into_element());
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
            "Adopting gives this agent a manifest: an id, a name and a runtime, plus a place for its channels and model. Its persona and skills stay as they are. Folder: {}",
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
    let name = signal(d.summary.name.clone());
    let workdir = signal(d.workdir.display().to_string());
    let model: Signal<Option<ModelSpec>> = signal(d.model.clone());
    let runtime = signal(d.summary.runtime);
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
            super::model_picker::model_picker(ui, runtime, model, "edit-model"),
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
                model: model.get_untracked(),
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
