//! `~/.config/agesk-gateway/gateway.toml`, or, on a Mac without one, the agesk app's
//! settings (read-only).

use agesk_protocol::{LibrarySetting, RootSetting, RuntimeKind, Settings};
use agesk_service::{ServiceConfig, expand_home};
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};

/// Permission modes `claude --permission-mode` accepts (claude 2.1).
pub const CLAUDE_PERMISSION_MODES: &[&str] = &[
    "acceptEdits",
    "auto",
    "bypassPermissions",
    "manual",
    "dontAsk",
    "plan",
];

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    /// Folders that hold agents (or are one). The gateway never writes in them.
    #[serde(default)]
    roots: Vec<FileRoot>,
    /// Skill libraries, so attached skills resolve like in the app.
    #[serde(default)]
    libraries: Vec<PathBuf>,
    env_file: Option<PathBuf>,
    state_dir: Option<PathBuf>,
    database: Option<PathBuf>,
    #[serde(default)]
    claude: ClaudeFile,
    #[serde(default)]
    limits: LimitsFile,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRoot {
    path: PathBuf,
    runtime: Option<RuntimeKind>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaudeFile {
    permission_mode: Option<String>,
    #[serde(default)]
    allowed_tools: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsFile {
    max_sessions: Option<usize>,
    idle_minutes: Option<u64>,
}

/// Where the agent list comes from.
#[derive(Clone, Debug)]
pub enum Source {
    /// `gateway.toml`.
    File(PathBuf),
    /// The agesk app's `settings.toml` (no `gateway.toml` on this Mac).
    AppSettings(PathBuf),
}

#[derive(Clone, Debug)]
pub struct ClaudeConfig {
    pub permission_mode: String,
    pub allowed_tools: Vec<String>,
    /// `/model` choices (`id`, label), from agesk's model catalog.
    pub models: Vec<(String, String)>,
    /// Effort levels `claude --effort` takes.
    pub levels: Vec<agesk_protocol::ThinkingLevel>,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub source: Source,
    pub home: PathBuf,
    pub service: ServiceConfig,
    /// `None` in app mode: taken from the app's `gateway_env_file` once the service is open.
    pub env_file: Option<PathBuf>,
    pub state_dir: PathBuf,
    pub database: PathBuf,
    pub claude: ClaudeConfig,
    pub max_sessions: usize,
    pub idle_minutes: u64,
}

pub fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .context("HOME is not set")
}

pub fn default_config_path(home: &Path) -> PathBuf {
    home.join(".config/agesk-gateway/gateway.toml")
}

pub fn default_env_file(home: &Path) -> PathBuf {
    home.join(".config/agesk-gateway/env")
}

/// `$XDG_STATE_HOME/agesk-gateway`, else `~/.local/state/agesk-gateway`.
fn default_state_dir(home: &Path) -> PathBuf {
    match std::env::var_os("XDG_STATE_HOME").filter(|s| !s.is_empty()) {
        Some(s) => PathBuf::from(s).join("agesk-gateway"),
        None => home.join(".local/state/agesk-gateway"),
    }
}

/// The agesk app's data folder on macOS.
fn app_data_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support/dev.agesk.app")
}

impl Config {
    /// Loads `path` (or the default `gateway.toml`). Without one, falls back to the app's
    /// settings on macOS.
    pub fn load(path: Option<&Path>) -> Result<Config> {
        let home = home()?;
        let explicit = path.is_some();
        let path = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| default_config_path(&home));
        match fs::read_to_string(&path) {
            Ok(text) => {
                let file: FileConfig =
                    toml::from_str(&text).with_context(|| format!("{}", path.display()))?;
                Self::from_file(home, path, file)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !explicit => {
                Self::from_app(home, &path)
            }
            Err(e) => Err(e).with_context(|| format!("{}", path.display())),
        }
    }

    fn from_file(home: PathBuf, path: PathBuf, f: FileConfig) -> Result<Config> {
        if f.roots.is_empty() {
            bail!("{}: add at least one [[roots]] entry", path.display());
        }
        let x = |p: &Path| expand_home(&home, p);
        let state_dir = f
            .state_dir
            .as_deref()
            .map(x)
            .unwrap_or_else(|| default_state_dir(&home));
        let env_file = f
            .env_file
            .as_deref()
            .map(x)
            .unwrap_or_else(|| default_env_file(&home));
        let settings = Settings {
            roots: f
                .roots
                .iter()
                .map(|r| RootSetting {
                    path: x(&r.path),
                    runtime: r.runtime,
                    writable: false,
                })
                .collect(),
            libraries: f
                .libraries
                .iter()
                .map(|p| LibrarySetting {
                    path: x(p),
                    writable: false,
                })
                .collect(),
            gateway_env_file: Some(env_file.clone()),
            keep_versions: 1,
            external_editor: None,
        };
        let mut service = ServiceConfig::new(state_dir.join("service"), &home);
        service.settings = Some(settings);
        Ok(Config {
            source: Source::File(path),
            database: f
                .database
                .as_deref()
                .map(x)
                .unwrap_or_else(|| state_dir.join("gateway.sqlite")),
            claude: claude_config(f.claude)?,
            max_sessions: f.limits.max_sessions.unwrap_or(4).max(1),
            idle_minutes: f.limits.idle_minutes.unwrap_or(30).max(1),
            env_file: Some(env_file),
            state_dir,
            service,
            home,
        })
    }

    fn from_app(home: PathBuf, missing: &Path) -> Result<Config> {
        let data_dir = app_data_dir(&home);
        let settings = data_dir.join("settings.toml");
        if !cfg!(target_os = "macos") || !settings.is_file() {
            bail!(
                "{} does not exist (and no agesk app settings to fall back on)",
                missing.display()
            );
        }
        let state_dir = default_state_dir(&home);
        Ok(Config {
            source: Source::AppSettings(settings),
            service: ServiceConfig::new(data_dir, &home),
            env_file: None,
            database: state_dir.join("gateway.sqlite"),
            state_dir,
            claude: claude_config(ClaudeFile::default())?,
            max_sessions: 4,
            idle_minutes: 30,
            home,
        })
    }
}

fn claude_config(f: ClaudeFile) -> Result<ClaudeConfig> {
    let mode = f.permission_mode.unwrap_or_else(|| "acceptEdits".into());
    if !CLAUDE_PERMISSION_MODES.contains(&mode.as_str()) {
        bail!(
            "claude.permission_mode {mode:?} is not one of {}",
            CLAUDE_PERMISSION_MODES.join(", ")
        );
    }
    Ok(ClaudeConfig {
        permission_mode: mode,
        allowed_tools: f.allowed_tools,
        models: Vec::new(),
        levels: Vec::new(),
    })
}
