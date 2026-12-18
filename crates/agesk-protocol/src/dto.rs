//! Data the service returns and takes (`AgeskService` in `agesk-service`).

use crate::channel::ChannelBinding;
use crate::ids::{AgentId, ConfigFileId, PersonaFileId, Rev, SkillId};
use crate::message::ThinkingLevel;
use crate::secret::{SecretRef, SecretStatus};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The agent runtimes agesk supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeKind {
    ClaudeCode,
    Pi,
    Generic,
}

impl RuntimeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeKind::ClaudeCode => "claude-code",
            RuntimeKind::Pi => "pi",
            RuntimeKind::Generic => "generic",
        }
    }
}

/// Where an agent's manifest lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestStorage {
    /// `agent.toml` in the agent's folder (project agents).
    Inline,
    /// `<data_dir>/agents/<id>.toml` pointing at the folder (global runtime folders).
    Registry,
    /// No manifest yet: derived in memory by the adapter until the user adopts the agent.
    Ephemeral,
}

/// `model = { provider, id, thinking }` of a manifest. Every field is optional.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<ThinkingLevel>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Warning,
    Error,
}

/// A problem found in a manifest, a skill, a channel binding or a request.
///
/// `code` is stable and machine-readable (see [`issue_code`]); `message` names the cause.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

/// Issues of a skill (same shape as every other issue).
pub type SkillIssue = Issue;

/// Stable issue codes.
pub mod issue_code {
    pub const MANIFEST_PARSE: &str = "manifest_parse";
    pub const MANIFEST_SCHEMA: &str = "manifest_schema";
    pub const DUPLICATE_AGENT_ID: &str = "duplicate_agent_id";
    pub const SKILL_NO_FRONTMATTER: &str = "skill_no_frontmatter";
    pub const SKILL_FRONTMATTER_PARSE: &str = "skill_frontmatter_parse";
    pub const SKILL_NAME_INVALID: &str = "skill_name_invalid";
    pub const SKILL_NAME_FOLDER_MISMATCH: &str = "skill_name_folder_mismatch";
    pub const SKILL_DESCRIPTION_MISSING: &str = "skill_description_missing";
    pub const SKILL_DESCRIPTION_TOO_LONG: &str = "skill_description_too_long";
    pub const SKILL_DUPLICATE: &str = "skill_duplicate";
    pub const SKILL_BROKEN_LINK: &str = "skill_broken_link";
    pub const SKILL_DRIFT: &str = "skill_drift";
    pub const CHANNEL_TOKEN_SHARED: &str = "channel_token_shared";
    pub const CHANNEL_TOKEN_MISSING: &str = "channel_token_missing";
    pub const CHANNEL_NO_ALLOWED_USERS: &str = "channel_no_allowed_users";
    pub const SECRET_UNRESOLVED: &str = "secret_unresolved";
}

/// An agent in the sidebar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentSummary {
    pub id: AgentId,
    pub name: String,
    pub runtime: RuntimeKind,
    /// The agent's folder (canonical).
    pub path: PathBuf,
    pub storage: ManifestStorage,
    /// Whether agesk may write in the agent's folder (its root is `writable`).
    pub writable: bool,
    /// Problems with the manifest or the folder; the sidebar shows a badge when any is an error.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<Issue>,
}

impl AgentSummary {
    /// `false` for an agent with no manifest on disk yet ("not adopted").
    pub fn adopted(&self) -> bool {
        self.storage != ManifestStorage::Ephemeral
    }
}

/// A persona file of an agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonaFileRef {
    pub id: PersonaFileId,
    pub path: PathBuf,
    /// `false` for layers the runtime also loads but agesk shows read-only (parent folders, globals).
    pub editable: bool,
    /// Whether the file exists yet (an adapter's default persona may not).
    pub exists: bool,
}

/// A persona file's content and revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonaDoc {
    pub file: PersonaFileId,
    pub path: PathBuf,
    pub text: String,
    /// Pass back to `save_persona`; [`Rev::absent`] for a file that does not exist yet.
    pub rev: Rev,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachMode {
    /// A relative symlink to the library's folder (the default).
    Symlink,
    /// A copy of the folder; drift from the library is detected by hash.
    Copy,
}

/// How a skill sits in an agent's skills folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AttachState {
    /// A symlink into a library.
    Linked { target: PathBuf },
    /// A copy of a library skill; `drift` when the contents differ now.
    Copied { drift: bool },
    /// A skill that exists only in this agent.
    Local,
    /// A symlink whose target is missing.
    Broken { target: PathBuf },
}

/// A skill in an agent's skills folder(s).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedSkill {
    pub skill: SkillId,
    pub path: PathBuf,
    #[serde(flatten)]
    pub state: AttachState,
}

/// Where a skill of the skill list lives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum SkillSource {
    /// In a library. `managed_externally`: listed in the `skills` CLI lock file, so agesk only links it.
    Library {
        library: PathBuf,
        managed_externally: bool,
    },
    /// Only in one agent's skills folder.
    Agent { agent: AgentId },
}

/// A skill of the skill list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSummary {
    pub id: SkillId,
    pub description: String,
    pub path: PathBuf,
    #[serde(flatten)]
    pub source: SkillSource,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<SkillIssue>,
    /// Agents whose skills folders have it (linked, copied or local).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<AgentId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Normal,
    /// The name matches the secret policy: shown by name only, never read.
    Secret,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileKind {
    File { size: u64 },
    Dir,
    Symlink { target: PathBuf },
}

/// A file of the Files tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Relative to the agent's folder.
    pub path: PathBuf,
    #[serde(flatten)]
    pub kind: FileKind,
    pub sensitivity: Sensitivity,
}

/// A runtime config file of the Config tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigFileRef {
    pub id: ConfigFileId,
    pub path: PathBuf,
    pub sensitivity: Sensitivity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocFormat {
    Json,
    Yaml,
    Toml,
    Markdown,
    Text,
}

/// A config file with every sensitive value replaced, ready to show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactedDoc {
    pub file: ConfigFileId,
    pub path: PathBuf,
    pub format: DocFormat,
    pub text: String,
    /// Dotted paths of the values that were redacted (`env.ANTHROPIC_API_KEY`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub redacted: Vec<String>,
}

/// A secret reference used by an agent and whether it resolves where it was checked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretCheck {
    pub reference: SecretRef,
    pub status: SecretStatus,
}

/// Everything the detail pane shows about one agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentDetail {
    pub summary: AgentSummary,
    /// The runtime's cwd, relative to the agent's folder (`.` by default).
    pub workdir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSpec>,
    /// Persona files agesk edits, in the order the runtime prefers them.
    pub persona_files: Vec<PersonaFileRef>,
    /// Other persona layers the runtime also loads, shown read-only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub persona_layers: Vec<PersonaFileRef>,
    #[serde(default)]
    pub skills: Vec<AttachedSkill>,
    #[serde(default)]
    pub config_files: Vec<ConfigFileRef>,
    #[serde(default)]
    pub files: Vec<FileEntry>,
    /// `files` stopped at the listing limit: the folder holds more entries than shown.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub files_truncated: bool,
    #[serde(default)]
    pub channels: Vec<ChannelBinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<SecretCheck>,
    /// The manifest's revision for `set_channels`; `None` while the agent is not adopted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_rev: Option<Rev>,
}

/// Input of the new-agent wizard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CreateAgentRequest {
    pub name: String,
    /// Derived from `name` when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<AgentId>,
    pub runtime: RuntimeKind,
    /// The folder the agent's folder is created in (inside a writable root).
    pub parent_dir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persona_template: Option<String>,
    #[serde(default)]
    pub skills: Vec<SkillId>,
    #[serde(default)]
    pub channels: Vec<ChannelBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSpec>,
}

/// The manifest fields the agent's settings form edits. Channels have their own call
/// (`set_channels`); id, runtime and storage do not change after adoption.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentEdit {
    pub name: String,
    /// The runtime's cwd, relative to the agent's folder (`.` for the folder itself).
    pub workdir: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSpec>,
}

/// Input of Adopt: write a manifest for an existing folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdoptRequest {
    pub path: PathBuf,
    pub runtime: RuntimeKind,
    pub id: AgentId,
    pub name: String,
    /// `Inline` or `Registry`; `Ephemeral` is refused.
    pub storage: ManifestStorage,
    /// Copy the agent's local skills into this library (copy, never move).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy_skills_to: Option<PathBuf>,
}

/// Result of a rescan.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanReport {
    pub agents: usize,
    pub skills: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<Issue>,
    pub duration_ms: u64,
}

// --- settings and the extra service calls the UI needs --------------------------

fn default_keep_versions() -> usize {
    20
}

/// A folder agesk scans for agents (`[[roots]]` of `settings.toml`).
///
/// A leading `~/` in `path` means the user's home folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootSetting {
    pub path: PathBuf,
    /// The runtime to try first in this root; also makes the root itself an agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeKind>,
    /// Whether agesk may write inside this root. Off by default.
    #[serde(default)]
    pub writable: bool,
}

/// A skill library (`[[libraries]]` of `settings.toml`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibrarySetting {
    pub path: PathBuf,
    /// Whether agesk may create, edit or delete skills here. Off by default.
    #[serde(default)]
    pub writable: bool,
}

/// agesk's settings, stored as `<data_dir>/settings.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub roots: Vec<RootSetting>,
    #[serde(default)]
    pub libraries: Vec<LibrarySetting>,
    /// The env file of `agesk-gateway`; `env:` references are checked against its names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_env_file: Option<PathBuf>,
    /// Backups kept per file in `<data_dir>/history`.
    #[serde(default = "default_keep_versions")]
    pub keep_versions: usize,
    /// An app name or path to open files with ("Open in editor"); the system default when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_editor: Option<String>,
}

/// A `SKILL.md` and whether agesk may save it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDoc {
    pub id: SkillId,
    pub path: PathBuf,
    pub text: String,
    pub rev: Rev,
    pub editable: bool,
    /// Why the skill is read-only (managed by the `skills` CLI, library not writable).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
}

/// Input of "New skill".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateSkillRequest {
    pub name: SkillId,
    pub description: String,
    /// The library to create it in; the first writable library when `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<PathBuf>,
}

/// A built-in persona template of the new-agent wizard. `{name}` in `text` is replaced.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonaTemplate {
    pub id: String,
    pub name: String,
    pub text: String,
}

/// The command that starts an agent's runtime in its folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchCommand {
    /// The runtime's working folder: the agent's folder plus its workdir.
    pub cwd: PathBuf,
    pub program: String,
    pub args: Vec<String>,
}

/// A prepared launch: the command, and a script the user's terminal app can open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchScript {
    pub command: LaunchCommand,
    /// The command as one shell line, for display.
    pub shell_line: String,
    /// `<data_dir>/launch/<id>.command` on macOS, `<id>.sh` elsewhere; executable.
    pub script: PathBuf,
}

/// One model of the model picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelChoice {
    /// Written to the manifest as `model.id`.
    pub id: String,
    pub label: String,
}

/// A provider and its models, as the model picker groups them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProvider {
    /// Written to the manifest as `model.provider`.
    pub id: String,
    pub label: String,
    /// Declared by the runtime's own config (Pi's `models.json`), not agesk's catalog.
    #[serde(default)]
    pub from_runtime_config: bool,
    pub models: Vec<ModelChoice>,
}

/// The model picker's choices for one runtime.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCatalog {
    pub providers: Vec<ModelProvider>,
    /// The thinking levels the runtime takes, in order.
    pub thinking: Vec<ThinkingLevel>,
}

/// A backup of a file agesk overwrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileVersion {
    pub path: PathBuf,
    /// Milliseconds since the Unix epoch.
    pub saved_at_ms: u64,
}
