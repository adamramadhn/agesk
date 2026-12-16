//! LocalService on a copy of `fixtures/` in a temp folder: every service operation.

use agesk_protocol::*;
use agesk_service::{AgeskService, LocalService, ServiceConfig};
use std::fs;
use std::path::{Path, PathBuf};

// --- harness ---------------------------------------------------------------

struct Fx {
    _tmp: tempfile::TempDir,
    base: PathBuf,
}

impl Fx {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap().join("fx");
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        copy(&src, &base);
        fs::create_dir_all(base.join("gateway")).unwrap();
        fs::write(
            base.join("gateway/env"),
            "# fake\nTELEGRAM_BOT_TOKEN_RESEARCH=DUMMY_NOT_A_SECRET\n",
        )
        .unwrap();
        Self { _tmp: tmp, base }
    }
    fn p(&self, rel: &str) -> PathBuf {
        self.base.join(rel)
    }
    /// Projects and the library writable; the global runtime folders read-only.
    fn settings(&self) -> Settings {
        Settings {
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
                    path: self.p("projects"),
                    runtime: None,
                    writable: true,
                },
            ],
            libraries: vec![LibrarySetting {
                path: "~/.agents/skills".into(),
                writable: true,
            }],
            gateway_env_file: Some(self.p("gateway/env")),
            keep_versions: 3,
            external_editor: None,
        }
    }
    fn config(&self) -> ServiceConfig {
        let mut c = ServiceConfig::new(self.p("data"), self.p("home"));
        c.settings = Some(self.settings());
        c
    }
    fn svc(&self) -> LocalService {
        LocalService::new(self.config()).unwrap()
    }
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

fn aid(s: &str) -> AgentId {
    AgentId::new(s).unwrap()
}
fn sid(s: &str) -> SkillId {
    SkillId::new(s).unwrap()
}
fn pf(s: &str) -> PersonaFileId {
    PersonaFileId::new(s)
}

fn agent<'a>(list: &'a [AgentSummary], id: &str) -> &'a AgentSummary {
    list.iter()
        .find(|a| a.id.as_str() == id)
        .unwrap_or_else(|| {
            panic!(
                "no agent {id} in {:?}",
                list.iter().map(|a| a.id.as_str()).collect::<Vec<_>>()
            )
        })
}

fn has_code(issues: &[Issue], code: &str) -> bool {
    issues.iter().any(|i| i.code == code)
}

// --- agents ------------------------------------------------------------------

#[test]
fn lists_agents_with_storage_and_badges() {
    let fx = Fx::new();
    let svc = fx.svc();
    let list = svc.list_agents().unwrap();

    let research = agent(&list, "research");
    assert_eq!(research.storage, ManifestStorage::Inline);
    assert_eq!(research.runtime, RuntimeKind::Pi);
    assert!(research.writable);

    let webapp = agent(&list, "webapp");
    assert_eq!(webapp.storage, ManifestStorage::Ephemeral);
    assert!(!webapp.adopted());

    let broken = agent(&list, "broken");
    assert!(
        has_code(&broken.issues, issue_code::MANIFEST_PARSE)
            || has_code(&broken.issues, issue_code::MANIFEST_SCHEMA)
    );

    let claude = agent(&list, "claude-code-global");
    assert!(!claude.writable);
    assert!(agent(&list, "pi-global").path.ends_with(".pi/agent"));
    assert!(agent(&list, "plain").runtime == RuntimeKind::Generic);
    // The symlink leading out of the projects root is not an agent.
    assert!(list.iter().all(|a| !a.path.ends_with("escape")));
}

#[test]
fn agent_detail_has_persona_layers_skills_config_files_and_secrets() {
    let fx = Fx::new();
    let svc = fx.svc();
    let d = svc.get_agent(&aid("research")).unwrap();

    assert_eq!(d.persona_files[0].id, pf("AGENTS.md"));
    assert!(d.persona_files[0].editable);
    // Read-only layers: the global Pi persona and the parent folder's AGENTS.md.
    assert!(d.persona_layers.iter().all(|l| !l.editable));
    assert!(
        d.persona_layers
            .iter()
            .any(|l| l.path == fx.p("projects/AGENTS.md"))
    );
    assert!(
        d.persona_layers
            .iter()
            .any(|l| l.path == fx.p("home/.pi/agent/AGENTS.md"))
    );

    let notes = d
        .skills
        .iter()
        .find(|s| s.skill.as_str() == "notes")
        .unwrap();
    assert!(matches!(notes.state, AttachState::Linked { .. }));

    assert!(
        d.config_files
            .iter()
            .any(|c| c.id.as_str() == ".pi/settings.json")
    );
    let env = d
        .files
        .iter()
        .find(|f| f.path == Path::new(".env"))
        .unwrap();
    assert_eq!(env.sensitivity, Sensitivity::Secret);

    assert_eq!(d.channels.len(), 2);
    assert_eq!(
        d.secrets,
        vec![SecretCheck {
            reference: "env:TELEGRAM_BOT_TOKEN_RESEARCH".parse().unwrap(),
            status: SecretStatus::Present,
        }]
    );
    assert!(d.manifest_rev.is_some());

    // The copied skill of webapp has drifted from the library.
    let w = svc.get_agent(&aid("webapp")).unwrap();
    let copied = w
        .skills
        .iter()
        .find(|s| s.skill.as_str() == "notes")
        .unwrap();
    assert_eq!(copied.state, AttachState::Copied { drift: true });
    assert!(w.manifest_rev.is_none());

    assert!(matches!(
        svc.get_agent(&aid("nobody")),
        Err(AgeskError::NotFound { .. })
    ));
}

#[test]
fn persona_save_backs_up_and_detects_conflicts() {
    let fx = Fx::new();
    let svc = fx.svc();
    let id = aid("research");
    let doc = svc.read_persona(&id, &pf("AGENTS.md")).unwrap();
    let rev = svc
        .save_persona(&id, &pf("AGENTS.md"), "# New persona\n", doc.rev.clone())
        .unwrap();
    assert_eq!(
        fs::read_to_string(fx.p("projects/research/AGENTS.md")).unwrap(),
        "# New persona\n"
    );
    let versions = svc.persona_versions(&id, &pf("AGENTS.md")).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(fs::read_to_string(&versions[0].path).unwrap(), doc.text);
    assert!(versions[0].saved_at_ms > 0);
    assert!(versions[0].path.starts_with(svc.data_dir()));

    // The stale revision is refused and the current one is reported.
    match svc.save_persona(&id, &pf("AGENTS.md"), "lost", doc.rev) {
        Err(AgeskError::Conflict { current_rev, .. }) => assert_eq!(current_rev, rev),
        other => panic!("expected a conflict, got {other:?}"),
    }
    // Save as copy keeps the other text without touching the file.
    let copy = svc
        .save_persona_copy(&id, &pf("AGENTS.md"), "mine")
        .unwrap();
    assert_eq!(copy, fx.p("projects/research/AGENTS.copy.md"));
    assert_eq!(fs::read_to_string(&copy).unwrap(), "mine");
    let copy2 = svc
        .save_persona_copy(&id, &pf("AGENTS.md"), "again")
        .unwrap();
    assert_eq!(copy2, fx.p("projects/research/AGENTS.copy-2.md"));
}

#[test]
fn persona_layers_and_read_only_roots_are_not_written() {
    let fx = Fx::new();
    let svc = fx.svc();
    let id = aid("research");
    let layer = PersonaFileId::new(fx.p("projects/AGENTS.md").to_string_lossy());
    let doc = svc.read_persona(&id, &layer).unwrap();
    assert!(!doc.text.is_empty());
    assert!(matches!(
        svc.save_persona(&id, &layer, "x", doc.rev),
        Err(AgeskError::ReadOnly { .. })
    ));

    let g = aid("claude-code-global");
    let doc = svc.read_persona(&g, &pf("CLAUDE.md")).unwrap();
    assert!(matches!(
        svc.save_persona(&g, &pf("CLAUDE.md"), "x", doc.rev),
        Err(AgeskError::ReadOnly { .. })
    ));
    assert!(matches!(
        svc.read_persona(&id, &pf("../escape.md")),
        Err(AgeskError::NotFound { .. })
    ));
}

#[test]
fn persona_symlink_is_written_through() {
    let fx = Fx::new();
    let svc = fx.svc();
    let id = aid("webapp");
    let doc = svc.read_persona(&id, &pf("CLAUDE.md")).unwrap();
    svc.save_persona(&id, &pf("CLAUDE.md"), "# via link\n", doc.rev)
        .unwrap();
    let link = fx.p("projects/webapp/CLAUDE.md");
    assert!(link.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(
        fs::read_to_string(fx.p("projects/webapp/AGENTS.md")).unwrap(),
        "# via link\n"
    );
}

#[test]
fn config_is_redacted_and_secrets_are_refused() {
    let fx = Fx::new();
    let svc = fx.svc();
    let d = svc.get_agent(&aid("claude-code-global")).unwrap();
    let cfg = &d.config_files[0];
    let doc = svc.read_config(&d.summary.id, &cfg.id).unwrap();
    assert_eq!(doc.format, DocFormat::Json);
    assert!(!doc.redacted.is_empty());
    assert!(!doc.text.contains("DUMMY_NOT_A_SECRET"));

    let pi = svc.get_agent(&aid("pi-global")).unwrap();
    let models = pi
        .config_files
        .iter()
        .find(|c| c.id.as_str() == "models.json")
        .unwrap();
    let doc = svc.read_config(&pi.summary.id, &models.id).unwrap();
    assert!(doc.redacted.iter().any(|p| p.ends_with("apiKey")));
    // auth.json is a secret: listed by name in Files, never a config file.
    assert!(pi.config_files.iter().all(|c| c.id.as_str() != "auth.json"));
    let auth = pi
        .files
        .iter()
        .find(|f| f.path == Path::new("auth.json"))
        .unwrap();
    assert_eq!(auth.sensitivity, Sensitivity::Secret);
    assert!(matches!(
        svc.read_config(&pi.summary.id, &ConfigFileId::new("auth.json")),
        Err(AgeskError::NotFound { .. })
    ));
}

// --- skills ------------------------------------------------------------------

#[test]
fn skill_list_marks_managed_duplicates_usage_and_local_skills() {
    let fx = Fx::new();
    let svc = fx.svc();
    let skills = svc.list_skills().unwrap();
    let get = |id: &str| {
        skills
            .iter()
            .find(|s| s.id.as_str() == id)
            .unwrap_or_else(|| panic!("no skill {id}"))
    };

    let pdf = get("pdf-tools");
    assert!(matches!(
        pdf.source,
        SkillSource::Library {
            managed_externally: true,
            ..
        }
    ));
    assert!(pdf.used_by.contains(&aid("claude-code-global")));

    let notes = get("notes");
    assert!(matches!(
        notes.source,
        SkillSource::Library {
            managed_externally: false,
            ..
        }
    ));
    assert!(has_code(&notes.issues, issue_code::SKILL_DUPLICATE));
    assert!(notes.used_by.contains(&aid("research")));
    assert!(notes.used_by.contains(&aid("webapp")));

    let local = get("local-only");
    assert_eq!(
        local.source,
        SkillSource::Agent {
            agent: aid("claude-code-global")
        }
    );

    let issues = svc.validate_skill(&sid("wrong-name")).unwrap();
    assert!(has_code(&issues, issue_code::SKILL_NAME_INVALID));
    let issues = svc.validate_skill(&sid("no-frontmatter")).unwrap();
    assert!(has_code(&issues, issue_code::SKILL_NO_FRONTMATTER));
}

#[test]
fn attach_and_detach_by_symlink_and_copy() {
    let fx = Fx::new();
    let svc = fx.svc();
    let plain = aid("plain");

    svc.attach_skill(&plain, &sid("pdf-tools"), AttachMode::Symlink)
        .unwrap();
    let link = fx.p("projects/plain/skills/pdf-tools");
    let target = fs::read_link(&link).unwrap();
    assert!(target.is_relative(), "{target:?}");
    assert_eq!(target, Path::new("../../../home/.agents/skills/pdf-tools"));
    assert!(
        svc.list_skills()
            .unwrap()
            .iter()
            .any(|s| s.id.as_str() == "pdf-tools" && s.used_by.contains(&plain))
    );

    // The same name twice is refused.
    assert!(matches!(
        svc.attach_skill(&plain, &sid("pdf-tools"), AttachMode::Copy),
        Err(AgeskError::Invalid { .. })
    ));

    svc.attach_skill(&plain, &sid("notes"), AttachMode::Copy)
        .unwrap();
    let copied = fx.p("projects/plain/skills/notes");
    assert!(copied.join("helper.txt").is_file());
    let d = svc.get_agent(&plain).unwrap();
    let st = &d
        .skills
        .iter()
        .find(|s| s.skill.as_str() == "notes")
        .unwrap()
        .state;
    assert_eq!(*st, AttachState::Copied { drift: false });

    // A library skill with the same frontmatter name (`notes-copy` is also `notes`) clashes.
    assert!(matches!(
        svc.attach_skill(&plain, &sid("notes-copy"), AttachMode::Symlink),
        Err(AgeskError::Invalid { .. })
    ));

    svc.detach_skill(&plain, &sid("pdf-tools")).unwrap();
    assert!(link.symlink_metadata().is_err());
    assert!(
        fx.p("home/.agents/skills/pdf-tools/SKILL.md").is_file(),
        "the library is untouched"
    );

    svc.detach_skill(&plain, &sid("notes")).unwrap();
    assert!(!copied.exists());
    let trash: Vec<_> = fs::read_dir(svc.data_dir().join("trash"))
        .unwrap()
        .collect();
    assert_eq!(trash.len(), 1, "a copied skill goes to agesk's trash");

    // Read-only agents and local skills are refused.
    assert!(matches!(
        svc.attach_skill(
            &aid("claude-code-global"),
            &sid("notes"),
            AttachMode::Symlink
        ),
        Err(AgeskError::ReadOnly { .. })
    ));
}

#[test]
fn local_skills_are_not_detached() {
    let fx = Fx::new();
    // Make the global Claude folder writable for this test only.
    let mut cfg = fx.config();
    cfg.settings.as_mut().unwrap().roots[0].writable = true;
    let svc = LocalService::new(cfg).unwrap();
    assert!(matches!(
        svc.detach_skill(&aid("claude-code-global"), &sid("local-only")),
        Err(AgeskError::Invalid { .. })
    ));
    assert!(fx.p("home/.claude/skills/local-only/SKILL.md").is_file());
}

#[test]
fn create_edit_and_delete_library_skills() {
    let fx = Fx::new();
    let svc = fx.svc();
    let id = svc
        .create_skill(CreateSkillRequest {
            name: sid("summarize"),
            description: "Summarize long text: use when asked for a summary.".into(),
            library: None,
        })
        .unwrap();
    assert_eq!(id, sid("summarize"));
    let md = fx.p("home/.agents/skills/summarize/SKILL.md");
    assert!(md.is_file());
    assert!(
        svc.validate_skill(&id).unwrap().is_empty(),
        "the template validates"
    );

    let doc = svc.read_skill(&id).unwrap();
    assert!(doc.editable);
    svc.save_skill(
        &id,
        &doc.text.replace("Instructions", "Steps"),
        doc.rev.clone(),
    )
    .unwrap();
    assert!(fs::read_to_string(&md).unwrap().contains("Steps"));
    assert!(matches!(
        svc.save_skill(&id, "x", doc.rev),
        Err(AgeskError::Conflict { .. })
    ));

    // Duplicates and bad descriptions are refused.
    assert!(matches!(
        svc.create_skill(CreateSkillRequest {
            name: sid("summarize"),
            description: "again".into(),
            library: None,
        }),
        Err(AgeskError::Invalid { .. })
    ));
    assert!(matches!(
        svc.create_skill(CreateSkillRequest {
            name: sid("empty"),
            description: " ".into(),
            library: None,
        }),
        Err(AgeskError::Invalid { .. })
    ));

    // Managed skills are read-only and cannot be deleted.
    let managed = svc.read_skill(&sid("pdf-tools")).unwrap();
    assert!(!managed.editable);
    assert!(managed.read_only_reason.unwrap().contains("skills"));
    assert!(matches!(
        svc.delete_skill(&sid("pdf-tools")),
        Err(AgeskError::ReadOnly { .. })
    ));

    let to = svc.delete_skill(&id).unwrap();
    assert!(!md.exists());
    assert!(to.join("SKILL.md").is_file());
    assert!(to.starts_with(svc.data_dir().join("trash")));
}

// --- create, adopt, channels --------------------------------------------------

fn telegram(token: &str, enabled: bool) -> ChannelBinding {
    ChannelBinding::Telegram(TelegramChannel {
        enabled,
        bot_token: Some(token.parse().unwrap()),
        allowed_user_ids: vec![42],
        allow_groups: false,
        extra: Default::default(),
    })
}

#[test]
fn create_agent_scaffolds_folder_manifest_and_skills() {
    let fx = Fx::new();
    let svc = fx.svc();
    let id = svc
        .create_agent(CreateAgentRequest {
            name: "Writer Bot".into(),
            id: None,
            runtime: RuntimeKind::Pi,
            parent_dir: fx.p("projects"),
            persona_template: Some("assistant".into()),
            skills: vec![sid("pdf-tools")],
            channels: vec![telegram("env:WRITER_TOKEN", false)],
            model: Some(ModelSpec {
                provider: Some("anthropic".into()),
                id: None,
                thinking: None,
            }),
        })
        .unwrap();
    assert_eq!(id, aid("writer-bot"));
    let dir = fx.p("projects/writer-bot");
    let persona = fs::read_to_string(dir.join("AGENTS.md")).unwrap();
    assert!(persona.contains("You are Writer Bot"));
    assert!(
        dir.join(".pi/skills/pdf-tools")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
    let m = agesk_core::manifest::parse(&fs::read_to_string(dir.join("agent.toml")).unwrap(), &dir)
        .unwrap();
    assert_eq!(m.channels.len(), 1);

    let s = agent(&svc.list_agents().unwrap(), "writer-bot").clone();
    assert_eq!(s.storage, ManifestStorage::Inline);

    // Same id again, a parent that is not a root, and read-only roots are refused.
    let again = CreateAgentRequest {
        name: "Writer Bot".into(),
        id: None,
        runtime: RuntimeKind::Generic,
        parent_dir: fx.p("projects"),
        persona_template: None,
        skills: vec![],
        channels: vec![],
        model: None,
    };
    assert!(matches!(
        svc.create_agent(again.clone()),
        Err(AgeskError::Invalid { .. })
    ));
    let deeper = CreateAgentRequest {
        name: "Other".into(),
        parent_dir: fx.p("projects/plain"),
        ..again.clone()
    };
    assert!(matches!(
        svc.create_agent(deeper),
        Err(AgeskError::Invalid { .. })
    ));
    let ro = CreateAgentRequest {
        name: "Other".into(),
        parent_dir: fx.p("home/.claude"),
        ..again
    };
    assert!(matches!(
        svc.create_agent(ro),
        Err(AgeskError::ReadOnly { .. })
    ));
}

#[test]
fn adopt_inline_and_registry() {
    let fx = Fx::new();
    let svc = fx.svc();
    // A project agent, inline.
    let id = svc
        .adopt_agent(AdoptRequest {
            path: fx.p("projects/webapp"),
            runtime: RuntimeKind::ClaudeCode,
            id: aid("webapp"),
            name: "Web App".into(),
            storage: ManifestStorage::Inline,
            copy_skills_to: None,
        })
        .unwrap();
    assert!(fx.p("projects/webapp/agent.toml").is_file());
    let s = agent(&svc.list_agents().unwrap(), id.as_str()).clone();
    assert_eq!(s.storage, ManifestStorage::Inline);
    assert_eq!(s.name, "Web App");

    // A read-only global folder goes to the registry; its local skill is copied to the library.
    let id = svc
        .adopt_agent(AdoptRequest {
            path: fx.p("home/.claude"),
            runtime: RuntimeKind::ClaudeCode,
            id: aid("claude-main"),
            name: "Claude".into(),
            storage: ManifestStorage::Registry,
            copy_skills_to: Some(fx.p("home/.agents/skills")),
        })
        .unwrap();
    assert!(
        !fx.p("home/.claude/agent.toml").exists(),
        "nothing written in ~/.claude"
    );
    assert!(svc.data_dir().join("agents/claude-main.toml").is_file());
    assert!(fx.p("home/.agents/skills/local-only/SKILL.md").is_file());
    assert!(
        fx.p("home/.claude/skills/local-only/SKILL.md").is_file(),
        "copied, not moved"
    );
    let s = agent(&svc.list_agents().unwrap(), id.as_str()).clone();
    assert_eq!(s.storage, ManifestStorage::Registry);

    // Inline in a read-only root, adopting twice, and a taken id are refused.
    assert!(matches!(
        svc.adopt_agent(AdoptRequest {
            path: fx.p("home/.pi/agent"),
            runtime: RuntimeKind::Pi,
            id: aid("pi-main"),
            name: "Pi".into(),
            storage: ManifestStorage::Inline,
            copy_skills_to: None,
        }),
        Err(AgeskError::ReadOnly { .. })
    ));
    assert!(matches!(
        svc.adopt_agent(AdoptRequest {
            path: fx.p("projects/webapp"),
            runtime: RuntimeKind::ClaudeCode,
            id: aid("webapp-2"),
            name: "x".into(),
            storage: ManifestStorage::Inline,
            copy_skills_to: None,
        }),
        Err(AgeskError::Invalid { .. })
    ));
    assert!(matches!(
        svc.adopt_agent(AdoptRequest {
            path: fx.p("projects/plain"),
            runtime: RuntimeKind::Generic,
            id: aid("research"),
            name: "x".into(),
            storage: ManifestStorage::Inline,
            copy_skills_to: None,
        }),
        Err(AgeskError::Invalid { .. })
    ));
}

#[test]
fn set_channels_keeps_comments_and_unknown_keys() {
    let fx = Fx::new();
    let svc = fx.svc();
    let id = aid("research");
    let d = svc.get_agent(&id).unwrap();
    let mut channels = d.channels.clone();
    if let ChannelBinding::Telegram(t) = &mut channels[0] {
        t.enabled = true;
        t.allowed_user_ids.push(987);
    }
    let rev = svc
        .set_channels(&id, channels.clone(), d.manifest_rev.clone().unwrap())
        .unwrap();
    let text = fs::read_to_string(fx.p("projects/research/agent.toml")).unwrap();
    assert!(text.contains("# Research agent, edited by hand."));
    assert!(text.contains("color = \"teal\""));
    assert!(text.contains("# shown in the sidebar"));
    let m = agesk_core::manifest::parse(&text, Path::new("agent.toml")).unwrap();
    assert_eq!(m.channels, channels);
    assert_eq!(svc.get_agent(&id).unwrap().manifest_rev, Some(rev));

    // A stale revision is a conflict.
    assert!(matches!(
        svc.set_channels(&id, vec![], d.manifest_rev.unwrap()),
        Err(AgeskError::Conflict { .. })
    ));

    // A second enabled agent with the same bot token is refused (one bot per agent).
    svc.adopt_agent(AdoptRequest {
        path: fx.p("projects/plain"),
        runtime: RuntimeKind::Generic,
        id: aid("plain"),
        name: "Plain".into(),
        storage: ManifestStorage::Inline,
        copy_skills_to: None,
    })
    .unwrap();
    let p = svc.get_agent(&aid("plain")).unwrap();
    match svc.set_channels(
        &aid("plain"),
        vec![telegram("env:TELEGRAM_BOT_TOKEN_RESEARCH", true)],
        p.manifest_rev.clone().unwrap(),
    ) {
        Err(AgeskError::Invalid { issues }) => {
            assert!(has_code(&issues, issue_code::CHANNEL_TOKEN_SHARED))
        }
        other => panic!("expected a shared token error, got {other:?}"),
    }
    // Disabled, the same reference is fine.
    svc.set_channels(
        &aid("plain"),
        vec![telegram("env:TELEGRAM_BOT_TOKEN_RESEARCH", false)],
        p.manifest_rev.unwrap(),
    )
    .unwrap();

    // Ephemeral agents have no manifest to write.
    assert!(matches!(
        svc.set_channels(&aid("webapp"), vec![], Rev::absent()),
        Err(AgeskError::Invalid { .. })
    ));
}

// --- settings and rescan ---------------------------------------------------------

#[test]
fn settings_are_saved_loaded_and_applied() {
    let fx = Fx::new();
    // First run: no settings file, defaults with `~/` roots under the fixture home.
    let svc = LocalService::new(ServiceConfig::new(fx.p("data"), fx.p("home"))).unwrap();
    let s = svc.settings().unwrap();
    assert!(s.roots.iter().all(|r| !r.writable));
    assert!(svc.list_agents().unwrap().iter().all(|a| !a.writable));
    assert!(!fx.p("data/settings.toml").exists());

    let mut s2 = s.clone();
    s2.roots.push(RootSetting {
        path: fx.p("projects"),
        runtime: None,
        writable: true,
    });
    s2.keep_versions = 7;
    svc.save_settings(s2.clone()).unwrap();
    assert!(fx.p("data/settings.toml").is_file());
    assert!(agent(&svc.list_agents().unwrap(), "research").writable);

    // A new service reads the saved file.
    let again = LocalService::new(ServiceConfig::new(fx.p("data"), fx.p("home"))).unwrap();
    assert_eq!(again.settings().unwrap(), s2);

    assert!(matches!(
        svc.save_settings(Settings {
            keep_versions: 0,
            ..s2
        }),
        Err(AgeskError::Invalid { .. })
    ));
}

#[test]
fn rescan_reports_counts_and_missing_roots() {
    let fx = Fx::new();
    let mut cfg = fx.config();
    cfg.settings.as_mut().unwrap().roots.push(RootSetting {
        path: fx.p("nowhere"),
        runtime: None,
        writable: false,
    });
    let svc = LocalService::new(cfg).unwrap();
    let r = svc.rescan().unwrap();
    assert_eq!(r.agents, svc.list_agents().unwrap().len());
    assert!(r.skills >= 6);
    assert!(r.issues.iter().any(|i| i.code == "root_missing"));
    // New folders appear after a rescan.
    fs::create_dir_all(fx.p("projects/fresh")).unwrap();
    fs::write(fx.p("projects/fresh/persona.md"), "# fresh\n").unwrap();
    svc.rescan().unwrap();
    agent(&svc.list_agents().unwrap(), "fresh");
}
