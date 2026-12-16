//! Redaction of config files before they are shown.
//!
//! A value is replaced when its key looks sensitive (`token`, `apiKey`, `password`, ...),
//! when it sits under a container of secrets (`env`, `headers`, ...), or when the value
//! itself looks like a credential (`sk-...`, `ghp_...`, a Telegram bot token, a JWT).
//! JSON and TOML are parsed; YAML, and files that fail to parse, are redacted line by line.

use agesk_protocol::DocFormat;

/// What a redacted value shows instead.
pub const MASK: &str = "••••";

const SENSITIVE_WORDS: &[&str] = &[
    "token",
    "key",
    "apikey",
    "secret",
    "secrets",
    "password",
    "passwd",
    "pwd",
    "pass",
    "auth",
    "authorization",
    "oauth",
    "cookie",
    "cookies",
    "credential",
    "credentials",
    "bearer",
    "private",
    "signature",
];

/// Keys whose every value is redacted, whatever the inner keys are called.
const SECRET_CONTAINERS: &[&str] = &[
    "env",
    "environment",
    "headers",
    "secrets",
    "credentials",
    "auth",
];

/// Splits `ANTHROPIC_API_KEY`, `apiKey`, `bot-token`, `x.auth` into lowercase words.
fn words(key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in key.chars() {
        if !c.is_ascii_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        cur.push(c.to_ascii_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether a key names a secret.
pub fn sensitive_key(key: &str) -> bool {
    let w = words(key);
    w.iter().any(|w| SENSITIVE_WORDS.contains(&w.as_str())) || {
        let joined: String = w.concat();
        joined.contains("apikey") || joined.contains("accesskey") || joined.contains("secretkey")
    }
}

fn secret_container(key: &str) -> bool {
    SECRET_CONTAINERS.contains(&key.to_ascii_lowercase().as_str())
}

/// Whether a value looks like a credential on its own.
pub fn looks_secret(value: &str) -> bool {
    let v = value.trim().trim_matches(|c| c == '"' || c == '\'');
    const PREFIXES: &[&str] = &[
        "sk-",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "glpat-",
        "AKIA",
        "AIza",
        "Bearer ",
    ];
    if PREFIXES
        .iter()
        .any(|p| v.starts_with(p) && v.len() >= p.len() + 8)
    {
        return true;
    }
    // Telegram bot token: <digits>:<35 url-safe chars>
    if let Some((id, rest)) = v.split_once(':')
        && (6..=12).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_digit())
        && rest.len() >= 30
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return true;
    }
    // JWT: three base64url parts starting with eyJ.
    v.starts_with("eyJ") && v.matches('.').count() == 2 && v.len() > 40
}

/// Redacts `text`. Returns the text to show and the dotted paths of what was replaced.
pub fn redact(format: DocFormat, text: &str) -> (String, Vec<String>) {
    match format {
        DocFormat::Json => redact_json(text).unwrap_or_else(|| redact_lines(text)),
        DocFormat::Toml => redact_toml(text).unwrap_or_else(|| redact_lines(text)),
        DocFormat::Yaml => redact_lines(text),
        DocFormat::Markdown | DocFormat::Text => redact_values_only(text),
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

// --- JSON ------------------------------------------------------------------

fn redact_json(text: &str) -> Option<(String, Vec<String>)> {
    let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut hits = Vec::new();
    walk_json(&mut value, "", false, &mut hits);
    let mut out = serde_json::to_string_pretty(&value).ok()?;
    out.push('\n');
    Some((out, hits))
}

fn walk_json(v: &mut serde_json::Value, path: &str, forced: bool, hits: &mut Vec<String>) {
    use serde_json::Value;
    match v {
        Value::Object(map) => {
            for (k, child) in map.iter_mut() {
                let p = join(path, k);
                let force = forced || sensitive_key(k) || secret_container(k);
                walk_json(child, &p, force, hits);
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter_mut().enumerate() {
                walk_json(child, &join(path, &i.to_string()), forced, hits);
            }
        }
        Value::String(s) if forced || looks_secret(s) => {
            if !s.is_empty() {
                *v = Value::String(MASK.into());
                hits.push(path.to_owned());
            }
        }
        Value::Number(_) if forced => {
            *v = Value::String(MASK.into());
            hits.push(path.to_owned());
        }
        _ => {}
    }
}

// --- TOML ------------------------------------------------------------------

fn redact_toml(text: &str) -> Option<(String, Vec<String>)> {
    let mut doc: toml_edit::DocumentMut = text.parse().ok()?;
    let mut hits = Vec::new();
    walk_toml_table(doc.as_table_mut(), "", false, &mut hits);
    Some((doc.to_string(), hits))
}

fn walk_toml_table(t: &mut toml_edit::Table, path: &str, forced: bool, hits: &mut Vec<String>) {
    for (k, item) in t.iter_mut() {
        let key = k.get().to_owned();
        let p = join(path, &key);
        let force = forced || sensitive_key(&key) || secret_container(&key);
        walk_toml_item(item, &p, force, hits);
    }
}

fn walk_toml_item(item: &mut toml_edit::Item, path: &str, forced: bool, hits: &mut Vec<String>) {
    match item {
        toml_edit::Item::Table(t) => walk_toml_table(t, path, forced, hits),
        toml_edit::Item::ArrayOfTables(a) => {
            for (i, t) in a.iter_mut().enumerate() {
                walk_toml_table(t, &join(path, &i.to_string()), forced, hits);
            }
        }
        toml_edit::Item::Value(v) => walk_toml_value(v, path, forced, hits),
        toml_edit::Item::None => {}
    }
}

fn walk_toml_value(v: &mut toml_edit::Value, path: &str, forced: bool, hits: &mut Vec<String>) {
    use toml_edit::Value;
    match v {
        Value::InlineTable(t) => {
            for (k, child) in t.iter_mut() {
                let key = k.get().to_owned();
                let force = forced || sensitive_key(&key) || secret_container(&key);
                walk_toml_value(child, &join(path, &key), force, hits);
            }
        }
        Value::Array(a) => {
            for (i, child) in a.iter_mut().enumerate() {
                walk_toml_value(child, &join(path, &i.to_string()), forced, hits);
            }
        }
        Value::String(s) if forced || looks_secret(s.value()) => {
            // Keep references (`env:NAME`) visible: they are not secrets.
            if s.value().is_empty()
                || s.value().starts_with("env:")
                || s.value().starts_with("keychain:")
            {
                return;
            }
            let decor = s.decor().clone();
            let mut new = toml_edit::Value::from(MASK);
            *new.decor_mut() = decor;
            *v = new;
            hits.push(path.to_owned());
        }
        Value::Integer(i) if forced => {
            let decor = i.decor().clone();
            let mut new = toml_edit::Value::from(MASK);
            *new.decor_mut() = decor;
            *v = new;
            hits.push(path.to_owned());
        }
        _ => {}
    }
}

// --- line based (YAML, unparsable JSON/TOML) ---------------------------------

/// Splits `  - key: value` / `"key" = value` / `key = value` into (indent, key, sep_end, value).
fn split_line(line: &str) -> Option<(usize, String, usize)> {
    let indent = line.len() - line.trim_start().len();
    let mut rest = &line[indent..];
    let mut offset = indent;
    if let Some(r) = rest.strip_prefix("- ") {
        rest = r;
        offset += 2;
    }
    if rest.starts_with('#') || rest.is_empty() {
        return None;
    }
    let (key, after) = if let Some(q) = rest.strip_prefix('"') {
        let end = q.find('"')?;
        (q[..end].to_owned(), &q[end + 1..])
    } else if let Some(q) = rest.strip_prefix('\'') {
        let end = q.find('\'')?;
        (q[..end].to_owned(), &q[end + 1..])
    } else {
        let end = rest.find([':', '='])?;
        (rest[..end].trim().to_owned(), &rest[end..])
    };
    let after_trim = after.trim_start();
    let sep = after_trim.chars().next()?;
    if sep != ':' && sep != '=' {
        return None;
    }
    if key.is_empty()
        || key.contains(' ') && !key.starts_with('"') && key.split_whitespace().count() > 3
    {
        return None;
    }
    let value_start = offset + (rest.len() - after_trim.len()) + 1;
    Some((indent, key, value_start))
}

fn redact_lines(text: &str) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut hits = Vec::new();
    // (indent, key, forces children)
    let mut stack: Vec<(usize, String, bool)> = Vec::new();
    // Inside a block scalar (`key: |`) whose content is redacted: its key's indent.
    let mut block_redact: Option<usize> = None;
    let mut block_plain: Option<usize> = None;

    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let nl = &line[body.len()..];
        let indent = body.len() - body.trim_start().len();
        let blank = body.trim().is_empty();

        if let Some(bi) = block_redact {
            if blank || indent > bi {
                if !blank {
                    out.push_str(&body[..indent]);
                    out.push_str(MASK);
                    out.push_str(nl);
                } else {
                    out.push_str(line);
                }
                continue;
            }
            block_redact = None;
        }
        if let Some(bi) = block_plain {
            if blank || indent > bi {
                out.push_str(line);
                continue;
            }
            block_plain = None;
        }
        if blank || body.trim_start().starts_with('#') {
            out.push_str(line);
            continue;
        }
        while stack.last().is_some_and(|(i, _, _)| *i >= indent) {
            stack.pop();
        }
        let inherited = stack.last().is_some_and(|(_, _, f)| *f);
        let path_prefix = stack
            .iter()
            .map(|(_, k, _)| k.as_str())
            .collect::<Vec<_>>()
            .join(".");

        match split_line(body) {
            Some((ind, key, vstart)) => {
                let force = inherited || sensitive_key(&key) || secret_container(&key);
                let raw_value = body[vstart.min(body.len())..].trim();
                let value = raw_value.split(" #").next().unwrap_or("").trim();
                let path = join(&path_prefix, &key);
                let is_block = matches!(value, "|" | ">" | "|-" | ">-" | "|+" | ">+");
                if value.is_empty() || value == "{" || value == "[" {
                    stack.push((ind, key, force));
                    out.push_str(line);
                } else if is_block {
                    if force {
                        block_redact = Some(ind);
                        hits.push(path);
                    } else {
                        block_plain = Some(ind);
                    }
                    out.push_str(line);
                } else if (force || looks_secret(value))
                    && !value.trim_matches(['"', '\'', ',']).starts_with("env:")
                    && !value
                        .trim_matches(['"', '\'', ','])
                        .starts_with("keychain:")
                    && !matches!(
                        value.trim_end_matches(','),
                        "true" | "false" | "null" | "~" | "\"\"" | "''"
                    )
                {
                    out.push_str(&body[..vstart.min(body.len())]);
                    out.push(' ');
                    out.push_str(MASK);
                    if value.ends_with(',') {
                        out.push(',');
                    }
                    out.push_str(nl);
                    hits.push(path);
                } else {
                    out.push_str(line);
                }
            }
            None => {
                // A list item or a bare value under a secret container, or a credential alone.
                let content = body.trim_start().trim_start_matches("- ");
                if inherited || looks_secret(content) {
                    out.push_str(&body[..indent]);
                    if body.trim_start().starts_with("- ") {
                        out.push_str("- ");
                    }
                    out.push_str(MASK);
                    out.push_str(nl);
                    hits.push(path_prefix.clone());
                } else {
                    out.push_str(line);
                }
            }
        }
    }
    (out, hits)
}

/// Markdown and text: only values that look like credentials, token by token.
fn redact_values_only(text: &str) -> (String, Vec<String>) {
    let mut hits = Vec::new();
    let mut out = String::with_capacity(text.len());
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let mut changed = false;
        let replaced: Vec<String> = line
            .split(' ')
            .map(|tok| {
                let core = tok.trim_end_matches(['\n', '\r']);
                if looks_secret(core) {
                    changed = true;
                    let tail = &tok[core.len()..];
                    format!("{MASK}{tail}")
                } else {
                    tok.to_owned()
                }
            })
            .collect();
        if changed {
            hits.push(format!("line {}", n + 1));
        }
        out.push_str(&replaced.join(" "));
    }
    (out, hits)
}
