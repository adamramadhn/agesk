//! Detail tabs: Skills, Channels, Files, Config.

use super::widgets::*;
use crate::state::Ui;
use agesk_protocol::*;
use nsh_base::{button, editor, theme};
use nsh_core::prelude::*;

fn detail(ui: Ui) -> Option<AgentDetail> {
    ui.detail.get()
}

// --- Skills --------------------------------------------------------------------

fn state_label(s: &AttachState) -> (String, Tone) {
    match s {
        AttachState::Linked { target } => (format!("linked → {}", target.display()), Tone::Neutral),
        AttachState::Copied { drift: false } => ("copied".into(), Tone::Neutral),
        AttachState::Copied { drift: true } => ("copied · drifted from library".into(), Tone::Warn),
        AttachState::Local => ("local to this agent".into(), Tone::Neutral),
        AttachState::Broken { target } => {
            (format!("broken link → {}", target.display()), Tone::Error)
        }
    }
}

/// What each attach state means, for its badge's hint.
fn state_tip(s: &AttachState) -> &'static str {
    match s {
        AttachState::Linked { .. } => {
            "A link to the library's skill: edits to the skill in the library reach this agent."
        }
        AttachState::Copied { drift: false } => {
            "An independent copy of a library skill, the same as the library's for now."
        }
        AttachState::Copied { drift: true } => {
            "An independent copy that no longer matches the library's version. Detach it and link or copy it again to take the library's version."
        }
        AttachState::Local => {
            "Exists only in this agent's folder, not in a library. Remove it from the Files tab."
        }
        AttachState::Broken { .. } => {
            "The link points to a skill that is gone. Detach it to clean up."
        }
    }
}

pub fn skills_tab(ui: Ui) -> impl IntoElement {
    scroll().flex_1().child(dynamic(move || {
        let Some(d) = detail(ui) else { return vec![] };
        let mut out: Vec<AnyElement> = vec![
            view()
                .px_4()
                .pt_3()
                .pb_1()
                .child(heading(format!("THIS AGENT'S SKILLS ({})", d.skills.len())))
                .into_element(),
        ];
        if d.skills.is_empty() {
            out.push(
                view()
                    .px_4()
                    .py_2()
                    .child(muted("No skills yet. Add some from the library below."))
                    .into_element(),
            );
        }
        for s in d.skills.iter().cloned() {
            let (label, tone) = state_label(&s.state);
            let detachable = d.summary.writable && !matches!(s.state, AttachState::Local);
            let agent = d.summary.id.clone();
            let skill = s.skill.clone();
            let mut r = row()
                .px_4()
                .py_2()
                .border_b_1()
                .border_color(move || theme().border)
                .child(
                    view()
                        .flex_1()
                        .gap_1()
                        .child(body(s.skill.to_string()))
                        .child(muted(s.path.display().to_string()).truncate()),
                )
                .child(badge_tip(label, tone, state_tip(&s.state)));
            if detachable {
                r = r.child(btn_as(
                    &format!("btn-detach-{}", s.skill),
                    "Detach",
                    move || {
                        let (a, k) = (agent.clone(), skill.clone());
                        ui.call(
                            move |svc| svc.detach_skill(&a, &k),
                            move |_| {
                                ui.tell("Skill detached; the library keeps its copy");
                                ui.load_agents();
                                ui.load_skills();
                            },
                        );
                    },
                ));
            }
            out.push(r.into_element());
        }
        out.push(super::skills::attach_bar(ui, &d).into_element());
        out
    }))
}

// --- Channels (read-only here; the form is in channels.rs) ---------------------

pub fn channels_tab(ui: Ui) -> impl IntoElement {
    super::channels::channels_form(ui)
}

// --- Files -----------------------------------------------------------------------

pub fn files_tab(ui: Ui) -> impl IntoElement {
    scroll().flex_1().child(dynamic(move || {
        let Some(d) = detail(ui) else { return vec![] };
        let base = d.summary.path.clone();
        let editor_app = ui
            .settings
            .with(|s| s.as_ref().and_then(|s| s.external_editor.clone()));
        let mut out = vec![
            view()
                .px_4()
                .py_2()
                .child(muted(if d.files_truncated {
                    format!(
                        "Showing the first {} entries; the folder holds more (open it in Finder to see everything). Secret files are listed by name only and never opened.",
                        d.files.len()
                    )
                } else {
                    format!(
                        "{} entries. Secret files are listed by name only and never opened.",
                        d.files.len()
                    )
                }))
                .into_element(),
        ];
        for f in d.files {
            let depth = f.path.components().count().saturating_sub(1);
            let name = f
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (icon, extra) = match &f.kind {
                FileKind::Dir => ("▸", String::new()),
                FileKind::File { size } => ("·", format!("{size} B")),
                FileKind::Symlink { target } => ("↪", format!("→ {}", target.display())),
            };
            let secret = f.sensitivity == Sensitivity::Secret;
            let abs = base.join(&f.path);
            let abs2 = abs.clone();
            let mut r = row()
                .pl(px(16.0 + 14.0 * depth as f32))
                .pr_4()
                .py_1()
                .child(muted(icon))
                .child(body(name))
                .child(muted(extra))
                .child(view().flex_1());
            if secret {
                r = r.child(badge("secret · name only", Tone::Warn));
            }
            r = r.child(btn("Reveal", move || {
                let p = abs.clone();
                spawn(async move {
                    if let Err(e) = reveal_path(p).await {
                        ui.error.set(Some(e));
                    }
                });
            }));
            if !secret && !matches!(f.kind, FileKind::Dir) {
                let abs3 = abs2.clone();
                r = r.child(btn("Open", move || {
                    let p = abs2.clone();
                    spawn(async move {
                        if let Err(e) = open_path(p).await {
                            ui.error.set(Some(e));
                        }
                    });
                }));
                if let Some(app) = editor_app.clone() {
                    r = r.child(btn(format!("Edit in {app}"), move || {
                        open_in(ui, app.clone(), abs3.clone())
                    }));
                }
            }
            out.push(r.into_element());
        }
        out
    }))
}

/// Opens `path` with the external editor from Settings (`open -a <app> <path>`).
fn open_in(ui: Ui, app: String, path: std::path::PathBuf) {
    ui.call(
        move |_| {
            let status = std::process::Command::new("/usr/bin/open")
                .arg("-a")
                .arg(&app)
                .arg(&path)
                .status()
                .map_err(|e| AgeskError::Io {
                    path: path.clone(),
                    cause: e.to_string(),
                })?;
            if status.success() {
                Ok(())
            } else {
                Err(AgeskError::Io {
                    path,
                    cause: format!("`open -a {app}` failed ({status})"),
                })
            }
        },
        |_| {},
    );
}

// --- Config ----------------------------------------------------------------------

fn language(f: DocFormat) -> &'static str {
    match f {
        DocFormat::Json => "json",
        DocFormat::Yaml => "yaml",
        DocFormat::Toml => "toml",
        DocFormat::Markdown => "markdown",
        DocFormat::Text => "text",
    }
}

pub fn config_tab(ui: Ui) -> impl IntoElement {
    view()
        .flex_1()
        .child(dynamic(move || {
            let Some(d) = detail(ui) else { return vec![] };
            if d.config_files.is_empty() {
                return vec![
                    view()
                        .p_4()
                        .child(muted("This agent has no runtime config files."))
                        .into_element(),
                ];
            }
            let agent = d.summary.id.clone();
            vec![
                row()
                    .px_4()
                    .py_2()
                    .children(d.config_files.into_iter().map(move |c| {
                        let (a, id) = (agent.clone(), c.id.clone());
                        let id2 = c.id.clone();
                        button()
                            .px_3()
                            .py_1()
                            .rounded(px(6.0))
                            .bg(move || {
                                if ui
                                    .config
                                    .with(|x| x.as_ref().is_some_and(|x| x.file == id2))
                                {
                                    theme().accent
                                } else {
                                    theme().secondary
                                }
                            })
                            .child(body(c.id.to_string()))
                            .on_press(move || ui.open_config(a.clone(), id.clone()))
                    }))
                    .into_element(),
            ]
        }))
        .child(view().flex_1().child(dynamic(move || {
            let Some(doc) = ui.config.get() else {
                return vec![
                    view()
                        .p_4()
                        .child(muted(
                            "Choose a file. Values under sensitive keys are shown as ••••.",
                        ))
                        .into_element(),
                ];
            };
            let note = if doc.redacted.is_empty() {
                "Nothing redacted.".to_owned()
            } else {
                format!("Redacted: {}", doc.redacted.join(", "))
            };
            vec![
                view().px_4().pb_2().child(muted(note)).into_element(),
                editor()
                    .test_id("config-view")
                    .language(Some(SharedString::from(language(doc.format))))
                    .read_only(true)
                    .default_value(doc.text)
                    .flex_1()
                    .into_element(),
            ]
        })))
}
