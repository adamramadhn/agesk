//! agesk UI: the root component that `nsh run`, `nsh package` and `cargo run` mount.
//!
//! The UI never touches the disk itself: every read and write goes through
//! [`AgeskService`] (a `LocalService` on nsh's `data_dir()` in the app, one on a temp
//! folder in tests), provided as a context value ([`state::Svc`]). The only exceptions
//! are nsh's file manager calls (`reveal_path`, `open_path`) on paths the service
//! returned, and [`platform`]'s terminal and editor launches.

pub mod platform;
pub mod state;
pub mod views;

use agesk_service::{AgeskService, LocalService, ServiceConfig};
use nsh_base::{h_resizable, resizable_panel, theme};
use nsh_core::desktop::MenuRole;
use nsh_core::element::desktop::window as app_window;
use nsh_core::element::desktop::{MenuItem, set_application_menu};
use nsh_core::prelude::*;
use state::{Section, Svc, Ui};
use std::path::PathBuf;
use std::sync::Arc;
use views::widgets::*;

/// The crate's exports for a TSX entry (unused: agesk is Rust only).
#[native_module("agesk/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// The app: one window.
#[component]
pub fn App() -> impl IntoElement {
    app_window()
        .id("main")
        .title("agesk")
        // Keep in step with nsh.json's "window": the runner opens the window by that,
        // before this component runs.
        .default_size(size(px(1240.0), px(800.0)))
        .restore_bounds(true)
        .content(boot)
}

/// Starts the service off the engine thread, then shows the shell. A service provided as
/// context (tests) is used as is.
pub fn boot() -> AnyElement {
    if let Some(Svc(svc)) = use_context::<Svc>() {
        return shell(svc);
    }
    let Some(data_dir) = data_dir() else {
        return empty(
            "No data folder",
            "agesk needs nsh's data_dir() to keep its settings.",
        )
        .into_element();
    };
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let slot: Stored<Option<Arc<dyn AgeskService>>> = stored(None);
    let ready = signal(false);
    let failed: Signal<Option<String>> = signal(None);
    spawn(async move {
        let r = blocking(move || LocalService::new(ServiceConfig::new(data_dir, home))).await;
        match r {
            Ok(Ok(svc)) => {
                slot.with(|s| *s = Some(Arc::new(svc) as Arc<dyn AgeskService>));
                ready.set(true);
            }
            Ok(Err(e)) => failed.set(Some(state::describe(&e))),
            Err(e) => failed.set(Some(e.to_string())),
        }
    });
    dynamic(move || {
        if let Some(e) = failed.get() {
            return empty("agesk could not start", &e).into_element();
        }
        if !ready.get() {
            return empty("Loading…", "Scanning agent folders.").into_element();
        }
        shell_with(slot.get().expect("ready"), true)
    })
}

/// The three panes, the status bar and the application menu.
pub fn shell(svc: Arc<dyn AgeskService>) -> AnyElement {
    shell_with(svc, false)
}

/// [`shell`], optionally watching the agent folders for outside changes (the app does,
/// headless tests do not).
fn shell_with(svc: Arc<dyn AgeskService>, watch: bool) -> AnyElement {
    let ui = Ui::new(svc);
    install_menu(ui);
    if watch {
        ui.start_watch();
    }
    ui.load_agents();
    ui.load_skills();
    ui.load_settings();

    view()
        .size_full()
        .bg(move || theme().background)
        .text_color(move || theme().foreground)
        .child(
            h_resizable()
                .flex_1()
                .handle_class("w-px bg-border")
                .child(
                    resizable_panel()
                        .size(px(190.0))
                        .size_range(px(150.0)..px(300.0))
                        .child(sidebar(ui)),
                )
                .child(
                    resizable_panel()
                        .size(px(300.0))
                        .size_range(px(220.0)..px(520.0))
                        .child(dynamic(move || match ui.section.get() {
                            Section::Agents => views::agents::agent_list(ui).into_element(),
                            Section::Skills => views::skills::library(ui).into_element(),
                            Section::Settings => views::settings::settings_view(ui).into_element(),
                        })),
                )
                .child(resizable_panel().child(dynamic(move || {
                    if ui.modal.with(|m| m.is_some()) {
                        return views::forms::form_pane(ui).into_element();
                    }
                    match ui.section.get() {
                        Section::Agents => views::agents::agent_detail(ui).into_element(),
                        Section::Skills => views::skills::skill_detail(ui).into_element(),
                        Section::Settings => views::settings::settings_help(ui).into_element(),
                    }
                }))),
        )
        .child(status_bar(ui))
        .into_element()
}

fn install_menu(ui: Ui) {
    set_application_menu(vec![
        MenuItem::submenu(
            "agesk",
            [
                MenuItem::role(MenuRole::About),
                MenuItem::separator(),
                MenuItem::role(MenuRole::Hide),
                MenuItem::role(MenuRole::HideOthers),
                MenuItem::role(MenuRole::ShowAll),
                MenuItem::separator(),
                MenuItem::role(MenuRole::Quit),
            ],
        ),
        MenuItem::submenu(
            "File",
            [
                MenuItem::new("New Agent…")
                    .shortcut("mod+n")
                    .on_select(move || {
                        ui.section.set(Section::Agents);
                        ui.modal.set(Some(state::Modal::NewAgent));
                    }),
                MenuItem::new("Save").shortcut("mod+s").on_select(move || {
                    views::persona::save(ui);
                }),
                MenuItem::separator(),
                MenuItem::new("Rescan")
                    .shortcut("mod+r")
                    .on_select(move || ui.rescan()),
            ],
        ),
        MenuItem::submenu(
            "Edit",
            [
                MenuItem::role(MenuRole::Undo),
                MenuItem::role(MenuRole::Redo),
                MenuItem::separator(),
                MenuItem::role(MenuRole::Cut),
                MenuItem::role(MenuRole::Copy),
                MenuItem::role(MenuRole::Paste),
                MenuItem::role(MenuRole::SelectAll),
                MenuItem::separator(),
                MenuItem::new("Find Agent")
                    .shortcut("mod+f")
                    .on_select(move || {
                        ui.section.set(Section::Agents);
                        ui.focus_search.update(|n| *n += 1);
                    }),
            ],
        ),
        MenuItem::submenu(
            "Window",
            [
                MenuItem::role(MenuRole::Minimize),
                MenuItem::role(MenuRole::Zoom),
                MenuItem::role(MenuRole::ToggleFullScreen),
            ],
        ),
    ]);
}

fn nav(ui: Ui, label: &'static str, section: Section) -> impl IntoElement {
    nsh_base::button()
        .test_id(&format!("nav-{}", label.to_lowercase().replace(' ', "-")))
        .px_3()
        .py_2()
        .rounded(px(6.0))
        .bg(move || {
            if ui.section.get() == section {
                theme().sidebar_accent
            } else {
                theme().sidebar
            }
        })
        .child(
            row()
                .child(
                    text(label)
                        .text_size(px(13.0))
                        .text_color(move || theme().sidebar_foreground),
                )
                .child(view().flex_1())
                .child(muted(move || match section {
                    Section::Agents => ui.agents.with(|a| a.len()).to_string(),
                    Section::Skills => ui.skills.with(|s| s.len()).to_string(),
                    Section::Settings => String::new(),
                })),
        )
        .on_press(move || ui.section.set(section))
}

fn sidebar(ui: Ui) -> impl IntoElement {
    view()
        .flex_1()
        .p_2()
        .gap_1()
        .bg(move || theme().sidebar)
        .child(view().px_3().py_2().child(title("agesk")))
        .child(nav(ui, "Agents", Section::Agents))
        .child(nav(ui, "Skill Library", Section::Skills))
        .child(nav(ui, "Settings", Section::Settings))
        .child(view().flex_1())
        .child(btn("Rescan  ⌘R", move || ui.rescan()))
}

fn status_bar(ui: Ui) -> impl IntoElement {
    row()
        .px_3()
        .py_1()
        .border_t_1()
        .border_color(move || theme().border)
        .bg(move || theme().sidebar)
        .child(muted(move || {
            if ui.busy.get() > 0 {
                "Working…".to_owned()
            } else {
                "Ready".to_owned()
            }
        }))
        .child(dynamic(move || {
            if let Some(e) = ui.error.get() {
                vec![
                    row()
                        .flex_1()
                        .child(badge("error", Tone::Error))
                        .child(
                            text(e)
                                .test_id("status-error")
                                .text_size(px(12.0))
                                .text_color(move || theme().foreground),
                        )
                        .child(btn("Dismiss", move || ui.error.set(None)))
                        .into_element(),
                ]
            } else if let Some(n) = ui.notice.get() {
                vec![muted(n).test_id("status-notice").into_element()]
            } else {
                vec![]
            }
        }))
}
