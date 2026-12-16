//! The UI, headless (`nsh_testing`), on a `LocalService` over a copy of `fixtures/`.

use agesk_app::state::Svc;
use agesk_protocol::*;
use agesk_service::{AgeskService, LocalService, ServiceConfig};
use nsh_core::{Size, platform::Os, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::Headless;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

// --- harness -----------------------------------------------------------------

/// The service the test root provides. Tests take [`LOCK`] so they do not share it.
static SVC: Mutex<Option<Arc<dyn AgeskService>>> = Mutex::new(None);
static LOCK: Mutex<()> = Mutex::new(());

#[component]
fn TestRoot() -> impl IntoElement {
    let svc = SVC.lock().unwrap().clone().expect("service set");
    provide_context(Svc(svc));
    view().size_full().child(agesk_app::boot())
}

struct Fx {
    _tmp: tempfile::TempDir,
    base: PathBuf,
    svc: Arc<LocalService>,
    _guard: MutexGuard<'static, ()>,
}

fn copy(src: &Path, dst: &Path) {
    let meta = src.symlink_metadata().unwrap();
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(src).unwrap(), dst).unwrap();
    } else if meta.is_dir() {
        fs::create_dir_all(dst).unwrap();
        for e in fs::read_dir(src).unwrap() {
            let e = e.unwrap();
            copy(&e.path(), &dst.join(e.file_name()));
        }
    } else {
        fs::copy(src, dst).unwrap();
    }
}

impl Fx {
    fn new() -> Self {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap().join("fx");
        copy(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures"),
            &base,
        );
        let settings = Settings {
            roots: vec![
                RootSetting {
                    path: "~/.claude".into(),
                    runtime: None,
                    writable: false,
                },
                RootSetting {
                    path: "~/.pi/agent".into(),
                    runtime: None,
                    writable: false,
                },
                RootSetting {
                    path: base.join("projects"),
                    runtime: None,
                    writable: true,
                },
            ],
            libraries: vec![LibrarySetting {
                path: "~/.agents/skills".into(),
                writable: true,
            }],
            gateway_env_file: None,
            keep_versions: 5,
            external_editor: None,
        };
        let mut cfg = ServiceConfig::new(base.join("data"), base.join("home"));
        cfg.settings = Some(settings);
        let svc = Arc::new(LocalService::new(cfg).unwrap());
        *SVC.lock().unwrap() = Some(svc.clone());
        Fx {
            _tmp: tmp,
            base,
            svc,
            _guard: guard,
        }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.base.join(rel)
    }

    fn start(&self) -> Headless {
        let mut config = EngineConfig {
            viewport: Size::new(px(1240.0), px(800.0)),
            ..EngineConfig::new(nsh_testing::windowed_root::<TestRoot>())
        };
        config.environment.os = Os::MacOs;
        config.environment.file_requests = true;
        config.data_dir = Some(self.p("data"));
        let mut app = Headless::start(config).unwrap();
        app.first_render().unwrap();
        app
    }
}

// --- milestone 4: browsing -----------------------------------------------------

#[test]
fn browse_agents_tabs_and_redacted_config() {
    let fx = Fx::new();
    let mut app = fx.start();

    // The list groups agents by runtime and shows badges.
    app.wait_for("text:Research Agent").unwrap();
    assert!(app.shows("PI"));
    assert!(app.shows("CLAUDE CODE"));
    assert!(app.shows("not adopted"));
    assert!(app.shows("read-only"));
    assert!(app.shows("error"), "the broken manifest is flagged");

    // Search filters the list.
    app.type_text("id:search", "web").unwrap();
    app.wait_for_gone("text:Research Agent", std::time::Duration::from_secs(5))
        .unwrap();
    app.wait_for("text:webapp").unwrap();
    app.clear("id:search").unwrap();
    app.wait_for("text:Research Agent").unwrap();

    // Detail: persona text, then the other tabs.
    app.press("id:agent-research").unwrap();
    app.wait_for("text:AGENTS.md").unwrap();
    app.wait_for("text:ALSO LOADED (READ-ONLY)").unwrap();

    app.press("id:tab-skills").unwrap();
    app.wait_for("text:notes").unwrap();

    app.press("id:tab-files").unwrap();
    app.wait_for("text:secret · name only").unwrap();

    app.press("id:tab-channels").unwrap();
    app.wait_for("text:telegram · disabled").unwrap();

    // Reveal in Finder asks the platform for the agent's folder.
    app.press("text:Reveal in Finder").unwrap();
    app.wait_until("reveal request", std::time::Duration::from_secs(5), |s| {
        s.file_requests()
            .iter()
            .any(|r| format!("{r:?}").contains("projects/research"))
    })
    .unwrap();

    // The global Claude folder's settings.json is shown redacted.
    app.press("id:agent-claude-code-global").unwrap();
    app.wait_for("text:Adopt…").unwrap();
    app.press("id:tab-config").unwrap();
    app.wait_for("text:settings.json").unwrap();
    app.press("text:settings.json").unwrap();
    app.wait_for("id:config-view").unwrap();
    app.wait_until("redaction note", std::time::Duration::from_secs(5), |s| {
        s.shows("Redacted: env") || s.texts().iter().any(|t| t.starts_with("Redacted:"))
    })
    .unwrap();
    assert!(!app.shows("DUMMY_NOT_A_SECRET"));

    // Skill Library section.
    app.press("id:nav-skill-library").unwrap();
    app.wait_for("text:pdf-tools").unwrap();
    drop(app);
    let _ = &fx.svc;
}
