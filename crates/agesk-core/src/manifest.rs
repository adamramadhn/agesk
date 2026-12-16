//! `agent.toml`: parse, render and edit in place.
//!
//! Edits go through `toml_edit`, which keeps comments, key order and keys agesk does not
//! know. Only the keys whose values changed are rewritten.

use agesk_protocol::{
    AgentId, ChannelBinding, Issue, ModelSpec, RuntimeKind, Severity, issue_code,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, Value};

/// The manifest schema this build writes and reads.
pub const SCHEMA: u32 = 1;
/// File name of an inline manifest.
pub const FILE_NAME: &str = "agent.toml";

fn dot() -> PathBuf {
    PathBuf::from(".")
}

#[allow(clippy::ptr_arg)] // serde's skip_serializing_if passes &PathBuf
fn is_dot(p: &PathBuf) -> bool {
    p.as_os_str() == "."
}

/// The content of `agent.toml` (inline) or `<data_dir>/agents/<id>.toml` (registry).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub id: AgentId,
    pub name: String,
    pub runtime: RuntimeKind,
    /// Registry manifests only: the agent's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// The runtime's cwd, relative to the agent's folder.
    #[serde(default = "dot", skip_serializing_if = "is_dot")]
    pub workdir: PathBuf,
    /// Persona files overriding the adapter's defaults (relative to the agent's folder).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub persona: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<ChannelBinding>,
    /// Keys this build does not know, kept as they are.
    #[serde(flatten)]
    pub extra: BTreeMap<String, toml::Value>,
}

impl Manifest {
    pub fn new(id: AgentId, name: impl Into<String>, runtime: RuntimeKind) -> Self {
        Self {
            schema: SCHEMA,
            id,
            name: name.into(),
            runtime,
            path: None,
            workdir: dot(),
            persona: vec![],
            model: None,
            channels: vec![],
            extra: BTreeMap::new(),
        }
    }
}

fn issue(code: &str, message: String, path: &Path) -> Issue {
    Issue {
        severity: Severity::Error,
        code: code.into(),
        message,
        path: Some(path.to_path_buf()),
    }
}

/// Parses a manifest. `path` is only used in issues.
pub fn parse(text: &str, path: &Path) -> Result<Manifest, Issue> {
    // Check the schema first so a newer file reports that, not a field error.
    let table: toml::Table = toml::from_str(text).map_err(|e| {
        issue(
            issue_code::MANIFEST_PARSE,
            format!("not valid TOML: {e}"),
            path,
        )
    })?;
    match table.get("schema").and_then(|v| v.as_integer()) {
        Some(s) if s == SCHEMA as i64 => {}
        Some(s) => {
            return Err(issue(
                issue_code::MANIFEST_SCHEMA,
                format!("schema {s} is not supported by this agesk (it reads schema {SCHEMA})"),
                path,
            ));
        }
        None => {
            return Err(issue(
                issue_code::MANIFEST_SCHEMA,
                "missing `schema = 1`".into(),
                path,
            ));
        }
    }
    let m: Manifest = toml::from_str(text)
        .map_err(|e| issue(issue_code::MANIFEST_PARSE, e.message().to_string(), path))?;
    if m.workdir.is_absolute()
        || m.workdir
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(issue(
            issue_code::MANIFEST_PARSE,
            "`workdir` must be a relative path inside the agent's folder".into(),
            path,
        ));
    }
    for p in &m.persona {
        let pp = Path::new(p);
        if pp.is_absolute()
            || pp
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(issue(
                issue_code::MANIFEST_PARSE,
                format!("persona `{p}` must stay inside the agent's folder"),
                path,
            ));
        }
    }
    Ok(m)
}

// --- JSON-like values to toml_edit --------------------------------------------

fn json_to_value(v: &serde_json::Value) -> Option<Value> {
    use serde_json::Value as J;
    Some(match v {
        J::Null => return None,
        J::Bool(b) => Value::from(*b),
        J::Number(n) => match (n.as_i64(), n.as_f64()) {
            (Some(i), _) => Value::from(i),
            (None, Some(f)) => Value::from(f),
            _ => return None,
        },
        J::String(s) => Value::from(s.as_str()),
        J::Array(items) => {
            let mut a = toml_edit::Array::new();
            for i in items {
                if let Some(v) = json_to_value(i) {
                    a.push(v);
                }
            }
            Value::Array(a)
        }
        J::Object(map) => {
            let mut t = InlineTable::new();
            for (k, v) in map {
                if let Some(v) = json_to_value(v) {
                    t.insert(k, v);
                }
            }
            Value::InlineTable(t)
        }
    })
}

fn to_json<T: Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).unwrap_or(serde_json::Value::Null)
}

fn binding_table(b: &ChannelBinding) -> Table {
    let mut t = Table::new();
    if let serde_json::Value::Object(map) = to_json(b) {
        // `kind` first, then the rest in their serialized order.
        if let Some(kind) = map.get("kind").and_then(json_to_value) {
            t.insert("kind", Item::Value(kind));
        }
        for (k, v) in &map {
            if k != "kind"
                && let Some(v) = json_to_value(v)
            {
                t.insert(k, Item::Value(v));
            }
        }
    }
    t
}

/// The top-level keys agesk manages, in the order a new file lists them.
const KNOWN: &[&str] = &[
    "schema", "id", "name", "runtime", "path", "workdir", "persona", "model",
];

fn known_value(m: &Manifest, key: &str) -> Option<Value> {
    match key {
        "schema" => Some(Value::from(m.schema as i64)),
        "id" => Some(Value::from(m.id.as_str())),
        "name" => Some(Value::from(m.name.as_str())),
        "runtime" => Some(Value::from(m.runtime.as_str())),
        "path" => m
            .path
            .as_ref()
            .map(|p| Value::from(p.to_string_lossy().as_ref())),
        "workdir" => {
            (!is_dot(&m.workdir)).then(|| Value::from(m.workdir.to_string_lossy().as_ref()))
        }
        "persona" => (!m.persona.is_empty())
            .then(|| json_to_value(&to_json(&m.persona)))
            .flatten(),
        "model" => m
            .model
            .as_ref()
            .and_then(|x| json_to_value(&to_json(x)))
            .filter(|v| !matches!(v, Value::InlineTable(t) if t.is_empty())),
        _ => None,
    }
}

/// Renders a new manifest file.
pub fn render(m: &Manifest) -> String {
    let mut doc = DocumentMut::new();
    for key in KNOWN {
        if let Some(v) = known_value(m, key) {
            doc.insert(key, Item::Value(v));
        }
    }
    for (k, v) in &m.extra {
        if let Some(v) = json_to_value(&to_json(v)) {
            doc.insert(k, Item::Value(v));
        }
    }
    if !m.channels.is_empty() {
        let mut aot = ArrayOfTables::new();
        for b in &m.channels {
            aot.push(binding_table(b));
        }
        doc.insert("channels", Item::ArrayOfTables(aot));
    }
    doc.to_string()
}

/// Rewrites `text` (an existing manifest) to hold `new`, keeping comments, order and
/// unknown keys. Keys whose value did not change are not touched.
pub fn update(text: &str, new: &Manifest, path: &Path) -> Result<String, Issue> {
    let old = parse(text, path)?;
    let mut doc: DocumentMut = text.parse().map_err(|e| {
        issue(
            issue_code::MANIFEST_PARSE,
            format!("not valid TOML: {e}"),
            path,
        )
    })?;

    for key in KNOWN {
        let (o, n) = (known_value(&old, key), known_value(new, key));
        let same = match (&o, &n) {
            (Some(a), Some(b)) => a.to_string().trim() == b.to_string().trim(),
            (None, None) => true,
            _ => false,
        };
        if same {
            continue;
        }
        match n {
            Some(v) => set_value(doc.as_table_mut(), key, v),
            None => {
                doc.remove(key);
            }
        }
    }

    if old.channels != new.channels {
        update_channels(&mut doc, &old.channels, &new.channels);
    }
    Ok(doc.to_string())
}

/// Sets `key` keeping the old value's surrounding whitespace and comments.
fn set_value(table: &mut Table, key: &str, mut v: Value) {
    if let Some(Item::Value(old)) = table.get(key) {
        *v.decor_mut() = old.decor().clone();
    }
    table.insert(key, Item::Value(v));
}

fn update_channels(doc: &mut DocumentMut, old: &[ChannelBinding], new: &[ChannelBinding]) {
    let same_shape =
        old.len() == new.len() && old.iter().zip(new).all(|(a, b)| a.kind() == b.kind());
    if new.is_empty() {
        doc.remove("channels");
        return;
    }
    if same_shape && let Some(Item::ArrayOfTables(aot)) = doc.get_mut("channels") {
        for (table, (o, n)) in aot.iter_mut().zip(old.iter().zip(new)) {
            if o == n {
                continue;
            }
            let (oj, nj) = (to_json(o), to_json(n));
            let (Some(oj), Some(nj)) = (oj.as_object(), nj.as_object()) else {
                continue;
            };
            let stale: Vec<String> = table
                .iter()
                .map(|(k, _)| k.to_owned())
                .filter(|k| !nj.contains_key(k))
                .collect();
            for k in stale {
                table.remove(&k);
            }
            for (k, v) in nj {
                if (oj.get(k) != Some(v) || !table.contains_key(k))
                    && let Some(val) = json_to_value(v)
                {
                    set_value(table, k, val);
                }
            }
        }
        return;
    }
    let mut aot = ArrayOfTables::new();
    for b in new {
        aot.push(binding_table(b));
    }
    doc.insert("channels", Item::ArrayOfTables(aot));
}
