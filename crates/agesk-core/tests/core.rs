//! agesk-core on a copy of `fixtures/`: scanning, manifests, adapters, skills, safe writes,
//! the write boundary, the secret policy and redaction.

use agesk_core::adapter::{Adapters, AgentTemplate, RuntimeAdapter, ScaffoldItem};
use agesk_core::fsops::{History, Writer, read_text, relative_path};
use agesk_core::hash::{hash_dir, rev_of};
use agesk_core::manifest::{self, Manifest};
use agesk_core::redact::{MASK, looks_secret, redact, sensitive_key};
use agesk_core::roots::{Root, Roots};
use agesk_core::scan::{ScanConfig, scan, slugify};
use agesk_core::secret_policy::{is_secret_path, viewable_format};
use agesk_core::{envfile, lockfile, skill, validate};
use agesk_protocol::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

// --- harness ---------------------------------------------------------------

/// A copy of `fixtures/` in a temp folder (symlinks copied as symlinks).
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
        Self { _tmp: tmp, base }
    }
    fn p(&self, rel: &str) -> PathBuf {
        self.base.join(rel)
    }
    fn home(&self) -> PathBuf {
        self.p("home")
    }
    fn data(&self) -> PathBuf {
        self.p("data")
    }
    fn adapters(&self) -> Adapters {
        Adapters::defaults(&self.home())
    }
    /// Projects and the library writable; the global runtime folders read-only.
    fn roots(&self) -> Roots {
        Roots::new(
            vec![
                Root {
                    path: self.p("home/.claude"),
                    runtime: None,
                    writable: false,
                },
                Root {
                    path: self.p("home/.pi/agent"),
                    runtime: None,
                    writable: false,
                },
                Root {
                    path: self.p("home/.agents/skills"),
                    runtime: None,
                    writable: true,
                },
                Root {
                    path: self.p("projects"),
                    runtime: None,
                    writable: true,
                },
            ],
            &self.data(),
        )
        .unwrap()
    }
    fn writer(&self) -> Writer {
        Writer::new(self.roots(), 3)
    }
    fn scan(&self) -> Vec<agesk_core::scan::Discovered> {
        let roots = self.roots();
        let adapters = self.adapters();
        let cfg = ScanConfig {
            roots: &roots,
            adapters: &adapters,
            registry_dir: self.data().join("agents"),
        };
        let r = scan(&cfg);
        assert!(
            r.issues.is_empty(),
            "unexpected scan issues: {:?}",
            r.issues
        );
        r.agents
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

fn find<'a>(
    agents: &'a [agesk_core::scan::Discovered],
    id: &str,
) -> &'a agesk_core::scan::Discovered {
    agents
        .iter()
        .find(|a| a.id.as_str() == id)
        .unwrap_or_else(|| {
            panic!(
                "no agent {id}; found {:?}",
                agents.iter().map(|a| a.id.as_str()).collect::<Vec<_>>()
            )
        })
}

fn codes(issues: &[Issue]) -> Vec<&str> {
    issues.iter().map(|i| i.code.as_str()).collect()
}

// --- scan ------------------------------------------------------------------

#[test]
fn scan_finds_every_agent_kind() {
    let fx = Fx::new();
    let agents = fx.scan();
    let mut ids: Vec<&str> = agents.iter().map(|a| a.id.as_str()).collect();
    ids.sort();
    assert_eq!(
        ids,
        [
            "broken",
            "claude-code-global",
            "pi-global",
            "plain",
            "research",
            "webapp"
        ]
    );

    let research = find(&agents, "research");
    assert_eq!(
        (research.runtime, research.storage),
        (RuntimeKind::Pi, ManifestStorage::Inline)
    );
    assert_eq!(research.name, "Research Agent");
    assert!(research.writable);
    assert!(research.manifest_rev.is_some());

    let webapp = find(&agents, "webapp");
    assert_eq!(
        (webapp.runtime, webapp.storage),
        (RuntimeKind::ClaudeCode, ManifestStorage::Ephemeral)
    );
    assert!(!webapp.summary().adopted());

    let claude = find(&agents, "claude-code-global");
    assert_eq!(claude.name, "Claude Code (global)");
    assert!(!claude.writable, "the global folder's root is read-only");
    assert_eq!(find(&agents, "pi-global").runtime, RuntimeKind::Pi);
    assert_eq!(find(&agents, "plain").runtime, RuntimeKind::Generic);
}

#[test]
fn scan_does_not_follow_symlinks_out_of_a_root() {
    let fx = Fx::new();
    let agents = fx.scan();
    assert!(agents.iter().all(|a| !a.path.ends_with("escape")));
    // The projects folder's own AGENTS.md is a parent layer, not an agent.
    assert!(agents.iter().all(|a| a.path != fx.p("projects")));
}

#[test]
fn broken_manifest_is_listed_with_its_error() {
    let fx = Fx::new();
    let agents = fx.scan();
    let broken = find(&agents, "broken");
    assert_eq!(broken.storage, ManifestStorage::Inline);
    assert!(broken.manifest.is_none());
    assert_eq!(codes(&broken.issues), [issue_code::MANIFEST_PARSE]);
    assert!(
        broken.issues[0]
            .path
            .as_ref()
            .unwrap()
            .ends_with("broken/agent.toml")
    );
}

#[test]
fn registry_manifests_and_duplicate_ids() {
    let fx = Fx::new();
    let mut m = Manifest::new(
        AgentId::new("pi-main").unwrap(),
        "Pi (main)",
        RuntimeKind::Pi,
    );
    m.path = Some(fx.p("home/.pi/agent"));
    fs::create_dir_all(fx.data().join("agents")).unwrap();
    fs::write(fx.data().join("agents/pi-main.toml"), manifest::render(&m)).unwrap();

    let agents = fx.scan();
    let pi = find(&agents, "pi-main");
    assert_eq!(pi.storage, ManifestStorage::Registry);
    assert_eq!(pi.path, fx.p("home/.pi/agent"));
    assert!(
        agents.iter().all(|a| a.id.as_str() != "pi-global"),
        "the registry agent replaces the derived one"
    );

    // Same id in an inline manifest elsewhere.
    let dup = Manifest::new(
        AgentId::new("pi-main").unwrap(),
        "Plain",
        RuntimeKind::Generic,
    );
    fs::write(fx.p("projects/plain/agent.toml"), manifest::render(&dup)).unwrap();
    let agents = fx.scan();
    let dups: Vec<_> = agents
        .iter()
        .filter(|a| a.id.as_str() == "pi-main")
        .collect();
    assert_eq!(dups.len(), 2);
    for a in dups {
        assert!(
            codes(&a.issues).contains(&issue_code::DUPLICATE_AGENT_ID),
            "{a:?}"
        );
    }
}

#[test]
fn registry_manifest_outside_roots_is_refused() {
    let fx = Fx::new();
    let mut m = Manifest::new(
        AgentId::new("outside").unwrap(),
        "Outside",
        RuntimeKind::Generic,
    );
    m.path = Some(fx.p("home"));
    fs::create_dir_all(fx.data().join("agents")).unwrap();
    fs::write(fx.data().join("agents/outside.toml"), manifest::render(&m)).unwrap();
    let roots = fx.roots();
    let adapters = fx.adapters();
    let r = scan(&ScanConfig {
        roots: &roots,
        adapters: &adapters,
        registry_dir: fx.data().join("agents"),
    });
    assert_eq!(codes(&r.issues), [issue_code::MANIFEST_SCHEMA]);
    assert!(r.agents.iter().all(|a| a.id.as_str() != "outside"));
}

#[test]
fn derived_ids_never_collide() {
    assert_eq!(slugify("Research Agent"), "research-agent");
    assert_eq!(slugify(".claude"), "claude");
    assert_eq!(slugify("  ---  "), "agent");
    assert_eq!(slugify(&"x".repeat(100)).len(), 64);

    let fx = Fx::new();
    // A folder whose derived id equals an existing manifest id. (Not `Research`: macOS
    // file systems are usually case-insensitive, so that is the same folder.)
    fs::create_dir_all(fx.p("projects/research-2")).unwrap(); // empty: not an agent, id stays free
    fs::create_dir_all(fx.p("projects/research!")).unwrap();
    fs::write(fx.p("projects/research!/persona.md"), "# x").unwrap();
    let agents = fx.scan();
    let derived = agents
        .iter()
        .find(|a| a.path.ends_with("research!"))
        .unwrap();
    assert_eq!(derived.id.as_str(), "research-2");
}

// --- manifests -------------------------------------------------------------

#[test]
fn manifest_parses_known_and_unknown_keys() {
    let fx = Fx::new();
    let path = fx.p("projects/research/agent.toml");
    let m = manifest::parse(&fs::read_to_string(&path).unwrap(), &path).unwrap();
    assert_eq!(m.id.as_str(), "research");
    assert_eq!(
        m.model.as_ref().unwrap().thinking,
        Some(ThinkingLevel::Medium)
    );
    assert_eq!(m.channels.len(), 2);
    assert_eq!(m.extra.get("color").and_then(|v| v.as_str()), Some("teal"));
}

#[test]
fn manifest_update_keeps_comments_and_unknown_keys() {
    let fx = Fx::new();
    let path = fx.p("projects/research/agent.toml");
    let text = fs::read_to_string(&path).unwrap();
    let mut m = manifest::parse(&text, &path).unwrap();
    m.name = "Researcher".into();
    if let ChannelBinding::Telegram(t) = &mut m.channels[0] {
        t.enabled = true;
        t.allowed_user_ids.push(42);
    }
    let out = manifest::update(&text, &m, &path).unwrap();

    for kept in [
        "# Research agent, edited by hand.",
        "# shown in the sidebar",
        "color = \"teal\"",
        "# a key agesk does not know",
        "# Telegram bot for this agent only.",
        "model = { provider = \"anthropic\", thinking = \"medium\" }",
    ] {
        assert!(out.contains(kept), "lost {kept:?}:\n{out}");
    }
    assert!(out.contains("name = \"Researcher\""), "{out}");
    assert!(out.contains("enabled = true"), "{out}");
    assert_eq!(manifest::parse(&out, &path).unwrap(), m, "round trip");

    // Nothing changed: the text is identical.
    let same = manifest::parse(&text, &path).unwrap();
    assert_eq!(manifest::update(&text, &same, &path).unwrap(), text);
}

#[test]
fn manifest_update_rebuilds_channels_when_their_shape_changes() {
    let fx = Fx::new();
    let path = fx.p("projects/research/agent.toml");
    let text = fs::read_to_string(&path).unwrap();
    let mut m = manifest::parse(&text, &path).unwrap();
    m.channels.remove(0);
    let out = manifest::update(&text, &m, &path).unwrap();
    assert_eq!(manifest::parse(&out, &path).unwrap(), m);
    assert!(out.contains("color = \"teal\""));
    m.channels.clear();
    let out = manifest::update(&text, &m, &path).unwrap();
    assert!(!out.contains("[[channels]]"));
    assert_eq!(manifest::parse(&out, &path).unwrap(), m);
}

#[test]
fn manifest_render_round_trips() {
    let mut m = Manifest::new(
        AgentId::new("new-agent").unwrap(),
        "New \"Agent\"",
        RuntimeKind::ClaudeCode,
    );
    m.workdir = PathBuf::from("src");
    m.persona = vec!["CLAUDE.md".into()];
    m.model = Some(ModelSpec {
        provider: None,
        id: Some("claude-sonnet-5-5".into()),
        thinking: None,
    });
    m.channels = vec![ChannelBinding::Native(NativeChannel {
        enabled: true,
        allowed_clients: vec!["my-macbook".into()],
        extra: Default::default(),
    })];
    m.extra
        .insert("color".into(), toml::Value::String("red".into()));
    let text = manifest::render(&m);
    assert_eq!(manifest::parse(&text, Path::new("x")).unwrap(), m, "{text}");
}

#[test]
fn manifest_rejects_bad_input() {
    let p = Path::new("agent.toml");
    let check = |text: &str, code: &str| {
        let e = manifest::parse(text, p).unwrap_err();
        assert_eq!(e.code, code, "{text}: {e:?}");
    };
    check(
        "schema = 1\nid = \"x\"\nname = \"x",
        issue_code::MANIFEST_PARSE,
    );
    check(
        "id = \"x\"\nname = \"x\"\nruntime = \"pi\"",
        issue_code::MANIFEST_SCHEMA,
    );
    check(
        "schema = 2\nid = \"x\"\nname = \"x\"\nruntime = \"pi\"",
        issue_code::MANIFEST_SCHEMA,
    );
    check(
        "schema = 1\nid = \"Bad Id\"\nname = \"x\"\nruntime = \"pi\"",
        issue_code::MANIFEST_PARSE,
    );
    check(
        "schema = 1\nid = \"x\"\nname = \"x\"\nruntime = \"hermes\"",
        issue_code::MANIFEST_PARSE,
    );
    check(
        "schema = 1\nid = \"x\"\nname = \"x\"\nruntime = \"pi\"\nworkdir = \"../up\"",
        issue_code::MANIFEST_PARSE,
    );
    check(
        "schema = 1\nid = \"x\"\nname = \"x\"\nruntime = \"pi\"\npersona = [\"/etc/passwd\"]",
        issue_code::MANIFEST_PARSE,
    );
    check(
        "schema = 1\nid = \"x\"\nname = \"x\"\nruntime = \"pi\"\n[[channels]]\nkind = \"telegram\"\nbot_token = \"123:raw\"",
        issue_code::MANIFEST_PARSE,
    );
}

// --- adapters --------------------------------------------------------------

#[test]
fn pi_adapter_layouts_and_layers() {
    let fx = Fx::new();
    let a = fx.adapters();
    let global = a.pi.persona_files(&fx.p("home/.pi/agent"));
    assert_eq!(
        global.iter().map(|c| c.rel.as_str()).collect::<Vec<_>>(),
        ["AGENTS.md", "SYSTEM.md"]
    );

    let research = fx.p("projects/research");
    let files = a.pi.persona_files(&research);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].rel, "AGENTS.md");
    assert!(files[0].exists);

    let layers = a.pi.persona_layers(&research, &research);
    assert_eq!(
        layers,
        [fx.p("home/.pi/agent/AGENTS.md"), fx.p("projects/AGENTS.md")]
    );

    assert_eq!(
        a.pi.skills_dirs(&research),
        [research.join(".pi/skills"), research.join(".agents/skills")]
    );
    assert_eq!(
        a.pi.config_files(&research),
        [research.join(".pi/settings.json")]
    );
    let gcfg = a.pi.config_files(&fx.p("home/.pi/agent"));
    assert!(
        gcfg.iter().all(|p| !p.ends_with("auth.json")),
        "auth.json is never a config file"
    );
}

#[test]
fn claude_adapter_layouts_and_layers() {
    let fx = Fx::new();
    let a = fx.adapters();
    let webapp = fx.p("projects/webapp");
    let files = a.claude_code.persona_files(&webapp);
    assert_eq!(
        files.iter().map(|c| c.rel.as_str()).collect::<Vec<_>>(),
        ["CLAUDE.md"]
    );
    // projects/AGENTS.md is Pi's, not Claude's: only the global CLAUDE.md is a layer.
    assert_eq!(
        a.claude_code.persona_layers(&webapp, &webapp),
        [fx.p("home/.claude/CLAUDE.md")]
    );
    assert_eq!(
        a.claude_code.config_files(&webapp),
        [webapp.join(".claude/settings.json")]
    );
    assert!(a.claude_code.is_global(&fx.p("home/.claude")));
}

#[test]
fn persona_override_and_missing_defaults() {
    let fx = Fx::new();
    let a = fx.adapters();
    let r = fx.p("projects/research");
    fs::write(r.join("AGENTS.override.md"), "# override").unwrap();
    assert_eq!(a.pi.persona_files(&r)[0].rel, "AGENTS.override.md");

    let empty = fx.p("projects/empty");
    fs::create_dir_all(&empty).unwrap();
    let f = a.pi.persona_files(&empty);
    assert_eq!((f[0].rel.as_str(), f[0].exists), ("AGENTS.md", false));
    let f = a.claude_code.persona_files(&empty);
    assert_eq!((f[0].rel.as_str(), f[0].exists), ("CLAUDE.md", false));
}

#[test]
fn detection_and_scaffold_plans() {
    let fx = Fx::new();
    let a = fx.adapters();
    assert_eq!(
        a.detect(&fx.p("projects/plain"), None),
        Some(RuntimeKind::Generic)
    );
    assert_eq!(
        a.detect(&fx.p("projects/webapp"), None),
        Some(RuntimeKind::ClaudeCode)
    );
    assert_eq!(
        a.detect(&fx.p("projects/webapp"), Some(RuntimeKind::Pi)),
        Some(RuntimeKind::Pi)
    );
    assert_eq!(
        a.detect(&fx.p("projects/broken"), None),
        Some(RuntimeKind::Generic)
    );

    let dir = fx.p("projects/new");
    let plan = a.pi.scaffold_plan(
        &dir,
        &AgentTemplate {
            name: "New".into(),
            persona: None,
        },
    );
    assert_eq!(plan[0], ScaffoldItem::Dir(dir.clone()));
    assert!(
        matches!(&plan[1], ScaffoldItem::File { path, text } if path == &dir.join("AGENTS.md") && text.contains("# New"))
    );
    assert_eq!(plan[2], ScaffoldItem::Dir(dir.join(".pi/skills")));
    assert!(!dir.exists(), "a plan writes nothing");
}

// --- skills ----------------------------------------------------------------

fn library_skills(fx: &Fx) -> Vec<skill::SkillDir> {
    skill::discover(&fx.p("home/.agents/skills"), false, 1)
        .iter()
        .map(|d| skill::load(d).unwrap())
        .collect()
}

#[test]
fn skills_parse_and_validate() {
    let fx = Fx::new();
    let skills = library_skills(&fx);
    let by = |folder: &str| skills.iter().find(|s| s.folder_name == folder).unwrap();

    let pdf = by("pdf-tools");
    assert!(pdf.issues.is_empty(), "{:?}", pdf.issues);
    assert!(
        pdf.frontmatter
            .description
            .as_deref()
            .unwrap()
            .starts_with("Extract text")
    );

    let notes = by("notes");
    assert_eq!(
        notes.frontmatter.description.as_deref().unwrap().trim(),
        "Keep structured notes for the user. Use when asked to remember something."
    );

    // Not YAML, and not readable line by line either (no description): an error.
    let bad = by("bad-frontmatter");
    assert_eq!(codes(&bad.issues), [issue_code::SKILL_FRONTMATTER_PARSE]);
    assert_eq!(bad.issues[0].severity, Severity::Error);
    assert_eq!(
        codes(&by("no-frontmatter").issues),
        [issue_code::SKILL_NO_FRONTMATTER]
    );
    assert_eq!(
        codes(&by("wrong-name").issues),
        [
            issue_code::SKILL_NAME_INVALID,
            issue_code::SKILL_NAME_FOLDER_MISMATCH,
            issue_code::SKILL_DESCRIPTION_MISSING
        ]
    );
    let copy = by("notes-copy");
    assert_eq!(
        codes(&copy.issues),
        [issue_code::SKILL_NAME_FOLDER_MISMATCH]
    );
    assert_eq!(copy.issues[0].severity, Severity::Warning);
    assert_eq!(copy.name(), "notes");
}

#[test]
fn skill_description_limit() {
    let p = Path::new("x/SKILL.md");
    let fm = skill::Frontmatter {
        name: Some("x".into()),
        description: Some("é".repeat(1024)),
    };
    assert!(skill::validate(&fm, "x", p).is_empty());
    let fm = skill::Frontmatter {
        name: Some("x".into()),
        description: Some("é".repeat(1025)),
    };
    assert_eq!(
        codes(&skill::validate(&fm, "x", p)),
        [issue_code::SKILL_DESCRIPTION_TOO_LONG]
    );
    let e = skill::parse_frontmatter("---\nname: [1]\n---\n", p).unwrap_err();
    assert_eq!(e.code, issue_code::SKILL_FRONTMATTER_PARSE);
    let template = skill::template("my-skill", "Does: things #1");
    let (fm, warning) = skill::parse_frontmatter(&template, p).unwrap();
    assert!(warning.is_none(), "the template writes strict YAML");
    assert_eq!(fm.description.as_deref(), Some("Does: things #1"));
    assert!(skill::validate(&fm, "my-skill", p).is_empty());
}

#[test]
fn unquoted_colons_are_read_leniently_with_a_warning() {
    let p = Path::new("build/SKILL.md");
    let text = "---\nname: build\ndescription: Implement one ticket: failing test, minimal pass\n  and refactor.\n---\n# build\n";
    let (fm, warning) = skill::parse_frontmatter(text, p).unwrap();
    assert_eq!(fm.name.as_deref(), Some("build"));
    assert_eq!(
        fm.description.as_deref(),
        Some("Implement one ticket: failing test, minimal pass and refactor.")
    );
    let w = warning.expect("a warning");
    assert_eq!(
        (w.severity, w.code.as_str()),
        (Severity::Warning, issue_code::SKILL_FRONTMATTER_PARSE)
    );
    assert!(w.message.contains("Quote the values"));
    // Without a readable description it stays an error.
    let e = skill::parse_frontmatter("---\nname: x: y\n---\n", p).unwrap_err();
    assert_eq!(e.severity, Severity::Error);
}

#[test]
fn duplicate_skills_ignore_links_to_the_same_folder() {
    let fx = Fx::new();
    let mut all = library_skills(&fx);
    let research = skill::discover(&fx.p("projects/research/.pi/skills"), true, 4);
    assert_eq!(research.len(), 1, "the symlinked skill is discovered");
    all.extend(research.iter().map(|d| skill::load(d).unwrap()));

    let issues = skill::duplicates(&all);
    assert!(!issues.is_empty());
    assert!(issues.iter().all(|i| i.code == issue_code::SKILL_DUPLICATE));
    assert!(issues[0].message.contains("notes-copy"));

    // Without notes-copy, the library skill and the link to it are one skill.
    all.retain(|s| s.folder_name != "notes-copy");
    assert!(skill::duplicates(&all).is_empty());
}

#[test]
fn discovery_follows_symlinks_once_and_recurses_for_pi() {
    let fx = Fx::new();
    let r = fx.p("projects/research/.pi/skills");
    fs::create_dir_all(r.join("group/inner")).unwrap();
    fs::write(
        r.join("group/inner/SKILL.md"),
        skill::template("inner", "Nested skill."),
    )
    .unwrap();
    std::os::unix::fs::symlink("notes", r.join("notes-again")).unwrap();
    let found = skill::discover(&r, true, 4);
    let names: Vec<String> = found
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        ["inner", "notes"],
        "nested found, second link to the same folder skipped"
    );
    assert_eq!(skill::discover(&r, false, 4).len(), 1);
}

#[test]
fn lock_file_lists_managed_skills() {
    let fx = Fx::new();
    let lib = fx.p("home/.agents/skills");
    let lock = lockfile::lock_path_for(&lib).unwrap();
    let managed = lockfile::managed_skills(&lock).unwrap();
    assert_eq!(managed.into_iter().collect::<Vec<_>>(), ["pdf-tools"]);
    assert!(
        lockfile::managed_skills(&fx.p("nope.json"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn attach_states() {
    let fx = Fx::new();
    let libs = vec![fx.p("home/.agents/skills")];
    assert!(matches!(
        skill::attach_state(&fx.p("projects/research/.pi/skills/notes"), &libs),
        AttachState::Linked { .. }
    ));
    assert_eq!(
        skill::attach_state(&fx.p("projects/webapp/.claude/skills/notes"), &libs),
        AttachState::Copied { drift: true }
    );
    assert_eq!(
        skill::attach_state(&fx.p("home/.claude/skills/local-only"), &libs),
        AttachState::Local
    );

    let gone = fx.p("projects/research/.pi/skills/gone");
    std::os::unix::fs::symlink("../../../../home/.agents/skills/gone", &gone).unwrap();
    assert!(matches!(
        skill::attach_state(&gone, &libs),
        AttachState::Broken { .. }
    ));
    assert_eq!(
        skill::broken_links(&fx.p("projects/research/.pi/skills")).len(),
        1
    );

    // A faithful copy does not drift.
    let w = fx.writer();
    let copy = w
        .copy_dir(
            &fx.p("home/.agents/skills/pdf-tools"),
            &fx.p("projects/plain/skills/pdf-tools"),
        )
        .unwrap();
    assert_eq!(
        skill::attach_state(&copy, &libs),
        AttachState::Copied { drift: false }
    );
}

// --- safe writes -------------------------------------------------------------

#[test]
fn writing_through_a_persona_symlink_keeps_the_link() {
    let fx = Fx::new();
    let w = fx.writer();
    let link = fx.p("projects/webapp/CLAUDE.md");
    let (old, rev) = read_text(&link).unwrap().unwrap();
    let new_rev = w.write_text(&link, "# Webapp v2\n", &rev).unwrap();
    assert_eq!(new_rev, rev_of(b"# Webapp v2\n"));

    assert!(
        link.symlink_metadata().unwrap().file_type().is_symlink(),
        "still a symlink"
    );
    assert_eq!(fs::read_link(&link).unwrap(), PathBuf::from("AGENTS.md"));
    assert_eq!(
        fs::read_to_string(fx.p("projects/webapp/AGENTS.md")).unwrap(),
        "# Webapp v2\n"
    );

    let target = fx.p("projects/webapp/AGENTS.md");
    let versions = w.history.versions(&target).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(fs::read_to_string(&versions[0]).unwrap(), old);
    assert!(
        versions[0].starts_with(fx.data().join("history")),
        "backups live in the data folder"
    );
    assert!(
        !fx.p("projects/webapp/.agesk").exists(),
        "nothing is written into the root besides the file"
    );
    // No temp file left behind.
    let leftovers: Vec<_> = fs::read_dir(fx.p("projects/webapp"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains("agesk-tmp"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn stale_revisions_conflict() {
    let fx = Fx::new();
    let w = fx.writer();
    let path = fx.p("projects/research/AGENTS.md");
    let (_, rev) = read_text(&path).unwrap().unwrap();
    fs::write(&path, "changed by someone else").unwrap();
    match w.write_text(&path, "mine", &rev) {
        Err(AgeskError::Conflict { current_rev, .. }) => {
            assert_eq!(current_rev, rev_of(b"changed by someone else"))
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "changed by someone else",
        "nothing overwritten"
    );

    // Creating a file needs the absent revision.
    let new = fx.p("projects/research/.pi/SYSTEM.md");
    assert!(matches!(
        w.write_text(&new, "x", &rev),
        Err(AgeskError::Conflict { .. })
    ));
    w.write_text(&new, "You are research.", &Rev::absent())
        .unwrap();
    assert!(matches!(
        w.write_text(&new, "again", &Rev::absent()),
        Err(AgeskError::Conflict { .. })
    ));
}

#[test]
fn writes_keep_permissions() {
    let fx = Fx::new();
    let w = fx.writer();
    let path = fx.p("projects/research/AGENTS.md");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let (_, rev) = read_text(&path).unwrap().unwrap();
    w.write_text(&path, "private", &rev).unwrap();
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn history_keeps_the_newest_versions() {
    let fx = Fx::new();
    let w = fx.writer(); // keeps 3
    let path = fx.p("projects/plain/persona.md");
    for i in 0..6 {
        let (_, rev) = read_text(&path).unwrap().unwrap();
        w.write_text(&path, &format!("v{i}"), &rev).unwrap();
    }
    let versions = w.history.versions(&path).unwrap();
    assert_eq!(versions.len(), 3);
    assert_eq!(
        fs::read_to_string(&versions[0]).unwrap(),
        "v4",
        "newest first"
    );
    let h = History::new(fx.data().join("h2"), 0);
    h.backup(&path, b"a").unwrap();
    h.backup(&path, b"b").unwrap();
    assert_eq!(h.versions(&path).unwrap().len(), 1, "keep is at least 1");
}

// --- the write boundary -------------------------------------------------------

#[test]
fn traversal_and_outside_paths_are_refused() {
    let fx = Fx::new();
    let w = fx.writer();
    let r = |p: PathBuf| w.write_text(&p, "x", &Rev::absent());

    assert!(matches!(
        r(fx.p("projects/../home/evil.md")),
        Err(AgeskError::OutsideRoot { .. })
    ));
    assert!(matches!(
        r(PathBuf::from("relative/file.md")),
        Err(AgeskError::OutsideRoot { .. })
    ));
    assert!(matches!(
        r(fx.p("home/notes.md")),
        Err(AgeskError::OutsideRoot { .. })
    ));
    assert!(matches!(
        r(fx.base.join("../outside.md")),
        Err(AgeskError::OutsideRoot { .. })
    ));

    // Through a symlink in a writable root that leads into a read-only root.
    let (_, rev) = read_text(&fx.p("home/.claude/CLAUDE.md")).unwrap().unwrap();
    assert!(matches!(
        w.write_text(&fx.p("projects/escape/.claude/CLAUDE.md"), "x", &rev),
        Err(AgeskError::ReadOnly { .. })
    ));
    // Through a symlink that leads outside every root.
    let outside = fx.p("outside.txt");
    fs::write(&outside, "keep").unwrap();
    std::os::unix::fs::symlink(&outside, fx.p("projects/research/evil.md")).unwrap();
    assert!(matches!(
        w.write_text(&fx.p("projects/research/evil.md"), "x", &rev_of(b"keep")),
        Err(AgeskError::OutsideRoot { .. })
    ));
    assert_eq!(fs::read_to_string(&outside).unwrap(), "keep");

    // A read-only root.
    let (_, rev) = read_text(&fx.p("home/.claude/CLAUDE.md")).unwrap().unwrap();
    assert!(matches!(
        w.write_text(&fx.p("home/.claude/CLAUDE.md"), "x", &rev),
        Err(AgeskError::ReadOnly { .. })
    ));

    // A dangling symlink is never written through (it could create a file anywhere).
    std::os::unix::fs::symlink(
        fx.p("home/new-file.md"),
        fx.p("projects/research/dangling.md"),
    )
    .unwrap();
    assert!(matches!(
        w.write_text(&fx.p("projects/research/dangling.md"), "x", &Rev::absent()),
        Err(AgeskError::Io { .. })
    ));
    assert!(!fx.p("home/new-file.md").exists());
    // ...nor used as a folder on the way.
    std::os::unix::fs::symlink(fx.p("home/new-dir"), fx.p("projects/research/dangling-dir"))
        .unwrap();
    assert!(
        w.write_text(
            &fx.p("projects/research/dangling-dir/x.md"),
            "x",
            &Rev::absent()
        )
        .is_err()
    );
    assert!(!fx.p("home/new-dir").exists());
}

#[test]
fn the_data_folder_is_writable() {
    let fx = Fx::new();
    let w = fx.writer();
    w.write_text(
        &fx.data().join("agents/x.toml"),
        "schema = 1",
        &Rev::absent(),
    )
    .unwrap();
}

#[test]
fn symlinks_copies_and_trash() {
    let fx = Fx::new();
    let w = fx.writer();
    let lib = fx.p("home/.agents/skills/pdf-tools");
    let link = fx.p("projects/webapp/.claude/skills/pdf-tools");
    w.symlink_relative(&link, &lib).unwrap();
    assert_eq!(
        fs::read_link(&link).unwrap(),
        PathBuf::from("../../../../home/.agents/skills/pdf-tools")
    );
    assert_eq!(link.canonicalize().unwrap(), lib);
    assert!(
        w.symlink_relative(&link, &lib).is_err(),
        "never replaces an existing entry"
    );

    w.remove_symlink(&link).unwrap();
    assert!(link.symlink_metadata().is_err());
    assert!(lib.join("SKILL.md").is_file(), "the target stays");
    assert!(
        w.remove_symlink(&fx.p("projects/webapp/.claude/skills/notes"))
            .is_err(),
        "only symlinks"
    );

    // Links can only be created inside the boundary.
    assert!(matches!(
        w.symlink_relative(&fx.p("home/.claude/skills/x"), &lib),
        Err(AgeskError::ReadOnly { .. })
    ));

    let copied = w
        .copy_dir(
            &fx.p("projects/webapp/.claude/skills/notes"),
            &fx.p("projects/plain/skills/notes"),
        )
        .unwrap();
    assert_eq!(
        hash_dir(&copied).unwrap(),
        hash_dir(&fx.p("projects/webapp/.claude/skills/notes")).unwrap()
    );
    let trashed = w.trash(&copied).unwrap();
    assert!(!copied.exists());
    assert!(trashed.starts_with(fx.data().join("trash")));
    assert!(trashed.join("SKILL.md").is_file());
}

#[test]
fn relative_paths() {
    assert_eq!(
        relative_path(Path::new("/a/b/c"), Path::new("/a/x/y")),
        PathBuf::from("../../x/y")
    );
    assert_eq!(
        relative_path(Path::new("/a"), Path::new("/a/b")),
        PathBuf::from("b")
    );
    assert_eq!(
        relative_path(Path::new("/a/b"), Path::new("/a/b")),
        PathBuf::from(".")
    );
}

#[test]
fn folder_fingerprints_ignore_ds_store() {
    let fx = Fx::new();
    let d = fx.p("home/.agents/skills/notes");
    let before = hash_dir(&d).unwrap();
    fs::write(d.join(".DS_Store"), "x").unwrap();
    assert_eq!(hash_dir(&d).unwrap(), before);
    fs::write(d.join("helper.txt"), "changed").unwrap();
    assert_ne!(hash_dir(&d).unwrap(), before);
}

// --- secret policy and redaction ---------------------------------------------

#[test]
fn secret_paths() {
    for secret in [
        ".env",
        ".env.local",
        "prod.env",
        "auth.json",
        "auth.json.bak-1",
        "remote-creds.txt",
        "my_secret.md",
        "bot-token.txt",
        "id_rsa",
        "cert.pem",
        "state.db",
        "state.db-wal",
        "x.sqlite",
        "sessions/a.jsonl",
        "mcp-oauth/server.json",
        "pairing/x",
        ".pi-gateway/config.yaml",
        ".netrc",
    ] {
        assert!(is_secret_path(Path::new(secret)), "{secret}");
    }
    for normal in [
        "AGENTS.md",
        "CLAUDE.md",
        "settings.json",
        "models.json",
        "skills/notes/SKILL.md",
        "config.yaml",
        "environment.md",
    ] {
        assert!(!is_secret_path(Path::new(normal)), "{normal}");
    }
    assert_eq!(
        viewable_format(Path::new("a.md")),
        Some(DocFormat::Markdown)
    );
    assert_eq!(viewable_format(Path::new("a.yml")), Some(DocFormat::Yaml));
    assert_eq!(viewable_format(Path::new("auth.json")), None);
    assert_eq!(viewable_format(Path::new("binary.png")), None);
}

#[test]
fn sensitive_keys_and_values() {
    for k in [
        "token",
        "bot_token",
        "apiKey",
        "ANTHROPIC_API_KEY",
        "password",
        "client-secret",
        "Authorization",
        "oauth_state",
        "accessKeyId",
    ] {
        assert!(sensitive_key(k), "{k}");
    }
    for k in [
        "theme",
        "keybindings",
        "author",
        "monkey",
        "model",
        "allowed_user_ids",
        "permissions",
        "baseUrl",
        "maxTokens",
        "maxTokensField",
    ] {
        assert!(!sensitive_key(k), "{k}");
    }
    assert!(looks_secret("sk-ant-api03-abcdefghijklmnop"));
    assert!(looks_secret("ghp_abcdefghijklmnopqrstuvwxyz0123456789"));
    assert!(looks_secret("123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"));
    assert!(looks_secret(
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"
    ));
    assert!(!looks_secret("env:TELEGRAM_BOT_TOKEN"));
    assert!(!looks_secret("https://example.invalid"));
    assert!(!looks_secret("12:30"));
}

#[test]
fn json_configs_are_redacted() {
    let fx = Fx::new();
    let text = fs::read_to_string(fx.p("home/.claude/settings.json")).unwrap();
    let (out, hits) = redact(DocFormat::Json, &text);
    assert!(!out.contains("DUMMY_NOT_A_SECRET"), "{out}");
    assert!(
        !out.contains("example.invalid"),
        "every env value is redacted: {out}"
    );
    assert!(out.contains("\"theme\": \"dark\""));
    assert!(out.contains("Bash(ls:*)"));
    assert!(
        hits.contains(&"env.GH_PAT".to_owned())
            && hits.contains(&"env.ANTHROPIC_BASE_URL".to_owned()),
        "{hits:?}"
    );

    let text = fs::read_to_string(fx.p("home/.pi/agent/models.json")).unwrap();
    let (out, hits) = redact(DocFormat::Json, &text);
    assert!(!out.contains("sk-test"), "{out}");
    assert!(out.contains("http://localhost:8080/v1"));
    assert_eq!(hits, ["providers.local.apiKey"]);
}

#[test]
fn jsonc_falls_back_to_line_redaction() {
    let text =
        "{\n  // comment\n  \"apiKey\": \"sk-abcdefghijklmnop\",\n  \"theme\": \"dark\"\n}\n";
    let (out, hits) = redact(DocFormat::Json, text);
    assert!(!out.contains("sk-abc"), "{out}");
    assert!(out.contains("// comment") && out.contains("\"theme\": \"dark\""));
    assert_eq!(hits, ["apiKey"]);
}

#[test]
fn toml_is_redacted_in_place() {
    let text = "# keep me\nname = \"a\"\napi_key = \"sk-abcdefghijklmnop\"  # inline\nbot_token = \"env:BOT\"\n[env]\nHOME_URL = \"x\"\n[[servers]]\npassword = 123\nhost = \"h\"\n";
    let (out, hits) = redact(DocFormat::Toml, text);
    assert!(
        out.contains("# keep me") && out.contains("# inline"),
        "{out}"
    );
    assert!(
        out.contains("bot_token = \"env:BOT\""),
        "references are not secrets"
    );
    assert!(
        !out.contains("sk-abc") && !out.contains("123") && !out.contains("HOME_URL = \"x\""),
        "{out}"
    );
    assert!(out.contains("host = \"h\""));
    assert_eq!(hits, ["api_key", "env.HOME_URL", "servers.0.password"]);
}

#[test]
fn yaml_is_redacted_line_by_line() {
    let text = "\
model: claude
discord:
  enabled: true
  token: abcdefghijklmnopqrstuvwxyz
  channels:
    - general
env:
  OPENAI_KEY: sk-abcdefghijklmnop
  OTHER: plain-but-under-env
private_key: |
  -----BEGIN KEY-----
  AAAA
next: visible
list_of_tokens:
  - one
note: \"123456789:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw\"
";
    let (out, hits) = redact(DocFormat::Yaml, text);
    for gone in [
        "abcdefghijklmnop",
        "plain-but-under-env",
        "BEGIN KEY",
        "AAAA",
        "AAHdq",
    ] {
        assert!(!out.contains(gone), "{gone} survived:\n{out}");
    }
    for kept in [
        "model: claude",
        "enabled: true",
        "- general",
        "next: visible",
    ] {
        assert!(out.contains(kept), "{kept} lost:\n{out}");
    }
    assert!(out.contains(&format!("token: {MASK}")));
    assert!(
        hits.contains(&"discord.token".to_owned()) && hits.contains(&"env.OPENAI_KEY".to_owned()),
        "{hits:?}"
    );
    assert_eq!(
        out.lines().count(),
        text.lines().count(),
        "line structure kept"
    );
}

#[test]
fn markdown_only_redacts_credential_values() {
    let text = "Use key sk-ant-api03-abcdefghijklmnop here.\nThe word token is fine.\n";
    let (out, hits) = redact(DocFormat::Markdown, text);
    assert_eq!(
        out,
        format!("Use key {MASK} here.\nThe word token is fine.\n")
    );
    assert_eq!(hits, ["line 1"]);
}

// --- channels and env file ----------------------------------------------------

fn tg(enabled: bool, token: Option<&str>, users: &[i64]) -> ChannelBinding {
    ChannelBinding::Telegram(TelegramChannel {
        enabled,
        bot_token: token.map(|t| t.parse().unwrap()),
        allowed_user_ids: users.to_vec(),
        allow_groups: false,
        extra: Default::default(),
    })
}

#[test]
fn channel_validation() {
    let a = AgentId::new("a").unwrap();
    let b = AgentId::new("b").unwrap();
    let c = AgentId::new("c").unwrap();
    let d = AgentId::new("d").unwrap();
    let agents = vec![
        (a.clone(), vec![tg(true, Some("env:BOT_SHARED"), &[1])]),
        (b.clone(), vec![tg(true, Some("env:BOT_SHARED"), &[2])]),
        (
            c.clone(),
            vec![tg(true, None, &[]), tg(false, Some("env:BOT_SHARED"), &[])],
        ),
        (d.clone(), vec![tg(true, Some("env:BOT_D"), &[4])]),
    ];
    let names: std::collections::BTreeSet<String> = ["BOT_SHARED".to_owned()].into();
    let issues = validate::channel_issues(&agents, Some(&names));
    assert_eq!(codes(&issues[&a]), [issue_code::CHANNEL_TOKEN_SHARED]);
    assert_eq!(codes(&issues[&b]), [issue_code::CHANNEL_TOKEN_SHARED]);
    assert_eq!(
        codes(&issues[&c]),
        [
            issue_code::CHANNEL_TOKEN_MISSING,
            issue_code::CHANNEL_NO_ALLOWED_USERS
        ]
    );
    assert_eq!(codes(&issues[&d]), [issue_code::SECRET_UNRESOLVED]);

    // Without an env file, nothing is reported as unresolved.
    let issues = validate::channel_issues(&agents, None);
    assert!(!issues.contains_key(&d));
}

#[test]
fn env_file_names_only() {
    let fx = Fx::new();
    let path = fx.p("gateway.env");
    fs::write(
        &path,
        "# comment\nexport BOT_A=DUMMY_NOT_A_SECRET\nBOT_B = x=y\nnot valid line\nBAD-NAME=1\n",
    )
    .unwrap();
    let names = envfile::env_names(&path).unwrap().unwrap();
    assert_eq!(
        names.iter().cloned().collect::<Vec<_>>(),
        ["BOT_A", "BOT_B"]
    );
    assert!(envfile::env_names(&fx.p("missing.env")).unwrap().is_none());
    let r: SecretRef = "env:BOT_A".parse().unwrap();
    assert_eq!(envfile::status(&r, Some(&names)), SecretStatus::Present);
    assert_eq!(
        envfile::status(&"env:NOPE".parse().unwrap(), Some(&names)),
        SecretStatus::Missing
    );
    assert_eq!(envfile::status(&r, None), SecretStatus::Unknown);
    assert_eq!(
        envfile::status(&"keychain:x".parse().unwrap(), Some(&names)),
        SecretStatus::Unknown
    );
}
