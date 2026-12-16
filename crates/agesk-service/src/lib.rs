//! `agesk-service`: the boundary between the UI and the disk.
//!
//! [`AgeskService`] is the only way the UI reads or writes agent folders. It is a *sync*
//! trait: the UI calls it inside nsh's `blocking`, a future `RemoteService` can use a
//! blocking HTTP client. Every argument and result is an `agesk-protocol` type, so the
//! same calls can travel over the network unchanged.
//!
//! [`LocalService`] implements it on top of `agesk-core`, directly on the local disk.

mod local;
mod templates;

pub use agesk_protocol as protocol;
pub use local::{LocalService, ServiceConfig, default_settings, expand_home};
pub use templates::persona_templates;

use agesk_protocol::*;
use std::path::PathBuf;

/// Everything the UI can ask of agesk. See `PROMPT.md` §3.
pub trait AgeskService: Send + Sync {
    // --- agents -----------------------------------------------------------------
    fn list_agents(&self) -> Result<Vec<AgentSummary>, AgeskError>;
    fn get_agent(&self, id: &AgentId) -> Result<AgentDetail, AgeskError>;
    /// Reads an editable persona file or a read-only persona layer of the agent.
    fn read_persona(&self, id: &AgentId, file: &PersonaFileId) -> Result<PersonaDoc, AgeskError>;
    /// Saves an editable persona file if its revision is still `expected_rev`.
    fn save_persona(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
        text: &str,
        expected_rev: Rev,
    ) -> Result<Rev, AgeskError>;
    /// Saves `text` next to the persona file under a new name ("save as copy" on conflict).
    fn save_persona_copy(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
        text: &str,
    ) -> Result<PathBuf, AgeskError>;
    /// Backups of a persona file, newest first.
    fn persona_versions(
        &self,
        id: &AgentId,
        file: &PersonaFileId,
    ) -> Result<Vec<FileVersion>, AgeskError>;
    fn create_agent(&self, req: CreateAgentRequest) -> Result<AgentId, AgeskError>;
    fn adopt_agent(&self, req: AdoptRequest) -> Result<AgentId, AgeskError>;
    fn set_channels(
        &self,
        id: &AgentId,
        channels: Vec<ChannelBinding>,
        expected_rev: Rev,
    ) -> Result<Rev, AgeskError>;
    /// A runtime config file of the agent, redacted.
    fn read_config(&self, id: &AgentId, file: &ConfigFileId) -> Result<RedactedDoc, AgeskError>;
    fn persona_templates(&self) -> Vec<PersonaTemplate>;

    // --- skills -----------------------------------------------------------------
    fn list_skills(&self) -> Result<Vec<SkillSummary>, AgeskError>;
    fn validate_skill(&self, id: &SkillId) -> Result<Vec<SkillIssue>, AgeskError>;
    fn read_skill(&self, id: &SkillId) -> Result<SkillDoc, AgeskError>;
    fn save_skill(&self, id: &SkillId, text: &str, expected_rev: Rev) -> Result<Rev, AgeskError>;
    fn create_skill(&self, req: CreateSkillRequest) -> Result<SkillId, AgeskError>;
    /// Moves a library skill to agesk's trash (`<data_dir>/trash`). Returns where it went.
    fn delete_skill(&self, id: &SkillId) -> Result<PathBuf, AgeskError>;
    fn attach_skill(
        &self,
        agent: &AgentId,
        skill: &SkillId,
        mode: AttachMode,
    ) -> Result<(), AgeskError>;
    fn detach_skill(&self, agent: &AgentId, skill: &SkillId) -> Result<(), AgeskError>;

    // --- app --------------------------------------------------------------------
    fn settings(&self) -> Result<Settings, AgeskError>;
    fn save_settings(&self, settings: Settings) -> Result<(), AgeskError>;
    /// agesk's own data folder (settings, registry, history, trash).
    fn data_dir(&self) -> PathBuf;
    fn rescan(&self) -> Result<ScanReport, AgeskError>;
}
