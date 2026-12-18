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
            gateway_env_file: Some(base.join("gateway.env")),
            keep_versions: 5,
            external_editor: None,
        };
        fs::write(
            base.join("gateway.env"),
            "TELEGRAM_BOT_TOKEN_RESEARCH=DUMMY_NOT_A_SECRET\n",
        )
        .unwrap();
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
    app.wait_for("text:Telegram").unwrap();
    app.wait_for("text:agesk-chat app").unwrap();

    // Reveal in Finder (Show in Folder off macOS) asks the platform for the agent's folder.
    let reveal = agesk_app::views::widgets::btn_id(agesk_app::platform::REVEAL_LABEL);
    app.press(&format!("id:{reveal}")).unwrap();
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

// --- milestone 5: editing a persona ---------------------------------------------

/// Opens the Skills tab's library dropdown and waits for `row` in it. The tab is rebuilt
/// after each attach (once for the agent, once for the skill list), which closes a
/// dropdown opened in between, so press again until the row shows.
fn open_attach(app: &mut Headless, row: &str) {
    for _ in 0..20 {
        app.wait_for("id:attach-trigger").unwrap();
        app.press("id:attach-trigger").unwrap();
        if app
            .wait_for_within(row, std::time::Duration::from_millis(500))
            .is_ok()
        {
            return;
        }
    }
    panic!("{row} never showed in the library dropdown");
}

fn wait_notice(app: &mut Headless, prefix: &'static str) {
    app.wait_until(prefix, std::time::Duration::from_secs(5), move |s| {
        s.texts().iter().any(|t| t.starts_with(prefix))
    })
    .unwrap_or_else(|e| panic!("{e}"));
}

fn wait_file(app: &mut Headless, path: &Path, what: &str, ok: impl Fn(&str) -> bool) {
    for _ in 0..200 {
        if fs::read_to_string(path).is_ok_and(|t| ok(&t)) {
            return;
        }
        let _ = app.idle(std::time::Duration::from_millis(20));
    }
    panic!("{what}: {:?}", fs::read_to_string(path));
}

fn wait_dialog(app: &mut Headless) {
    for _ in 0..100 {
        if app.pending_dialog().is_some() {
            return;
        }
        let _ = app.idle(std::time::Duration::from_millis(20));
    }
    panic!("no dialog");
}

#[test]
fn edit_save_backup_and_conflicts() {
    let fx = Fx::new();
    let file = fx.p("projects/research/AGENTS.md");
    let original = fs::read_to_string(&file).unwrap();
    let mut app = fx.start();
    app.answer_dialogs_myself();

    app.wait_for("id:agent-research").unwrap();
    app.press("id:agent-research").unwrap();
    app.wait_for("id:persona-editor").unwrap();
    assert!(!app.shows("unsaved"));

    // Edit, then save: the file changes and the old text is backed up.
    app.type_text("id:persona-editor", "Edited. ").unwrap();
    app.wait_for("id:persona-dirty").unwrap();
    app.press("id:btn-save").unwrap();
    wait_notice(&mut app, "Saved ");
    let saved = fs::read_to_string(&file).unwrap();
    assert!(saved.contains("Edited. "), "{saved:?}");
    assert_ne!(saved, original);
    app.wait_for_gone("id:persona-dirty", std::time::Duration::from_secs(5))
        .unwrap();
    let id = AgentId::new("research").unwrap();
    let pf = PersonaFileId::new("AGENTS.md");
    let versions = fx.svc.persona_versions(&id, &pf).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(fs::read_to_string(&versions[0].path).unwrap(), original);

    // Someone else writes the file: the next save is a conflict, and Overwrite wins.
    fs::write(&file, "changed elsewhere\n").unwrap();
    app.type_text("id:persona-editor", "Again. ").unwrap();
    if let Err(e) = app.wait_for("id:persona-dirty") {
        panic!("{}", e.rsplit("Config").next().unwrap_or(&e));
    }
    app.press("id:btn-save").unwrap();
    wait_dialog(&mut app);
    let title = format!("{:?}", app.pending_dialog().unwrap());
    assert!(title.contains("changed on disk"), "{title}");
    app.answer_dialog(nsh_testing::DialogAnswer::Press("Overwrite".into()))
        .unwrap();
    wait_file(&mut app, &file, "overwritten", |t| t.contains("Again. "));
    let now = fs::read_to_string(&file).unwrap();
    assert!(
        now.contains("Again. ") && now.contains("Edited. "),
        "{now:?}"
    );
    let versions = fx.svc.persona_versions(&id, &pf).unwrap();
    assert!(
        versions
            .iter()
            .any(|v| fs::read_to_string(&v.path).unwrap() == "changed elsewhere\n"),
        "the other writer's text is kept in history"
    );

    // Another conflict, this time saved as a copy: the file keeps the other text.
    fs::write(&file, "third writer\n").unwrap();
    app.type_text("id:persona-editor", "Mine. ").unwrap();
    app.wait_for("id:persona-dirty").unwrap();
    app.press("id:btn-save").unwrap();
    wait_dialog(&mut app);
    app.answer_dialog(nsh_testing::DialogAnswer::Press("Save as Copy".into()))
        .unwrap();
    let copy_path = fx.p("projects/research/AGENTS.copy.md");
    wait_file(&mut app, &copy_path, "copy saved", |t| t.contains("Mine. "));
    wait_notice(&mut app, "Saved your version as ");
    assert_eq!(fs::read_to_string(&file).unwrap(), "third writer\n");
    let copy = fs::read_to_string(fx.p("projects/research/AGENTS.copy.md")).unwrap();
    assert!(copy.contains("Mine. "), "{copy:?}");
}

#[test]
fn read_only_personas_cannot_be_saved() {
    let fx = Fx::new();
    let file = fx.p("home/.claude/CLAUDE.md");
    let before = fs::read_to_string(&file).unwrap();
    let mut app = fx.start();
    app.wait_for("id:agent-claude-code-global").unwrap();
    app.press("id:agent-claude-code-global").unwrap();
    app.wait_for("id:persona-editor").unwrap();
    app.wait_for("text:read-only").unwrap();
    let _ = app.type_text("id:persona-editor", "nope ");
    let _ = app.press("id:btn-save");
    app.settle();
    assert_eq!(fs::read_to_string(&file).unwrap(), before);
    assert!(!app.shows("unsaved"));
}

// --- milestone 6: the skill library ---------------------------------------------

#[test]
fn skill_library_end_to_end() {
    let fx = Fx::new();
    let mut app = fx.start();
    app.answer_dialogs_myself();
    let secs = std::time::Duration::from_secs(5);

    // Library: managed, duplicate and invalid skills are labelled.
    app.wait_for("id:nav-skill-library").unwrap();
    app.press("id:nav-skill-library").unwrap();
    app.wait_for("id:skill-pdf-tools").unwrap();
    assert!(app.shows("managed by skills CLI"));
    assert!(app.shows("used by 1"));

    // A managed skill is read-only and cannot be deleted.
    app.press("id:skill-pdf-tools").unwrap();
    app.wait_for("id:skill-editor").unwrap();
    app.wait_for("text:read-only").unwrap();
    assert!(
        app.wait_for_within("id:btn-delete", std::time::Duration::from_millis(300))
            .is_err()
    );

    // Create from the template, then edit and save.
    app.press("id:btn-new-skill").unwrap();
    app.wait_for("id:new-skill-name").unwrap();
    app.type_text("id:new-skill-name", "summarize").unwrap();
    app.type_text(
        "id:new-skill-description",
        "Summarize long text. Use when asked for a summary.",
    )
    .unwrap();
    app.press("id:btn-create-skill").unwrap();
    let md = fx.p("home/.agents/skills/summarize/SKILL.md");
    wait_file(&mut app, &md, "created", |t| t.contains("name: summarize"));
    app.wait_for_gone("text:Create Skill", secs).unwrap();
    app.wait_for("id:skill-editor").unwrap();
    app.wait_for_gone("text:read-only", secs).unwrap();
    app.type_text("id:skill-editor", "Edited skill. ").unwrap();
    app.wait_for("id:skill-dirty").unwrap();
    app.press("id:btn-save-skill").unwrap();
    wait_file(&mut app, &md, "saved", |t| t.contains("Edited skill. "));
    // The text went in before `---`, so validation now reports the missing frontmatter.
    assert!(
        fx.svc
            .validate_skill(&SkillId::new("summarize").unwrap())
            .unwrap()
            .iter()
            .any(|i| i.code == issue_code::SKILL_NO_FRONTMATTER)
    );
    app.wait_for("text:1 error").unwrap();

    // Attach to an agent by link and by copy.
    app.press("id:nav-agents").unwrap();
    app.wait_for("id:agent-plain").unwrap();
    app.press("id:agent-plain").unwrap();
    app.wait_for("id:tab-skills").unwrap();
    app.press("id:tab-skills").unwrap();
    open_attach(&mut app, "id:btn-link-summarize");
    app.press("id:btn-link-summarize").unwrap();
    let link = fx.p("projects/plain/skills/summarize");
    for _ in 0..200 {
        if link.symlink_metadata().is_ok() {
            break;
        }
        let _ = app.idle(std::time::Duration::from_millis(20));
    }
    let target = fs::read_link(&link).unwrap();
    assert!(target.is_relative(), "{target:?}");
    open_attach(&mut app, "id:btn-copy-notes");
    app.press("id:btn-copy-notes").unwrap();
    let copied = fx.p("projects/plain/skills/notes/SKILL.md");
    wait_file(&mut app, &copied, "copied", |_| true);
    app.wait_for("text:copied").unwrap();

    // Drift: the library copy changes, a rescan shows it.
    fs::write(
        fx.p("home/.agents/skills/notes/helper.txt"),
        "changed in the library\n",
    )
    .unwrap();
    app.press("id:btn-rescan").unwrap();
    app.wait_for("text:copied · drifted from library").unwrap();

    // Detach the link: only the link goes.
    app.press("id:btn-detach-summarize").unwrap();
    for _ in 0..200 {
        if link.symlink_metadata().is_err() {
            break;
        }
        let _ = app.idle(std::time::Duration::from_millis(20));
    }
    assert!(link.symlink_metadata().is_err());
    assert!(md.is_file());

    // Delete the new skill from the library, after the warning.
    app.press("id:nav-skill-library").unwrap();
    app.wait_for("id:skill-summarize").unwrap();
    app.press("id:skill-summarize").unwrap();
    app.wait_for("id:btn-delete").unwrap();
    app.press("id:btn-delete").unwrap();
    wait_dialog(&mut app);
    let dialog = format!("{:?}", app.pending_dialog().unwrap());
    assert!(dialog.contains("outside agesk"), "{dialog}");
    app.answer_dialog(nsh_testing::DialogAnswer::Press("Delete".into()))
        .unwrap();
    app.wait_for_gone("id:skill-summarize", secs).unwrap();
    assert!(!md.exists());
    assert!(fs::read_dir(fx.p("data/trash")).unwrap().count() >= 1);
}

// --- milestone 7: channels, wizard, adopt, settings --------------------------------

fn wait_path(app: &mut Headless, path: &Path) {
    for _ in 0..200 {
        if path.symlink_metadata().is_ok() {
            return;
        }
        let _ = app.idle(std::time::Duration::from_millis(20));
    }
    panic!("{} never appeared", path.display());
}

#[test]
fn channels_form_keeps_comments_and_refuses_raw_tokens() {
    let fx = Fx::new();
    let manifest = fx.p("projects/research/agent.toml");
    let before = fs::read_to_string(&manifest).unwrap();
    let mut app = fx.start();
    let secs = std::time::Duration::from_secs(5);

    app.wait_for("id:agent-research").unwrap();
    app.press("id:agent-research").unwrap();
    app.wait_for("text:Research Agent").unwrap();
    app.wait_for("id:tab-channels").unwrap();
    app.press("id:tab-channels").unwrap();
    app.wait_for("id:ch-0-token").unwrap();
    app.wait_until("token status", secs, |s| {
        s.texts()
            .contains(&"env:TELEGRAM_BOT_TOKEN_RESEARCH: present in the gateway env file")
    })
    .unwrap();

    // A pasted token is refused on the spot and never saved.
    app.clear("id:ch-0-token").unwrap();
    app.type_text("id:ch-0-token", "123456:ABC-raw-token")
        .unwrap();
    app.wait_until("refusal", secs, |s| {
        s.texts()
            .iter()
            .any(|t| t.starts_with("expected a reference"))
    })
    .unwrap();
    assert!(!app.shows("123456:ABC-raw-token: present in the gateway env file"));
    app.press("id:btn-save-channels").unwrap();
    app.wait_for("id:status-error").unwrap();
    assert_eq!(fs::read_to_string(&manifest).unwrap(), before);

    // A reference, an extra user id and enabled: saved, comments and unknown keys kept.
    app.clear("id:ch-0-token").unwrap();
    app.type_text("id:ch-0-token", "env:TELEGRAM_BOT_TOKEN_RESEARCH")
        .unwrap();
    app.clear("id:ch-0-users").unwrap();
    app.type_text("id:ch-0-users", "123456789, 42").unwrap();
    app.press("id:ch-0-enabled").unwrap();
    app.press("id:btn-save-channels").unwrap();
    wait_file(&mut app, &manifest, "channels saved", |t| t.contains("42"));
    let text = fs::read_to_string(&manifest).unwrap();
    assert!(text.contains("# Research agent, edited by hand."), "{text}");
    assert!(
        text.contains("# Telegram bot for this agent only."),
        "{text}"
    );
    assert!(text.contains("color = \"teal\""), "{text}");
    assert!(!text.contains("ABC-raw-token"));
    let m = agesk_core_manifest(&text);
    match &m[0] {
        ChannelBinding::Telegram(t) => {
            assert!(t.enabled);
            assert_eq!(t.allowed_user_ids, vec![123456789, 42]);
        }
        other => panic!("{other:?}"),
    }

    // Adopt `plain` through the form, then try to reuse the same bot: refused.
    app.press("id:agent-plain").unwrap();
    app.wait_for("text:plain").unwrap();
    app.wait_for("id:btn-adopt").unwrap();
    app.press("id:btn-adopt").unwrap();
    app.wait_for("id:adopt-name").unwrap();
    app.press("id:btn-adopt-agent").unwrap();
    wait_path(&mut app, &fx.p("projects/plain/agent.toml"));
    app.wait_for_gone("id:adopt-name", secs).unwrap();
    app.wait_for("id:tab-channels").unwrap();
    app.press("id:tab-channels").unwrap();
    app.wait_for("id:btn-add-telegram").unwrap();
    app.press("id:btn-add-telegram").unwrap();
    app.wait_for("id:ch-0-token").unwrap();
    app.type_text("id:ch-0-token", "env:TELEGRAM_BOT_TOKEN_RESEARCH")
        .unwrap();
    app.press("id:ch-0-enabled").unwrap();
    app.press("id:btn-save-channels").unwrap();
    app.wait_until("shared token refused", secs, |s| {
        s.texts()
            .iter()
            .any(|t| t.contains("one bot serves one agent"))
    })
    .unwrap();
    let plain = fs::read_to_string(fx.p("projects/plain/agent.toml")).unwrap();
    assert!(!plain.contains("telegram"), "{plain}");
}

/// The channels of a manifest text, parsed the way agesk-core reads it.
fn agesk_core_manifest(text: &str) -> Vec<ChannelBinding> {
    #[derive(serde::Deserialize)]
    struct M {
        #[serde(default)]
        channels: Vec<ChannelBinding>,
    }
    toml::from_str::<M>(text).unwrap().channels
}

#[test]
fn wizard_creates_an_agent() {
    let fx = Fx::new();
    let mut app = fx.start();
    app.wait_for("id:btn-new-agent").unwrap();
    app.press("id:btn-new-agent").unwrap();
    app.wait_for("id:wizard-name").unwrap();
    app.type_text("id:wizard-name", "Writer Bot").unwrap();
    app.press("id:wizard-runtime-pi").unwrap();
    app.wait_for("id:wizard-template-assistant").unwrap();
    app.press("id:wizard-template-assistant").unwrap();
    app.press("id:wizard-skills-trigger").unwrap();
    app.wait_for("id:wizard-skill-pdf-tools").unwrap();
    app.press("id:wizard-skill-pdf-tools").unwrap();
    app.press("id:wizard-skills-done").unwrap();
    app.press("id:wizard-telegram").unwrap();
    app.type_text("id:wizard-token", "env:WRITER_TOKEN")
        .unwrap();
    app.press("id:btn-create-agent").unwrap();

    let dir = fx.p("projects/writer-bot");
    wait_path(&mut app, &dir.join("agent.toml"));
    let persona = fs::read_to_string(dir.join("AGENTS.md")).unwrap();
    assert!(persona.contains("You are Writer Bot"), "{persona}");
    assert!(
        dir.join(".pi/skills/pdf-tools")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let text = fs::read_to_string(dir.join("agent.toml")).unwrap();
    assert!(text.contains("runtime = \"pi\""), "{text}");
    let ch = agesk_core_manifest(&text);
    assert!(
        matches!(&ch[0], ChannelBinding::Telegram(t) if !t.enabled && t.bot_token.as_ref().map(|r| r.to_string()) == Some("env:WRITER_TOKEN".into()))
    );
    app.wait_for("id:agent-writer-bot").unwrap();
}

#[test]
fn adopt_into_registry_and_edit_settings() {
    let fx = Fx::new();
    let mut app = fx.start();
    let secs = std::time::Duration::from_secs(5);

    // A read-only global folder is adopted into the registry: nothing written there.
    app.wait_for("id:agent-claude-code-global").unwrap();
    app.press("id:agent-claude-code-global").unwrap();
    app.wait_for("id:btn-adopt").unwrap();
    app.press("id:btn-adopt").unwrap();
    app.wait_for("id:adopt-id").unwrap();
    app.clear("id:adopt-id").unwrap();
    app.type_text("id:adopt-id", "claude-main").unwrap();
    app.press("id:btn-adopt-agent").unwrap();
    wait_path(&mut app, &fx.p("data/agents/claude-main.toml"));
    assert!(!fx.p("home/.claude/agent.toml").exists());
    app.wait_for("text:manifest in agesk's registry")
        .unwrap_or_else(|_| {
            app.wait_until("registry label", secs, |s| {
                s.texts()
                    .iter()
                    .any(|t| t.contains("manifest in agesk's registry"))
            })
            .unwrap()
        });

    // Settings: the global Claude root becomes writable and is saved to settings.toml.
    app.press("id:nav-settings").unwrap();
    app.wait_for("id:root-0-writable").unwrap();
    app.press("id:root-0-writable").unwrap();
    app.clear("id:settings-keep").unwrap();
    app.type_text("id:settings-keep", "7").unwrap();
    app.press("id:btn-save-settings").unwrap();
    let file = fx.p("data/settings.toml");
    wait_file(&mut app, &file, "settings saved", |t| {
        t.contains("keep_versions = 7")
    });
    let saved: Settings = toml::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert!(saved.roots[0].writable);
    assert_eq!(saved.keep_versions, 7);
    assert!(fx.svc.settings().unwrap().roots[0].writable);
    app.wait_for("id:data-dir").unwrap();
}
