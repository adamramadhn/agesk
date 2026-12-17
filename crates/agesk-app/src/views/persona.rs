//! The Persona tab: the agent's persona files in an editor, and the read-only layers.

use super::widgets::*;
use crate::state::{ConflictState, Editing, Ui};
use agesk_protocol::*;
use nsh_base::{alert_dialog, button, editor, theme};
use nsh_core::prelude::*;

fn file_chip(ui: Ui, agent: AgentId, f: PersonaFileRef, layer: bool) -> impl IntoElement {
    let id = f.id.clone();
    let id2 = f.id.clone();
    let label = if layer {
        // `<parent folder>/<file>`: enough to tell layers apart.
        let parent = f
            .path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = f
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        format!("{parent}/{name}")
    } else if f.exists {
        f.id.to_string()
    } else {
        format!("{} (new)", f.id)
    };
    let editable = f.editable;
    button()
        .test_id(&format!("persona-{}", f.id))
        .px_3()
        .py_1()
        .rounded(px(6.0))
        .bg(move || {
            if ui
                .editing
                .with(|e| e.as_ref().is_some_and(|e| e.doc.file == id2))
            {
                theme().accent
            } else {
                theme().secondary
            }
        })
        .child(body(label))
        .on_press(move || {
            let (a, f) = (agent.clone(), id.clone());
            ui.guard(move || ui.open_persona(a, f, editable))
        })
}

pub fn persona_tab(ui: Ui) -> impl IntoElement {
    let history_open = computed(move || ui.history.with(|h| h.is_some()));
    view()
        .flex_1()
        .child(dynamic(move || {
            let Some(d) = ui.detail.get() else {
                return vec![];
            };
            let agent = d.summary.id.clone();
            let a2 = agent.clone();
            let mut col = view().px_4().py_2().gap_2().child(
                row().flex_wrap().child(heading("PERSONA FILES")).children(
                    d.persona_files
                        .into_iter()
                        .map(move |f| file_chip(ui, agent.clone(), f, false)),
                ),
            );
            if !d.persona_layers.is_empty() {
                col = col.child(
                    row()
                        .flex_wrap()
                        .tooltip(tip(
                            "The runtime reads these too, before this agent's own files: the global persona and those of parent folders. Edit them where they live.",
                        ))
                        .child(heading("ALSO LOADED (READ-ONLY)"))
                        .children(
                            d.persona_layers
                                .into_iter()
                                .map(move |f| file_chip(ui, a2.clone(), f, true)),
                        ),
                );
            }
            vec![col.into_element()]
        }))
        .child(toolbar(ui))
        .child(view().flex_1().child(dynamic(move || {
            // Re-made when a file is loaded or the history panel opens or closes; typing
            // only updates the draft.
            let _ = ui.loaded.get();
            if history_open.get() {
                return vec![history_panel(ui).into_element()];
            }
            let Some(e) = ui.editing.get_untracked() else {
                return vec![empty("No persona file", "Choose a file above.").into_element()];
            };
            vec![
                editor()
                    .test_id("persona-editor")
                    .accessibility_label("Persona")
                    .language(Some(SharedString::from("markdown")))
                    .read_only(!e.editable)
                    .soft_wrap(true)
                    // The draft: the file's text, or a backup loaded from History.
                    .default_value(ui.draft.get_untracked())
                    .on_change(move |t: &SharedString| ui.draft.set(t.to_string()))
                    .flex_1()
                    .into_element(),
            ]
        })))
}

/// Path, state (read-only, new, unsaved), Save and Revert.
fn toolbar(ui: Ui) -> impl IntoElement {
    row()
        .px_4()
        .pb_2()
        .child(
            muted(move || {
                ui.editing
                    .with(|e| e.as_ref().map(|e| e.doc.path.display().to_string()))
                    .unwrap_or_default()
            })
            .flex_1()
            .truncate(),
        )
        .child(dynamic(move || {
            let Some((editable, new)) = ui
                .editing
                .with(|e| e.as_ref().map(|e| (e.editable, e.doc.rev.is_absent())))
            else {
                return vec![];
            };
            let mut out = Vec::new();
            if !editable {
                out.push(
                    badge_tip(
                        "read-only",
                        Tone::Neutral,
                        "This file is shown, not edited: its folder is in a read-only root, or it is a layer loaded from another folder.",
                    )
                    .into_element(),
                );
            } else if new {
                out.push(
                    badge_tip(
                        "new file",
                        Tone::Neutral,
                        "The runtime would read this file, but it does not exist yet. Saving creates it.",
                    )
                    .into_element(),
                );
            }
            if ui.dirty() {
                out.push(
                    badge("unsaved", Tone::Warn)
                        .test_id("persona-dirty")
                        .into_element(),
                );
            }
            out
        }))
        .child(btn_if(
            "History",
            move || ui.editing.with(|e| e.as_ref().is_some_and(|e| e.editable)),
            move || {
                if ui.history.with_untracked(|h| h.is_some()) {
                    ui.history.set(None);
                } else {
                    ui.open_history();
                }
            },
        ))
        .child(btn_if("Revert", move || ui.dirty(), move || revert(ui)))
        .child(btn_if("Save  ⌘S", move || ui.dirty(), move || save(ui)))
}

/// Reloads the open file, dropping the draft.
pub fn revert(ui: Ui) {
    if let Some(e) = ui.editing.get_untracked() {
        ui.open_persona(e.agent, e.doc.file, e.editable);
    }
}

/// Saves the open persona file (⌘S). On a conflict, asks what to do.
pub fn save(ui: Ui) {
    let Some(e) = ui.editing.get_untracked() else {
        return;
    };
    if !e.editable || !ui.dirty() {
        return;
    }
    let text = ui.draft.get_untracked();
    write(ui, e, text, None);
}

/// Writes `text` over the file expected at `rev` (the loaded one when `None`).
fn write(ui: Ui, e: Editing, text: String, rev: Option<Rev>) {
    let (agent, file) = (e.agent.clone(), e.doc.file.clone());
    let expected = rev.unwrap_or_else(|| e.doc.rev.clone());
    let t2 = text.clone();
    ui.call_with(
        move |s| s.save_persona(&agent, &file, &t2, expected),
        move |r| match r {
            Ok(rev) => {
                ui.editing.update(|cur| {
                    if let Some(cur) = cur
                        && cur.doc.file == e.doc.file
                        && cur.agent == e.agent
                    {
                        cur.doc.text = text.clone();
                        cur.doc.rev = rev.clone();
                    }
                });
                ui.conflict.set(None);
                ui.tell(format!(
                    "Saved {} (backup kept in agesk's history)",
                    e.doc.path.display()
                ));
                ui.load_detail(e.agent.clone());
            }
            Err(AgeskError::Conflict { current_rev, path }) => {
                ui.conflict.set(Some(ConflictState {
                    path: path.display().to_string(),
                    current_rev: current_rev.clone(),
                }));
                ask_conflict(ui, e, text, current_rev);
            }
            Err(err) => ui.fail(&err),
        },
    );
}

fn ask_conflict(ui: Ui, e: Editing, text: String, current: Rev) {
    let shown = alert_dialog()
        .title("The file changed on disk")
        .description(format!(
            "{} was changed by something else since it was opened. Reload it (your edits are lost), overwrite it with your version, or save your version as a copy next to it.",
            e.doc.path.display()
        ))
        .cancel("cancel", "Cancel")
        .action("reload", "Reload")
        .action("copy", "Save as Copy")
        .destructive("overwrite", "Overwrite")
        .show();
    spawn(async move {
        let action = shown.await.ok().and_then(|r| r.action);
        match action.as_deref() {
            Some("reload") => {
                ui.conflict.set(None);
                ui.open_persona(e.agent, e.doc.file, e.editable);
            }
            Some("overwrite") => write(ui, e, text, Some(current)),
            Some("copy") => {
                let (agent, file) = (e.agent.clone(), e.doc.file.clone());
                ui.call(
                    move |s| s.save_persona_copy(&agent, &file, &text),
                    move |path| {
                        ui.tell(format!("Saved your version as {}", path.display()));
                        ui.conflict.set(None);
                        ui.open_persona(e.agent.clone(), e.doc.file, e.editable);
                        ui.load_detail(e.agent);
                    },
                );
            }
            _ => {}
        }
    });
}

// --- history ---------------------------------------------------------------------

/// `2026-12-17 06:31 UTC · 5 min ago` for a backup time.
fn when(saved_at_ms: u64) -> String {
    let secs = (saved_at_ms / 1000) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let stamp = format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(secs);
    let ago = (now - secs).max(0);
    let rel = match ago {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", ago / 60),
        3600..86_400 => format!("{} h ago", ago / 3600),
        _ => format!("{} days ago", ago / 86_400),
    };
    format!("{stamp} · {rel}")
}

#[derive(Clone, Debug, PartialEq)]
enum DiffLine {
    Same(String),
    /// Only in the current text: restoring the backup removes it.
    Removed(String),
    /// Only in the backup: restoring it brings it back.
    Added(String),
    /// A run of unchanged lines left out.
    Skipped(usize),
}

/// Larger inputs are not diffed (the table is `old × new` cells).
const MAX_DIFF_CELLS: usize = 4_000_000;
/// Unchanged lines kept around each change.
const CONTEXT: usize = 3;

/// A line diff from `current` to `backup` (LCS), with long unchanged runs folded.
/// `None` when the texts are too large to diff.
fn diff(current: &str, backup: &str) -> Option<Vec<DiffLine>> {
    let a: Vec<&str> = current.lines().collect();
    let b: Vec<&str> = backup.lines().collect();
    if (a.len() + 1).saturating_mul(b.len() + 1) > MAX_DIFF_CELLS {
        return None;
    }
    // lcs[i][j]: LCS length of a[i..] and b[j..], flattened.
    let w = b.len() + 1;
    let mut lcs = vec![0u32; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i * w + j] = if a[i] == b[j] {
                lcs[(i + 1) * w + j + 1] + 1
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            };
        }
    }
    let mut full = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            full.push(DiffLine::Same(a[i].to_owned()));
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] {
            full.push(DiffLine::Removed(a[i].to_owned()));
            i += 1;
        } else {
            full.push(DiffLine::Added(b[j].to_owned()));
            j += 1;
        }
    }
    full.extend(a[i..].iter().map(|l| DiffLine::Removed((*l).to_owned())));
    full.extend(b[j..].iter().map(|l| DiffLine::Added((*l).to_owned())));

    // Keep CONTEXT unchanged lines around each change; fold the rest.
    let changed: Vec<bool> = full
        .iter()
        .map(|l| !matches!(l, DiffLine::Same(_)))
        .collect();
    let near = |k: usize| {
        let lo = k.saturating_sub(CONTEXT);
        let hi = (k + CONTEXT + 1).min(changed.len());
        changed[lo..hi].iter().any(|c| *c)
    };
    let mut out = Vec::new();
    let mut skipped = 0;
    for (k, line) in full.into_iter().enumerate() {
        if matches!(line, DiffLine::Same(_)) && !near(k) {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            out.push(DiffLine::Skipped(skipped));
            skipped = 0;
        }
        out.push(line);
    }
    if skipped > 0 {
        out.push(DiffLine::Skipped(skipped));
    }
    Some(out)
}

fn diff_row(line: DiffLine) -> AnyElement {
    let (mark, content, tone) = match line {
        DiffLine::Same(t) => (" ", t, 0),
        DiffLine::Removed(t) => ("−", t, 1),
        DiffLine::Added(t) => ("+", t, 2),
        DiffLine::Skipped(n) => {
            return muted(format!("… {n} unchanged line(s)"))
                .px_2()
                .py_1()
                .into_element();
        }
    };
    let color = move || match tone {
        1 => theme().destructive,
        2 => theme().primary,
        _ => theme().foreground,
    };
    row()
        .px_2()
        .gap_2()
        .items_start()
        .child(text(mark).text_size(px(12.0)).text_color(color))
        .child(
            text(if content.is_empty() {
                " ".to_owned()
            } else {
                content
            })
            .text_size(px(12.0))
            .text_color(color)
            .flex_1(),
        )
        .into_element()
}

/// The backups of the open persona file: a list on the left, the selected backup as a
/// diff against the editor's text on the right.
fn history_panel(ui: Ui) -> impl IntoElement {
    let list = scroll()
        .w(px(260.0))
        .flex_shrink_0()
        .border_r_1()
        .border_color(move || theme().border)
        .child(dynamic(move || {
            let Some(h) = ui.history.get() else {
                return vec![];
            };
            if h.versions.is_empty() {
                return vec![
                    muted("No earlier versions yet. Each time agesk saves this file, the text it replaces is kept here.")
                        .p_3()
                        .into_element(),
                ];
            }
            let picked = h.selected.as_ref().map(|(i, _)| *i);
            h.versions
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    let label = when(v.saved_at_ms);
                    button()
                        .test_id(&format!("version-{i}"))
                        .px_3()
                        .py_2()
                        .bg(move || {
                            if picked == Some(i) {
                                theme().accent
                            } else {
                                theme().background
                            }
                        })
                        .child(body(label))
                        .on_press(move || ui.pick_version(i))
                        .into_element()
                })
                .collect()
        }));
    let detail = view().flex_1().child(dynamic(move || {
        let Some((_, text)) = ui
            .history
            .with(|h| h.as_ref().and_then(|h| h.selected.clone()))
        else {
            return vec![
                empty(
                    "Choose a version",
                    "Nothing changes on disk until you load a version and save it.",
                )
                .into_element(),
            ];
        };
        let draft = ui.draft.get_untracked();
        let body_el = match diff(&draft, &text) {
            Some(lines) if lines.is_empty() => {
                muted("This version is the same as the text in the editor.")
                    .p_3()
                    .into_element()
            }
            Some(lines) => view()
                .py_2()
                .children(lines.into_iter().map(diff_row))
                .into_element(),
            None => muted("Too large to compare; loading it into the editor shows its text.")
                .p_3()
                .into_element(),
        };
        let t2 = text.clone();
        vec![
            row()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(move || theme().border)
                .child(
                    muted(
                        "Lines with − go away and lines with + come back if you load this version.",
                    )
                    .flex_1(),
                )
                .child(primary_btn("Load into Editor", move || {
                    ui.load_version_into_editor(t2.clone())
                }))
                .into_element(),
            scroll().flex_1().child(body_el).into_element(),
        ]
    }));
    view()
        .flex_1()
        .child(
            row()
                .px_4()
                .py_1()
                .child(
                    view()
                        .flex_1()
                        .child(heading("HISTORY"))
                        .child(muted(
                            "Earlier versions of this file, newest first. Pick one to compare it with the editor.",
                        )),
                )
                .child(btn("Close", move || ui.history.set(None))),
        )
        .child(view().flex_1().flex_row().child(list).child(detail))
}
