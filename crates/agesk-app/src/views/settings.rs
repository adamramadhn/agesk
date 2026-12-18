//! The Settings section: roots (+ writable), libraries, gateway env file, backups, editor.

use super::widgets::*;
use crate::state::Ui;
use agesk_protocol::*;
use nsh_base::{button, theme};
use nsh_core::element::input;
use nsh_core::file_dialog::OpenDialog;
use nsh_core::prelude::*;
use std::path::PathBuf;

fn runtime_cycle(r: Option<RuntimeKind>) -> Option<RuntimeKind> {
    match r {
        None => Some(RuntimeKind::ClaudeCode),
        Some(RuntimeKind::ClaudeCode) => Some(RuntimeKind::Pi),
        Some(RuntimeKind::Pi) => Some(RuntimeKind::Generic),
        Some(RuntimeKind::Generic) => None,
    }
}

fn small(label: String, test_id: String, on: impl Fn() + 'static) -> impl IntoElement {
    button()
        .test_id(&test_id)
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().secondary)
        .child(
            text(label)
                .text_size(px(11.0))
                .text_color(move || theme().secondary_foreground),
        )
        .on_press(on)
}

fn opt_input(value: Signal<String>, placeholder: &str, test_id: &str) -> impl IntoElement {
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
        .text_size(px(13.0))
        .text_color(move || theme().foreground)
}

/// [`small`] that explains itself on hover.
fn small_tip(
    label: String,
    test_id: String,
    explain: &str,
    on: impl Fn() + 'static,
) -> impl IntoElement {
    view()
        .tooltip(tip(explain))
        .child(small(label, test_id, on))
}

/// Asks for a folder and hands it to `then`.
fn pick_folder(ui: Ui, title: &'static str, then: impl FnOnce(PathBuf) + 'static) {
    spawn(async move {
        match pick_paths(OpenDialog::folders().title(title)).await {
            Ok(Some(paths)) => {
                if let Some(p) = paths.into_iter().next() {
                    then(p);
                }
            }
            Ok(None) => {}
            Err(e) => ui.error.set(Some(e)),
        }
    });
}

/// The middle pane: the settings form.
pub fn settings_view(ui: Ui) -> impl IntoElement {
    scroll()
        .flex_1()
        .bg(move || theme().background)
        .child(dynamic(move || {
            let Some(current) = ui.settings.get() else {
                return vec![
                    view()
                        .p_4()
                        .child(muted("Loading settings…"))
                        .into_element(),
                ];
            };
            let draft: Stored<Settings> = stored(current.clone());
            let shape = signal(0u64);
            let env_file = signal(
                current
                    .gateway_env_file
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            );
            let keep = signal(current.keep_versions.to_string());
            let editor_app = signal(current.external_editor.clone().unwrap_or_default());
            // Whether the form differs from the saved settings.
            let saved = current.clone();
            let unsaved = dynamic(move || {
                let _ = shape.get();
                let lists_changed = draft.with(|d| {
                    d.roots != saved.roots || d.libraries != saved.libraries
                });
                let env_saved = saved
                    .gateway_env_file
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let changed = lists_changed
                    || env_file.get().trim() != env_saved
                    || keep.get().trim() != saved.keep_versions.to_string()
                    || editor_app.get().trim()
                        != saved.external_editor.clone().unwrap_or_default();
                if changed {
                    vec![badge("unsaved changes", Tone::Warn).into_element()]
                } else {
                    vec![]
                }
            });

            let lists = dynamic(move || {
                let _ = shape.get();
                let s = draft.get();
                let mut out: Vec<AnyElement> =
                    vec![
                        heading("ROOTS: FOLDERS AGESK SCANS FOR AGENTS").into_element(),
                        muted("A root is an agent itself (~/.claude, ~/.pi/agent) or a folder holding agents, one per subfolder. agesk edits files only in roots where editing is allowed.").into_element(),
                    ];
                for (i, r) in s.roots.iter().enumerate() {
                    let writable = r.writable;
                    out.push(
                        view()
                            .py_1()
                            .gap_1()
                            .child(body(r.path.display().to_string()).truncate())
                            .child(
                                row()
                                    .child(small(
                                        if writable {
                                            "Editing allowed".into()
                                        } else {
                                            "Read-only · click to allow editing".into()
                                        },
                                        format!("root-{i}-writable"),
                                        move || {
                                            draft.with(|s| {
                                                s.roots[i].writable = !s.roots[i].writable
                                            });
                                            shape.update(|n| *n += 1);
                                        },
                                    ))
                                    .child(small_tip(
                                        format!(
                                            "Runtime: {}",
                                            match r.runtime {
                                                None => "auto-detect",
                                                Some(RuntimeKind::ClaudeCode) => "Claude Code",
                                                Some(RuntimeKind::Pi) => "Pi",
                                                Some(RuntimeKind::Generic) => "Generic",
                                            }
                                        ),
                                        format!("root-{i}-runtime"),
                                        "Which runtime this folder's agents are for. Auto-detect reads each folder's files; click to choose another.",
                                        move || {
                                            draft.with(|s| {
                                                s.roots[i].runtime =
                                                    runtime_cycle(s.roots[i].runtime)
                                            });
                                            shape.update(|n| *n += 1);
                                        },
                                    ))
                                    .child(small_tip(
                                        "Remove".into(),
                                        format!("root-{i}-remove"),
                                        "Stops scanning this folder after you save. Nothing on disk is deleted.",
                                        move || {
                                            draft.with(|s| {
                                                s.roots.remove(i);
                                            });
                                            shape.update(|n| *n += 1);
                                        },
                                    )),
                            )
                            .into_element(),
                    );
                }
                out.push(
                    row()
                        .child(btn("Add Root…", move || {
                            pick_folder(ui, "Choose a folder agesk scans for agents", move |p| {
                                draft.with(|s| {
                                    s.roots.push(RootSetting {
                                        path: p,
                                        runtime: None,
                                        writable: false,
                                    })
                                });
                                shape.update(|n| *n += 1);
                            })
                        }))
                        .into_element(),
                );
                out.push(heading("SKILL LIBRARIES").into_element());
                out.push(muted("Folders of shared skills that agents link to or copy from. Skills installed by the `skills` CLI are only linked, never edited.").into_element());
                for (i, l) in s.libraries.iter().enumerate() {
                    let writable = l.writable;
                    out.push(
                        view()
                            .py_1()
                            .gap_1()
                            .child(body(l.path.display().to_string()).truncate())
                            .child(
                                row()
                                    .child(small(
                                        if writable {
                                            "Editing allowed".into()
                                        } else {
                                            "Read-only · click to allow editing".into()
                                        },
                                        format!("lib-{i}-writable"),
                                        move || {
                                            draft.with(|s| {
                                                s.libraries[i].writable = !s.libraries[i].writable
                                            });
                                            shape.update(|n| *n += 1);
                                        },
                                    ))
                                    .child(small_tip(
                                        "Remove".into(),
                                        format!("lib-{i}-remove"),
                                        "Stops using this library after you save. Nothing on disk is deleted.",
                                        move || {
                                            draft.with(|s| {
                                                s.libraries.remove(i);
                                            });
                                            shape.update(|n| *n += 1);
                                        },
                                    )),
                            )
                            .into_element(),
                    );
                }
                out.push(
                    row()
                        .child(btn("Add Library…", move || {
                            pick_folder(ui, "Choose a skill library folder", move |p| {
                                draft.with(|s| {
                                    s.libraries.push(LibrarySetting {
                                        path: p,
                                        writable: false,
                                    })
                                });
                                shape.update(|n| *n += 1);
                            })
                        }))
                        .into_element(),
                );
                out
            });

            vec![
                view()
                    .p_4()
                    .gap_3()
                    .child(title("Settings"))
                    .child(lists)
                    .child(
                        view()
                            .gap_1()
                            .child(heading(
                                "GATEWAY ENV FILE (env: references are checked here, by name only)",
                            ))
                            .child(opt_input(
                                env_file,
                                "~/.config/agesk-gateway/env",
                                "settings-env-file",
                            )),
                    )
                    .child(
                        view()
                            .gap_1()
                            .child(heading("BACKUPS KEPT PER FILE"))
                            .child(opt_input(keep, "20", "settings-keep")),
                    )
                    .child(
                        view()
                            .gap_1()
                            .child(heading(
                                if cfg!(target_os = "macos") {
                                    "EXTERNAL EDITOR (app name, empty = system default)"
                                } else {
                                    "EXTERNAL EDITOR (command, empty = system default)"
                                },
                            ))
                            .child(opt_input(editor_app, crate::platform::EDITOR_PLACEHOLDER, "settings-editor")),
                    )
                    .child(row().child(primary_btn("Save Settings", move || {
                        let mut s = draft.get();
                        let keep_n: usize = match keep.get_untracked().trim().parse() {
                            Ok(n) if n > 0 => n,
                            _ => {
                                ui.error.set(Some(
                                    "Backups kept per file must be a number above 0".into(),
                                ));
                                return;
                            }
                        };
                        s.keep_versions = keep_n;
                        let env = env_file.get_untracked();
                        s.gateway_env_file =
                            (!env.trim().is_empty()).then(|| PathBuf::from(env.trim()));
                        let ed = editor_app.get_untracked();
                        s.external_editor = (!ed.trim().is_empty()).then(|| ed.trim().to_owned());
                        ui.call(
                            move |svc| svc.save_settings(s),
                            move |_| {
                                ui.tell("Settings saved; folders rescanned");
                                ui.start_watch();
                                ui.load_settings();
                                ui.load_agents();
                                ui.load_skills();
                            },
                        );
                    }))
                    .child(unsaved))
                    .into_element(),
            ]
        }))
}

/// The right pane: what the settings mean, and where agesk keeps its data.
pub fn settings_help(ui: Ui) -> impl IntoElement {
    let data_dir = ui.service().data_dir().display().to_string();
    view()
        .p_4()
        .gap_3()
        .child(title("About these settings"))
        .child(body(
            "Roots are the folders agesk scans: each root itself when it is a runtime's global folder (~/.claude, ~/.pi/agent), plus its direct subfolders. agesk writes only inside roots marked writable and inside its own data folder.",
        ))
        .child(body(
            "Start read-only. Make one project folder writable first; keep ~/.claude and ~/.pi/agent read-only until you trust the edits (agents there can still be adopted into the registry without writing in them).",
        ))
        .child(body(
            "Skill libraries default to ~/.agents/skills (the `skills` CLI). Skills listed in its .skill-lock.json are only ever linked, never edited or deleted.",
        ))
        .child(heading("DATA FOLDER"))
        .child(body(data_dir.clone()).test_id("data-dir"))
        .child(muted(
            "settings.toml · agents/ (registry manifests) · history/ (backups of every file agesk overwrote) · trash/ (skills and folders agesk removed)",
        ))
        .child(row().child(btn("Reveal Data Folder", move || {
            let p = PathBuf::from(&data_dir);
            spawn(async move {
                if let Err(e) = reveal_path(p).await {
                    ui.error.set(Some(e));
                }
            });
        })))
}
