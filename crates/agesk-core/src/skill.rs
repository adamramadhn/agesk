//! Skills: `SKILL.md` frontmatter, validation and discovery.

use crate::hash::hash_dir;
use agesk_protocol::{AttachState, Issue, Severity, issue_code, validate_slug};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use yaml_rust2::{Yaml, YamlLoader};

/// The Agent Skills limit for `description`.
pub const MAX_DESCRIPTION: usize = 1024;

/// The frontmatter fields agesk reads. Other keys are left alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frontmatter {
    pub name: Option<String>,
    pub description: Option<String>,
}

fn issue(severity: Severity, code: &str, message: String, path: &Path) -> Issue {
    Issue {
        severity,
        code: code.into(),
        message,
        path: Some(path.to_path_buf()),
    }
}

/// Splits `---\n<yaml>\n---\n<body>`. `None` when the file does not start with a frontmatter block.
pub fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let first_end = text.find('\n')?;
    if text[..first_end].trim_end() != "---" {
        return None;
    }
    let rest = &text[first_end + 1..];
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        let t = line.trim_end();
        if t == "---" || t == "..." {
            return Some((&rest[..offset], &rest[offset + line.len()..]));
        }
        offset += line.len();
    }
    None
}

/// Reads `key: value` lines (top level, indented continuation lines folded) when the
/// frontmatter is not strict YAML, e.g. an unquoted description containing `: `.
fn parse_lenient(yaml: &str) -> Frontmatter {
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in yaml.lines() {
        let key_line = line.split_once(':').filter(|(k, rest)| {
            k.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && k.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                && (rest.is_empty() || rest.starts_with(' '))
        });
        match key_line {
            Some((k, rest)) => fields.push((k.to_owned(), rest.trim().to_owned())),
            None if line.starts_with([' ', '\t']) => {
                if let Some((_, v)) = fields.last_mut() {
                    if !v.is_empty() {
                        v.push(' ');
                    }
                    v.push_str(line.trim());
                }
            }
            None => {}
        }
    }
    let get = |name: &str| {
        fields.iter().find(|(k, _)| k == name).map(|(_, v)| {
            let v = v.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .or_else(|| v.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
                .unwrap_or(v);
            v.trim_start_matches(['>', '|', '-']).trim().to_owned()
        })
    };
    Frontmatter {
        name: get("name").filter(|n| !n.is_empty()),
        description: get("description").filter(|d| !d.is_empty()),
    }
}

/// Parses a `SKILL.md`'s frontmatter. `path` is only used in issues.
///
/// When the frontmatter is not strict YAML but `name` and `description` can still be read
/// line by line, they are returned with a warning: some runtimes (Pi) skip such files.
pub fn parse_frontmatter(text: &str, path: &Path) -> Result<(Frontmatter, Option<Issue>), Issue> {
    let Some((yaml, _body)) = split_frontmatter(text) else {
        return Err(issue(
            Severity::Error,
            issue_code::SKILL_NO_FRONTMATTER,
            "SKILL.md does not start with a `---` frontmatter block".into(),
            path,
        ));
    };
    let docs = match YamlLoader::load_from_str(yaml) {
        Ok(d) => d,
        Err(e) => {
            let lenient = parse_lenient(yaml);
            if lenient.name.is_some() && lenient.description.is_some() {
                let warning = issue(
                    Severity::Warning,
                    issue_code::SKILL_FRONTMATTER_PARSE,
                    format!(
                        "frontmatter is not strict YAML ({e}); some runtimes, such as Pi, skip it. \
                         Quote the values, e.g. description: \"...\""
                    ),
                    path,
                );
                return Ok((lenient, Some(warning)));
            }
            return Err(issue(
                Severity::Error,
                issue_code::SKILL_FRONTMATTER_PARSE,
                format!("frontmatter is not valid YAML: {e}"),
                path,
            ));
        }
    };
    let doc = docs.into_iter().next().unwrap_or(Yaml::Null);
    let hash = match doc {
        Yaml::Hash(h) => h,
        Yaml::Null => Default::default(),
        _ => {
            return Err(issue(
                Severity::Error,
                issue_code::SKILL_FRONTMATTER_PARSE,
                "frontmatter must be a YAML mapping".into(),
                path,
            ));
        }
    };
    let field = |name: &str| -> Result<Option<String>, Issue> {
        match hash.get(&Yaml::String(name.into())) {
            None | Some(Yaml::Null) => Ok(None),
            Some(Yaml::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(issue(
                Severity::Error,
                issue_code::SKILL_FRONTMATTER_PARSE,
                format!("frontmatter `{name}` must be a string"),
                path,
            )),
        }
    };
    Ok((
        Frontmatter {
            name: field("name")?,
            description: field("description")?,
        },
        None,
    ))
}

/// Checks a parsed frontmatter against the folder it is in.
pub fn validate(fm: &Frontmatter, folder_name: &str, path: &Path) -> Vec<Issue> {
    let mut issues = Vec::new();
    match fm.name.as_deref() {
        None | Some("") => issues.push(issue(
            Severity::Error,
            issue_code::SKILL_NAME_INVALID,
            "frontmatter `name` is missing".into(),
            path,
        )),
        Some(name) => {
            if let Err(e) = validate_slug(name) {
                issues.push(issue(
                    Severity::Error,
                    issue_code::SKILL_NAME_INVALID,
                    format!("name `{name}` {e}"),
                    path,
                ));
            }
            if name != folder_name {
                issues.push(issue(
                    Severity::Warning,
                    issue_code::SKILL_NAME_FOLDER_MISMATCH,
                    format!("name `{name}` differs from its folder `{folder_name}`"),
                    path,
                ));
            }
        }
    }
    match fm.description.as_deref().map(str::trim) {
        None | Some("") => issues.push(issue(
            Severity::Error,
            issue_code::SKILL_DESCRIPTION_MISSING,
            "frontmatter `description` is missing; runtimes skip skills without one".into(),
            path,
        )),
        Some(d) if d.chars().count() > MAX_DESCRIPTION => issues.push(issue(
            Severity::Error,
            issue_code::SKILL_DESCRIPTION_TOO_LONG,
            format!(
                "description is {} characters; the limit is {MAX_DESCRIPTION}",
                d.chars().count()
            ),
            path,
        )),
        _ => {}
    }
    issues
}

/// A skill folder as found on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillDir {
    /// The path as listed (may be a symlink).
    pub path: PathBuf,
    /// The folder's real location.
    pub canonical: PathBuf,
    pub folder_name: String,
    pub frontmatter: Frontmatter,
    pub issues: Vec<Issue>,
}

impl SkillDir {
    /// The skill's name: its frontmatter `name`, or its folder's name when that is missing.
    pub fn name(&self) -> &str {
        self.frontmatter
            .name
            .as_deref()
            .filter(|n| !n.is_empty())
            .unwrap_or(&self.folder_name)
    }
}

/// Loads and validates the skill in `dir` (a folder with `SKILL.md`).
pub fn load(dir: &Path) -> std::io::Result<SkillDir> {
    let canonical = dir.canonicalize()?;
    let folder_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let md = canonical.join("SKILL.md");
    let text = fs::read_to_string(&md)?;
    let md_listed = dir.join("SKILL.md");
    let (frontmatter, issues) = match parse_frontmatter(&text, &md_listed) {
        Ok((fm, warning)) => {
            let mut issues: Vec<Issue> = warning.into_iter().collect();
            issues.extend(validate(&fm, &folder_name, &md_listed));
            (fm, issues)
        }
        Err(i) => (Frontmatter::default(), vec![i]),
    };
    Ok(SkillDir {
        path: dir.to_path_buf(),
        canonical,
        folder_name,
        frontmatter,
        issues,
    })
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "target" | "__pycache__")
}

/// Finds skill folders under `dir`: each folder holding a `SKILL.md`. Symlinked skill
/// folders are followed (that is how libraries are shared); a folder reached twice
/// through different links is listed once. With `recursive`, folders without a
/// `SKILL.md` are searched down to `max_depth` (Pi discovers skills recursively).
pub fn discover(dir: &Path, recursive: bool, max_depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    walk(dir, recursive, max_depth, 0, &mut seen, &mut out);
    out.sort();
    out
}

fn walk(
    dir: &Path,
    recursive: bool,
    max_depth: usize,
    depth: usize,
    seen: &mut BTreeSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if skip_dir(&name) {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(canonical) = path.canonicalize() else {
            continue;
        };
        if path.join("SKILL.md").is_file() {
            if seen.insert(canonical) {
                out.push(path);
            }
        } else if recursive && depth + 1 < max_depth && seen.insert(canonical) {
            walk(&path, recursive, max_depth, depth + 1, seen, out);
        }
    }
}

/// Broken symlinks in a skills folder (their target is gone).
pub fn broken_links(dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let Ok(rd) = fs::read_dir(dir) else {
        return vec![];
    };
    let mut out: Vec<_> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.symlink_metadata()
                .is_ok_and(|m| m.file_type().is_symlink())
                && !p.exists()
        })
        .filter_map(|p| fs::read_link(&p).ok().map(|t| (p, t)))
        .collect();
    out.sort();
    out
}

/// Skills that share a name while living in different folders.
pub fn duplicates(skills: &[SkillDir]) -> Vec<Issue> {
    let mut by_name: std::collections::BTreeMap<&str, Vec<&SkillDir>> = Default::default();
    for s in skills {
        by_name.entry(s.name()).or_default().push(s);
    }
    let mut issues = Vec::new();
    for (name, list) in by_name {
        let distinct: BTreeSet<&PathBuf> = list.iter().map(|s| &s.canonical).collect();
        if distinct.len() > 1 {
            let paths: Vec<String> = list.iter().map(|s| s.path.display().to_string()).collect();
            for s in &list {
                issues.push(Issue {
                    severity: Severity::Warning,
                    code: issue_code::SKILL_DUPLICATE.into(),
                    message: format!("skill `{name}` exists more than once: {}", paths.join(", ")),
                    path: Some(s.path.clone()),
                });
            }
        }
    }
    issues
}

/// A new `SKILL.md` from the built-in template.
pub fn template(name: &str, description: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: {}\n---\n\n# {name}\n\nInstructions for the agent go here.\n",
        yaml_scalar(description)
    )
}

/// A YAML scalar that survives any text: quoted when needed.
fn yaml_scalar(s: &str) -> String {
    let plain = !s.is_empty()
        && !s.starts_with([
            ' ', '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"',
            '%', '@', '`',
        ])
        && !s.contains(": ")
        && !s.contains(" #")
        && !s.contains('\n')
        && !s.ends_with(' ');
    if plain {
        s.to_owned()
    } else {
        serde_json::to_string(s).unwrap_or_default()
    }
}

/// How the entry `entry` of an agent's skills folder relates to the libraries
/// (`libraries`: canonical library folders).
///
/// - a symlink into a library is `Linked`; a dangling symlink is `Broken`;
/// - a real folder whose name also exists in a library is `Copied` (with `drift` when the
///   two trees differ);
/// - anything else is `Local`.
pub fn attach_state(entry: &Path, libraries: &[PathBuf]) -> AttachState {
    let is_link = entry
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink());
    if is_link {
        let target = fs::read_link(entry).unwrap_or_default();
        return match entry.canonicalize() {
            Ok(_) => AttachState::Linked { target },
            Err(_) => AttachState::Broken { target },
        };
    }
    let name = match entry.file_name() {
        Some(n) => n,
        None => return AttachState::Local,
    };
    for lib in libraries {
        let candidate = lib.join(name);
        if candidate.join("SKILL.md").is_file() {
            let drift = match (hash_dir(entry), hash_dir(&candidate)) {
                (Ok(a), Ok(b)) => a != b,
                _ => true,
            };
            return AttachState::Copied { drift };
        }
    }
    AttachState::Local
}
