//! Read-only survey of real agent folders: `cargo run -p agesk-core --example survey -- <data-dir>`.
//!
//! Every root is registered read-only and the data folder is the given path, so nothing
//! outside it can be written. Prints counts, issue codes and the *paths* of redacted
//! keys only — never file contents.

use agesk_core::adapter::{Adapters, RuntimeAdapter};
use agesk_core::redact::redact;
use agesk_core::roots::{Root, Roots};
use agesk_core::scan::{ScanConfig, scan};
use agesk_core::secret_policy::viewable_format;
use agesk_core::{lockfile, skill};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn main() {
    let data = PathBuf::from(std::env::args().nth(1).expect("usage: survey <data-dir>"));
    let home = PathBuf::from(std::env::var("HOME").expect("HOME"));
    let candidates = [
        home.join(".claude"),
        home.join(".pi/agent"),
        home.join(".agents/skills"),
    ];
    let roots: Vec<Root> = candidates
        .iter()
        .filter(|p| p.is_dir())
        .map(|p| Root {
            path: p.clone(),
            runtime: None,
            writable: false,
        })
        .collect();
    let roots = Roots::new(roots, &data).expect("roots");
    let adapters = Adapters::defaults(&home);
    let result = scan(&ScanConfig {
        roots: &roots,
        adapters: &adapters,
        registry_dir: data.join("agents"),
    });

    println!("scan issues: {}", result.issues.len());
    for a in &result.agents {
        let ad = adapters.get(a.runtime);
        let personas: Vec<String> = ad
            .persona_files(&a.path)
            .iter()
            .map(|c| format!("{}{}", c.rel, if c.exists { "" } else { " (missing)" }))
            .collect();
        println!(
            "agent {} [{}] {:?} writable={} issues={:?}",
            a.id,
            a.runtime.as_str(),
            a.storage,
            a.writable,
            a.issues.iter().map(|i| &i.code).collect::<Vec<_>>()
        );
        println!("  persona: {personas:?}");
        println!(
            "  layers:  {}",
            ad.persona_layers(&a.path, &a.workdir()).len()
        );
        for cfg in ad.config_files(&a.path) {
            let Some(fmt) = viewable_format(&cfg) else {
                println!("  config {} (secret/not shown)", cfg.display());
                continue;
            };
            let text = std::fs::read_to_string(&cfg).unwrap_or_default();
            let (_, hits) = redact(fmt, &text);
            println!(
                "  config {}: {} value(s) redacted at {:?}",
                cfg.file_name().unwrap().to_string_lossy(),
                hits.len(),
                hits
            );
        }
        let mut states: BTreeMap<&str, usize> = BTreeMap::new();
        let libs = vec![
            home.join(".agents/skills")
                .canonicalize()
                .unwrap_or_default(),
        ];
        for dir in ad.skills_dirs(&a.path) {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.filter_map(|e| e.ok()) {
                if e.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                let s = match skill::attach_state(&e.path(), &libs) {
                    agesk_protocol::AttachState::Linked { .. } => "linked",
                    agesk_protocol::AttachState::Copied { drift: true } => "copied+drift",
                    agesk_protocol::AttachState::Copied { drift: false } => "copied",
                    agesk_protocol::AttachState::Local => "local",
                    agesk_protocol::AttachState::Broken { .. } => "broken",
                };
                *states.entry(s).or_default() += 1;
            }
        }
        println!("  skills:  {states:?}");
    }

    let lib = home.join(".agents/skills");
    let skills: Vec<_> = skill::discover(&lib, false, 1)
        .iter()
        .filter_map(|d| skill::load(d).ok())
        .collect();
    let managed = lockfile::lock_path_for(&lib)
        .map(|l| lockfile::managed_skills(&l).unwrap_or_default())
        .unwrap_or_default();
    let mut codes: BTreeMap<String, usize> = BTreeMap::new();
    for s in &skills {
        for i in &s.issues {
            *codes
                .entry(format!("{:?}:{}", i.severity, i.code))
                .or_default() += 1;
            if i.severity == agesk_protocol::Severity::Error {
                println!("  library error in {}: {}", s.folder_name, i.message);
            }
        }
    }
    println!(
        "library: {} skills, {} managed by the skills CLI, issues {codes:?}, duplicates {}",
        skills.len(),
        managed.len(),
        skill::duplicates(&skills).len()
    );
}
