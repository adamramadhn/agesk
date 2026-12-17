//! The model catalog behind the model picker: `<data_dir>/models.toml`, which the user
//! edits, plus the models Pi declares in its `models.json`.
//!
//! From `models.json` only provider names and model ids/names are taken; every other
//! field (`apiKey`, `baseUrl`, headers) is skipped and never leaves this module.

use agesk_protocol::{ModelCatalog, ModelChoice, ModelProvider, RuntimeKind, ThinkingLevel};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

/// File name of the catalog in agesk's data folder.
pub const FILE_NAME: &str = "models.toml";

/// The catalog written on first use. Comments explain the format, so the user can add
/// models without a new agesk build.
pub const DEFAULT_TEXT: &str = r#"# agesk model catalog: the choices of the model picker (New agent, Edit…).
# Edit freely; agesk reads it each time the picker opens. Delete it to get this
# default back.
#
# [[provider]]          one block per provider
#   id       = the provider id written to agent.toml (`model.provider`)
#   label    = the name shown (default: id)
#   runtimes = runtimes it is offered for: "claude-code", "pi", "generic"
#              (left out: every runtime)
#   models   = [{ id = "...", label = "..." }]  (`model.id`; label default: id)
#
# [thinking]            the levels offered per runtime, in order. A runtime left
#                       out gets every level. Levels: off, minimal, low, medium,
#                       high, xhigh, max.
#
# Pi's own ~/.pi/agent/models.json is read too (provider and model names only).

[[provider]]
id = "anthropic"
label = "Anthropic"
runtimes = ["claude-code", "pi"]
models = [
  { id = "claude-opus-5-5", label = "Opus 5.5" },
  { id = "claude-sonnet-5-5", label = "Sonnet 5.5" },
  { id = "claude-haiku-5-5", label = "Haiku 5.5" },
  { id = "claude-fable-5-2", label = "Fable 5.2" },
]

[thinking]
claude-code = ["low", "medium", "high", "xhigh", "max"]
pi = ["off", "minimal", "low", "medium", "high", "xhigh", "max"]
"#;

const ALL_LEVELS: [ThinkingLevel; 7] = [
    ThinkingLevel::Off,
    ThinkingLevel::Minimal,
    ThinkingLevel::Low,
    ThinkingLevel::Medium,
    ThinkingLevel::High,
    ThinkingLevel::Xhigh,
    ThinkingLevel::Max,
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    #[serde(default)]
    provider: Vec<ProviderEntry>,
    #[serde(default)]
    thinking: BTreeMap<String, Vec<ThinkingLevel>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderEntry {
    id: String,
    label: Option<String>,
    #[serde(default)]
    runtimes: Vec<RuntimeKind>,
    #[serde(default)]
    models: Vec<ModelEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelEntry {
    id: String,
    label: Option<String>,
}

/// The catalog for `runtime` from the text of `models.toml`. Errors carry TOML's message.
pub fn parse(text: &str, runtime: RuntimeKind) -> Result<ModelCatalog, String> {
    let file: CatalogFile = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let providers = file
        .provider
        .into_iter()
        .filter(|p| p.runtimes.is_empty() || p.runtimes.contains(&runtime))
        .map(|p| ModelProvider {
            label: p.label.unwrap_or_else(|| p.id.clone()),
            id: p.id,
            from_runtime_config: false,
            models: p
                .models
                .into_iter()
                .map(|m| ModelChoice {
                    label: m.label.unwrap_or_else(|| m.id.clone()),
                    id: m.id,
                })
                .collect(),
        })
        .collect();
    let thinking = file
        .thinking
        .get(runtime.as_str())
        .cloned()
        .unwrap_or_else(|| ALL_LEVELS.to_vec());
    Ok(ModelCatalog {
        providers,
        thinking,
    })
}

/// Every level, for a catalog that could not be read.
pub fn all_levels() -> Vec<ThinkingLevel> {
    ALL_LEVELS.to_vec()
}

/// Adds the providers and models of Pi's `models.json` to `catalog`: models of a provider
/// already in the catalog are appended to it, other providers are added. A missing or
/// unreadable file adds nothing.
pub fn merge_pi_models(catalog: &mut ModelCatalog, models_json: &Path) {
    let Ok(text) = std::fs::read_to_string(models_json) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    drop(text);
    let Some(providers) = value.get("providers").and_then(|p| p.as_object()) else {
        return;
    };
    for (key, p) in providers {
        // Only `models[].id` and `models[].name` are read.
        let models: Vec<ModelChoice> = p
            .get("models")
            .and_then(|m| m.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|m| {
                        let id = m.get("id")?.as_str()?.to_owned();
                        let label = m
                            .get("name")
                            .and_then(|n| n.as_str())
                            .map(str::to_owned)
                            .unwrap_or_else(|| id.clone());
                        Some(ModelChoice { id, label })
                    })
                    .collect()
            })
            .unwrap_or_default();
        match catalog.providers.iter_mut().find(|x| &x.id == key) {
            Some(existing) => {
                for m in models {
                    if !existing.models.iter().any(|x| x.id == m.id) {
                        existing.models.push(m);
                    }
                }
            }
            None => catalog.providers.push(ModelProvider {
                id: key.clone(),
                label: key.clone(),
                from_runtime_config: true,
                models,
            }),
        }
    }
}
