//! Serde round trips for every protocol type, golden JSON for the wire messages,
//! and the validation rules of ids, secret references and conversation keys.

use agesk_protocol::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use std::fmt::Debug;
use std::path::PathBuf;

fn rt<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T) {
    let text = serde_json::to_string(value).expect("serialize");
    let back: T = serde_json::from_str(&text).unwrap_or_else(|e| panic!("deserialize {text}: {e}"));
    assert_eq!(&back, value, "round trip changed the value; json = {text}");
}

fn golden<T: Serialize + DeserializeOwned + PartialEq + Debug>(
    value: &T,
    expected: serde_json::Value,
) {
    assert_eq!(
        serde_json::to_value(value).unwrap(),
        expected,
        "wire format changed"
    );
    let back: T = serde_json::from_value(expected).unwrap();
    assert_eq!(&back, value);
}

fn agent(s: &str) -> AgentId {
    AgentId::new(s).unwrap()
}
fn skill(s: &str) -> SkillId {
    SkillId::new(s).unwrap()
}
fn turn(s: &str) -> TurnId {
    TurnId::new(s)
}

fn telegram() -> ChannelBinding {
    ChannelBinding::Telegram(TelegramChannel {
        enabled: true,
        bot_token: Some("env:TELEGRAM_BOT_TOKEN_RESEARCH".parse().unwrap()),
        allowed_user_ids: vec![123456789, 9_000_000_000],
        allow_groups: false,
        extra: Default::default(),
    })
}

fn native() -> ChannelBinding {
    ChannelBinding::Native(NativeChannel {
        enabled: true,
        allowed_clients: vec!["my-macbook".into(), "my-android".into()],
        extra: Default::default(),
    })
}

fn issue() -> Issue {
    Issue {
        severity: Severity::Warning,
        code: issue_code::SKILL_NAME_FOLDER_MISMATCH.into(),
        message: "name `pdf` differs from folder `pdf-tools`".into(),
        path: Some(PathBuf::from("/lib/pdf-tools/SKILL.md")),
    }
}

fn summary() -> AgentSummary {
    AgentSummary {
        id: agent("research"),
        name: "Research Agent".into(),
        runtime: RuntimeKind::Pi,
        path: PathBuf::from("/work/research"),
        storage: ManifestStorage::Inline,
        writable: true,
        issues: vec![issue()],
    }
}

// --- ids -------------------------------------------------------------------

#[test]
fn slugs_accept_kebab_case_only() {
    for ok in ["a", "research", "pdf-tools", "a1-b2-c3", &"x".repeat(64)] {
        assert!(AgentId::new(ok).is_ok(), "{ok}");
    }
    assert_eq!(AgentId::new(""), Err(SlugError::Empty));
    assert_eq!(AgentId::new("x".repeat(65)), Err(SlugError::TooLong(65)));
    assert_eq!(AgentId::new("Research"), Err(SlugError::InvalidChar('R')));
    assert_eq!(AgentId::new("my_agent"), Err(SlugError::InvalidChar('_')));
    assert_eq!(SkillId::new("../etc"), Err(SlugError::InvalidChar('.')));
    for bad in ["-a", "a-", "a--b"] {
        assert_eq!(SkillId::new(bad), Err(SlugError::BadHyphen), "{bad}");
    }
}

#[test]
fn slugs_are_validated_when_deserialized() {
    assert_eq!(
        serde_json::from_str::<AgentId>("\"research\"").unwrap(),
        agent("research")
    );
    assert!(serde_json::from_str::<AgentId>("\"Bad Id\"").is_err());
    assert!(serde_json::from_str::<SkillId>("\"a--b\"").is_err());
}

#[test]
fn opaque_ids_and_rev_round_trip() {
    rt(&PersonaFileId::new(".pi/SYSTEM.md"));
    rt(&ConfigFileId::new(".claude/settings.json"));
    rt(&SessionId::new("s-1"));
    rt(&turn("t-1"));
    rt(&Rev("ab12".into()));
    rt(&Rev::absent());
    assert!(Rev::absent().is_absent());
    golden(&Rev("ab12".into()), json!("ab12"));
}

// --- secrets ---------------------------------------------------------------

#[test]
fn secret_refs_parse_and_round_trip() {
    let env: SecretRef = "env:TELEGRAM_BOT_TOKEN".parse().unwrap();
    assert_eq!(env, SecretRef::Env("TELEGRAM_BOT_TOKEN".into()));
    golden(&env, json!("env:TELEGRAM_BOT_TOKEN"));
    rt(&SecretRef::Keychain("agesk.telegram.research".into()));
    rt(&"env:_PRIVATE".parse::<SecretRef>().unwrap());
}

#[test]
fn raw_secrets_are_refused_without_echoing_them() {
    let token = "123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw";
    let err = token.parse::<SecretRef>().unwrap_err();
    assert_eq!(err, SecretRefError::NotAReference);
    assert!(
        !err.to_string().contains("AAHd"),
        "the error must not repeat the input"
    );
    let json_err = serde_json::from_value::<SecretRef>(json!(token)).unwrap_err();
    assert!(!json_err.to_string().contains("AAHd"));
    for bad in [
        "env:",
        "env:1ABC",
        "env:A-B",
        "keychain:",
        "keychain:a b",
        "file:/x",
    ] {
        assert!(bad.parse::<SecretRef>().is_err(), "{bad}");
    }
}

#[test]
fn secret_status_round_trips() {
    for s in [
        SecretStatus::Present,
        SecretStatus::Missing,
        SecretStatus::Unknown,
    ] {
        rt(&s);
    }
    golden(&SecretStatus::Unknown, json!("unknown"));
}

// --- channels --------------------------------------------------------------

#[test]
fn channel_kinds_are_strings() {
    golden(&ChannelKind::Telegram, json!("telegram"));
    golden(&ChannelKind::Native, json!("native"));
    golden(&ChannelKind::Other("discord".into()), json!("discord"));
    for bad in ["", "Discord", "a:b", "a b"] {
        assert!(ChannelKind::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn channel_bindings_golden_json() {
    golden(
        &telegram(),
        json!({
            "kind": "telegram",
            "enabled": true,
            "bot_token": "env:TELEGRAM_BOT_TOKEN_RESEARCH",
            "allowed_user_ids": [123456789, 9000000000i64],
            "allow_groups": false
        }),
    );
    golden(
        &native(),
        json!({ "kind": "native", "enabled": true, "allowed_clients": ["my-macbook", "my-android"] }),
    );
}

#[test]
fn channel_bindings_keep_unknown_fields_and_kinds() {
    let with_extra: ChannelBinding = serde_json::from_value(json!({
        "kind": "telegram", "enabled": false, "parse_mode": "MarkdownV2"
    }))
    .unwrap();
    let ChannelBinding::Telegram(t) = &with_extra else {
        panic!("{with_extra:?}")
    };
    assert_eq!(t.extra["parse_mode"], json!("MarkdownV2"));
    assert_eq!(t.bot_token, None);
    rt(&with_extra);

    let other: ChannelBinding = serde_json::from_value(json!({
        "kind": "discord", "enabled": true, "guild": "g1", "bot_token": "env:DISCORD"
    }))
    .unwrap();
    assert_eq!(other.kind(), ChannelKind::Other("discord".into()));
    assert!(other.enabled());
    rt(&other);
}

#[test]
fn channel_bindings_reject_bad_input() {
    for bad in [
        json!({ "enabled": true }),
        json!({ "kind": 3 }),
        json!({ "kind": "telegram", "bot_token": "123:raw-token" }),
        json!({ "kind": "telegram", "allowed_user_ids": ["me"] }),
        json!({ "kind": "discord", "enabled": "yes" }),
        json!(["kind", "telegram"]),
    ] {
        assert!(
            serde_json::from_value::<ChannelBinding>(bad.clone()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn channel_bindings_round_trip_through_toml() {
    #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
    struct Manifest {
        channels: Vec<ChannelBinding>,
    }
    let text = r#"
        [[channels]]
        kind = "telegram"
        enabled = false
        bot_token = "env:TELEGRAM_BOT_TOKEN_RESEARCH"
        allowed_user_ids = [123456789]
        allow_groups = false

        [[channels]]
        kind = "native"
        enabled = true
        allowed_clients = ["my-macbook"]

        [[channels]]
        kind = "webhook"
        enabled = true
        url_ref = "env:HOOK_URL"
    "#;
    let manifest: Manifest = toml::from_str(text).unwrap();
    assert_eq!(manifest.channels.len(), 3);
    assert!(matches!(manifest.channels[2], ChannelBinding::Other(ref o) if o.kind == "webhook"));
    let again: Manifest = toml::from_str(&toml::to_string(&manifest).unwrap()).unwrap();
    assert_eq!(again, manifest);
}

// --- conversation keys -----------------------------------------------------

#[test]
fn conversation_key_strings() {
    let k = ConversationKey::new(ChannelKind::Telegram, "12345", None, Some("678".into()));
    assert_eq!(k.to_string(), "telegram:12345::678");
    assert_eq!("telegram:12345::678".parse::<ConversationKey>().unwrap(), k);

    let k = ConversationKey::new(ChannelKind::Native, "my-macbook", Some("main".into()), None);
    assert_eq!(k.to_string(), "native:my-macbook:main:");
    assert_eq!(k.to_string().parse::<ConversationKey>().unwrap(), k);

    let negative = ConversationKey::new(
        ChannelKind::Telegram,
        "-1001234567890",
        Some("42".into()),
        None,
    );
    assert_eq!(
        negative.to_string().parse::<ConversationKey>().unwrap(),
        negative
    );
}

#[test]
fn conversation_key_escapes_separators() {
    let k = ConversationKey::new(
        ChannelKind::Other("matrix".into()),
        "!room:example.org",
        Some("thread%1".into()),
        Some("@me:example.org".into()),
    );
    let s = k.to_string();
    assert_eq!(s, "matrix:!room%3Aexample.org:thread%251:@me%3Aexample.org");
    assert_eq!(s.parse::<ConversationKey>().unwrap(), k);

    let unicode = ConversationKey::new(ChannelKind::Native, "ruang:rapat ✓", None, None);
    assert_eq!(
        unicode.to_string().parse::<ConversationKey>().unwrap(),
        unicode
    );
}

#[test]
fn conversation_key_normalizes_and_rejects() {
    let k = ConversationKey::new(
        ChannelKind::Native,
        "c",
        Some(String::new()),
        Some(String::new()),
    );
    assert_eq!(k.thread, None);
    assert_eq!(k.user, None);
    assert_eq!(
        "telegram:1".parse::<ConversationKey>(),
        Err(ConversationKeyError::Segments(2))
    );
    assert_eq!(
        "telegram:::".parse::<ConversationKey>(),
        Err(ConversationKeyError::EmptyChat)
    );
    assert_eq!(
        "telegram:a%zz::".parse::<ConversationKey>(),
        Err(ConversationKeyError::BadEscape)
    );
    assert_eq!(
        "telegram:a%2::".parse::<ConversationKey>(),
        Err(ConversationKeyError::BadEscape)
    );
    assert!(matches!(
        "Tele gram:a::".parse::<ConversationKey>(),
        Err(ConversationKeyError::Channel(_))
    ));
}

#[test]
fn conversation_key_json() {
    golden(
        &ConversationKey::new(ChannelKind::Telegram, "12345", None, Some("678".into())),
        json!({ "channel": "telegram", "chat": "12345", "user": "678" }),
    );
}

// --- messages --------------------------------------------------------------

fn inbound() -> InboundMessage {
    InboundMessage {
        key: ConversationKey::new(ChannelKind::Native, "my-macbook", Some("main".into()), None),
        agent: Some(agent("research")),
        text: "halo".into(),
        attachments: vec![Attachment {
            id: "a1".into(),
            name: "x.png".into(),
            mime: "image/png".into(),
            size: Some(42),
        }],
        client_msg_id: "c-1".into(),
    }
}

#[test]
fn inbound_message_golden() {
    golden(
        &Envelope::new(inbound()),
        json!({
            "v": 1,
            "key": { "channel": "native", "chat": "my-macbook", "thread": "main" },
            "agent": "research",
            "text": "halo",
            "attachments": [{ "id": "a1", "name": "x.png", "mime": "image/png", "size": 42 }],
            "client_msg_id": "c-1"
        }),
    );
    let minimal: InboundMessage = serde_json::from_value(json!({
        "key": { "channel": "telegram", "chat": "1" }, "text": "hi", "client_msg_id": "x"
    }))
    .unwrap();
    assert_eq!(minimal.agent, None);
    assert!(minimal.attachments.is_empty());
}

fn all_events() -> Vec<OutboundEvent> {
    vec![
        OutboundEvent::Ack {
            client_msg_id: "c-1".into(),
            turn: turn("t1"),
        },
        OutboundEvent::TurnStarted {
            turn: turn("t1"),
            agent: agent("research"),
        },
        OutboundEvent::TextDelta {
            turn: turn("t1"),
            text: "Ha".into(),
        },
        OutboundEvent::ToolActivity {
            turn: turn("t1"),
            tool: "read".into(),
        },
        OutboundEvent::Final {
            turn: turn("t1"),
            text: "Halo".into(),
        },
        OutboundEvent::Error {
            turn: None,
            code: ErrorCode::AgentBusy,
            message: "busy".into(),
        },
        OutboundEvent::Error {
            turn: Some(turn("t1")),
            code: ErrorCode::RuntimeFailed,
            message: "x".into(),
        },
        OutboundEvent::Settled { turn: turn("t1") },
        OutboundEvent::Unknown,
    ]
}

#[test]
fn outbound_events_round_trip_in_envelopes() {
    for e in all_events() {
        rt(&e);
        rt(&Envelope::new(e));
    }
    golden(
        &Envelope::new(OutboundEvent::TextDelta {
            turn: turn("t1"),
            text: "Ha".into(),
        }),
        json!({ "v": 1, "type": "text_delta", "turn": "t1", "text": "Ha" }),
    );
    golden(
        &OutboundEvent::Error {
            turn: None,
            code: ErrorCode::AgentBusy,
            message: "busy".into(),
        },
        json!({ "type": "error", "code": "agent_busy", "message": "busy" }),
    );
}

#[test]
fn unknown_event_types_and_codes_are_tolerated() {
    let e: Envelope<OutboundEvent> =
        serde_json::from_value(json!({ "v": 1, "type": "reaction", "emoji": "👍" })).unwrap();
    assert_eq!(e.body, OutboundEvent::Unknown);
    let e: OutboundEvent = serde_json::from_value(
        json!({ "type": "error", "code": "quota_exceeded", "message": "m" }),
    )
    .unwrap();
    assert!(matches!(
        e,
        OutboundEvent::Error {
            code: ErrorCode::Unknown,
            ..
        }
    ));
}

#[test]
fn envelope_versions() {
    assert_eq!(Envelope::new(Command::Stop).check_version(), Ok(()));
    let newer: Envelope<Command> =
        serde_json::from_value(json!({ "v": 2, "type": "stop" })).unwrap();
    assert_eq!(newer.check_version(), Err(2));
    assert!(
        serde_json::from_value::<Envelope<Command>>(json!({ "type": "stop" })).is_err(),
        "v is required"
    );
}

#[test]
fn commands_round_trip() {
    let all = vec![
        Command::NewSession,
        Command::ListSessions,
        Command::Switch {
            session: SessionId::new("s-2"),
        },
        Command::Compact { instructions: None },
        Command::Compact {
            instructions: Some("keep the plan".into()),
        },
        Command::Stop,
        Command::SetModel {
            model: "claude-sonnet-5-5".into(),
        },
        Command::SetThinking {
            level: ThinkingLevel::High,
        },
        Command::Status,
        Command::ListAgents,
        Command::SwitchAgent {
            agent: agent("research"),
        },
        Command::Unknown,
    ];
    for c in all {
        rt(&c);
        rt(&Envelope::new(c));
    }
    golden(&Command::NewSession, json!({ "type": "new_session" }));
    golden(
        &Envelope::new(Command::SwitchAgent {
            agent: agent("research"),
        }),
        json!({ "v": 1, "type": "switch_agent", "agent": "research" }),
    );
    let unknown: Command = serde_json::from_value(json!({ "type": "reboot" })).unwrap();
    assert_eq!(unknown, Command::Unknown);
}

#[test]
fn thinking_levels() {
    for l in [
        ThinkingLevel::Off,
        ThinkingLevel::Minimal,
        ThinkingLevel::Low,
        ThinkingLevel::Medium,
        ThinkingLevel::High,
        ThinkingLevel::Xhigh,
        ThinkingLevel::Max,
    ] {
        rt(&l);
    }
    golden(&ThinkingLevel::Xhigh, json!("xhigh"));
}

// --- service DTOs ----------------------------------------------------------

#[test]
fn runtime_and_storage_names() {
    golden(&RuntimeKind::ClaudeCode, json!("claude-code"));
    golden(&RuntimeKind::Pi, json!("pi"));
    golden(&RuntimeKind::Generic, json!("generic"));
    assert!(serde_json::from_value::<RuntimeKind>(json!("hermes")).is_err());
    for s in [
        ManifestStorage::Inline,
        ManifestStorage::Registry,
        ManifestStorage::Ephemeral,
    ] {
        rt(&s);
    }
}

#[test]
fn agent_summary_and_detail_round_trip() {
    let s = summary();
    assert!(s.adopted());
    assert!(
        !AgentSummary {
            storage: ManifestStorage::Ephemeral,
            ..s.clone()
        }
        .adopted()
    );
    rt(&s);

    let detail = AgentDetail {
        files_truncated: false,
        summary: s,
        workdir: PathBuf::from("."),
        model: Some(ModelSpec {
            provider: Some("anthropic".into()),
            id: None,
            thinking: Some(ThinkingLevel::Medium),
        }),
        persona_files: vec![PersonaFileRef {
            id: PersonaFileId::new("AGENTS.md"),
            path: "/work/research/AGENTS.md".into(),
            editable: true,
            exists: true,
        }],
        persona_layers: vec![PersonaFileRef {
            id: PersonaFileId::new("../AGENTS.md"),
            path: "/work/AGENTS.md".into(),
            editable: false,
            exists: true,
        }],
        skills: vec![
            AttachedSkill {
                skill: skill("pdf-tools"),
                path: "/work/research/.pi/skills/pdf-tools".into(),
                state: AttachState::Linked {
                    target: "../../lib/pdf-tools".into(),
                },
            },
            AttachedSkill {
                skill: skill("notes"),
                path: "/x".into(),
                state: AttachState::Copied { drift: true },
            },
            AttachedSkill {
                skill: skill("local"),
                path: "/y".into(),
                state: AttachState::Local,
            },
            AttachedSkill {
                skill: skill("gone"),
                path: "/z".into(),
                state: AttachState::Broken {
                    target: "../../lib/gone".into(),
                },
            },
        ],
        config_files: vec![ConfigFileRef {
            id: ConfigFileId::new(".pi/settings.json"),
            path: "/work/research/.pi/settings.json".into(),
            sensitivity: Sensitivity::Normal,
        }],
        files: vec![
            FileEntry {
                path: "AGENTS.md".into(),
                kind: FileKind::File { size: 120 },
                sensitivity: Sensitivity::Normal,
            },
            FileEntry {
                path: ".pi".into(),
                kind: FileKind::Dir,
                sensitivity: Sensitivity::Normal,
            },
            FileEntry {
                path: ".env".into(),
                kind: FileKind::File { size: 9 },
                sensitivity: Sensitivity::Secret,
            },
            FileEntry {
                path: "CLAUDE.md".into(),
                kind: FileKind::Symlink {
                    target: "AGENTS.md".into(),
                },
                sensitivity: Sensitivity::Normal,
            },
        ],
        channels: vec![telegram(), native()],
        secrets: vec![SecretCheck {
            reference: "env:TELEGRAM_BOT_TOKEN_RESEARCH".parse().unwrap(),
            status: SecretStatus::Unknown,
        }],
        manifest_rev: Some(Rev("deadbeef".into())),
    };
    rt(&detail);
}

#[test]
fn attached_skill_golden() {
    golden(
        &AttachedSkill {
            skill: skill("pdf-tools"),
            path: "/a/pdf-tools".into(),
            state: AttachState::Copied { drift: false },
        },
        json!({ "skill": "pdf-tools", "path": "/a/pdf-tools", "state": "copied", "drift": false }),
    );
}

#[test]
fn persona_and_config_docs_round_trip() {
    rt(&PersonaDoc {
        file: PersonaFileId::new("CLAUDE.md"),
        path: "/p/CLAUDE.md".into(),
        text: "# Persona\n\nUnicode ✓ dan \"kutip\".\n".into(),
        rev: Rev("r1".into()),
    });
    rt(&PersonaDoc {
        file: PersonaFileId::new("AGENTS.md"),
        path: "/p/AGENTS.md".into(),
        text: String::new(),
        rev: Rev::absent(),
    });
    rt(&RedactedDoc {
        file: ConfigFileId::new(".claude/settings.json"),
        path: "/p/.claude/settings.json".into(),
        format: DocFormat::Json,
        text: "{\"env\":{\"ANTHROPIC_API_KEY\":\"••••\"}}".into(),
        redacted: vec!["env.ANTHROPIC_API_KEY".into()],
    });
    for f in [
        DocFormat::Json,
        DocFormat::Yaml,
        DocFormat::Toml,
        DocFormat::Markdown,
        DocFormat::Text,
    ] {
        rt(&f);
    }
}

#[test]
fn skills_round_trip() {
    rt(&SkillSummary {
        id: skill("pdf-tools"),
        description: "Extract text from PDFs.".into(),
        path: "/lib/pdf-tools".into(),
        source: SkillSource::Library {
            library: "/lib".into(),
            managed_externally: true,
        },
        issues: vec![issue()],
        used_by: vec![agent("research")],
    });
    rt(&SkillSummary {
        id: skill("local"),
        description: String::new(),
        path: "/a/skills/local".into(),
        source: SkillSource::Agent {
            agent: agent("research"),
        },
        issues: vec![],
        used_by: vec![],
    });
    rt(&AttachMode::Symlink);
    golden(&AttachMode::Copy, json!("copy"));
}

#[test]
fn requests_and_report_round_trip() {
    rt(&CreateAgentRequest {
        name: "Research Agent".into(),
        id: None,
        runtime: RuntimeKind::ClaudeCode,
        parent_dir: "/work".into(),
        persona_template: Some("default".into()),
        skills: vec![skill("pdf-tools")],
        channels: vec![native()],
        model: None,
    });
    rt(&AdoptRequest {
        path: "/home/.pi/agent".into(),
        runtime: RuntimeKind::Pi,
        id: agent("pi-global"),
        name: "Pi".into(),
        storage: ManifestStorage::Registry,
        copy_skills_to: Some("/home/.agents/skills".into()),
    });
    rt(&ScanReport {
        agents: 3,
        skills: 120,
        issues: vec![issue()],
        duration_ms: 42,
    });
    rt(&ScanReport::default());
}

#[test]
fn errors_round_trip_with_stable_codes() {
    let all = vec![
        AgeskError::NotFound {
            what: "agent".into(),
            id: "x".into(),
        },
        AgeskError::Conflict {
            path: "/p/AGENTS.md".into(),
            current_rev: Rev("r2".into()),
        },
        AgeskError::OutsideRoot {
            path: "/etc/passwd".into(),
        },
        AgeskError::ReadOnly {
            path: "/lib/pdf".into(),
            reason: "managed by the skills CLI".into(),
        },
        AgeskError::Invalid {
            issues: vec![issue()],
        },
        AgeskError::Secret {
            path: "/p/.env".into(),
        },
        AgeskError::Io {
            path: "/p".into(),
            cause: "permission denied".into(),
        },
        AgeskError::Unsupported {
            what: "keychain".into(),
        },
        AgeskError::Internal {
            message: "bug".into(),
        },
    ];
    for e in &all {
        rt(e);
        assert!(!e.to_string().is_empty());
    }
    golden(
        &AgeskError::Conflict {
            path: "/p/AGENTS.md".into(),
            current_rev: Rev("r2".into()),
        },
        json!({ "code": "conflict", "path": "/p/AGENTS.md", "current_rev": "r2" }),
    );
    assert_eq!(
        AgeskError::Invalid {
            issues: vec![issue(), issue()]
        }
        .to_string(),
        "invalid: name `pdf` differs from folder `pdf-tools`; name `pdf` differs from folder `pdf-tools`"
    );
}

#[test]
fn settings_round_trip_and_defaults() {
    let s = Settings {
        roots: vec![
            RootSetting {
                path: "~/.claude".into(),
                runtime: None,
                writable: false,
            },
            RootSetting {
                path: "/p".into(),
                runtime: Some(RuntimeKind::Pi),
                writable: true,
            },
        ],
        libraries: vec![LibrarySetting {
            path: "~/.agents/skills".into(),
            writable: false,
        }],
        gateway_env_file: Some("~/.config/agesk-gateway/env".into()),
        keep_versions: 5,
        external_editor: Some("Zed".into()),
    };
    rt(&s);
    let text = toml::to_string(&s).unwrap();
    assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s);
    // An empty file is valid: every field has a default; writable is off unless set.
    let empty: Settings = toml::from_str("[[roots]]\npath = \"/x\"\n").unwrap();
    assert_eq!(empty.keep_versions, 20);
    assert!(!empty.roots[0].writable);
    assert!(empty.libraries.is_empty());
}

#[test]
fn extra_service_types_round_trip() {
    rt(&SkillDoc {
        id: skill("notes"),
        path: "/l/notes/SKILL.md".into(),
        text: "---\nname: notes\n---\n".into(),
        rev: Rev("r1".into()),
        editable: false,
        read_only_reason: Some("managed by the skills CLI".into()),
    });
    rt(&CreateSkillRequest {
        name: skill("new-skill"),
        description: "Does things.".into(),
        library: None,
    });
    rt(&PersonaTemplate {
        id: "blank".into(),
        name: "Blank".into(),
        text: "# {name}\n".into(),
    });
    rt(&FileVersion {
        path: "/d/history/x/1-AGENTS.md".into(),
        saved_at_ms: 1,
    });
    // A skill doc with a bad id is refused.
    let bad = r#"{"id":"Bad Id","path":"/x","text":"","rev":"","editable":true}"#;
    assert!(serde_json::from_str::<SkillDoc>(bad).is_err());
}
