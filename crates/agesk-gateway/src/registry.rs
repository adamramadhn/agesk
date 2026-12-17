//! The agents the gateway can run, read through `LocalService`. The gateway only calls
//! its read methods, always on the blocking pool (the service does blocking disk IO).

use crate::config::{Config, default_env_file};
use agesk_protocol::{AgentDetail, AgentId, AgentSummary};
use agesk_service::{AgeskService, LocalService, expand_home};
use anyhow::{Context, Result, anyhow};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct Registry {
    svc: Arc<LocalService>,
    env_file: PathBuf,
}

impl Registry {
    pub async fn open(cfg: &Config) -> Result<Registry> {
        let service_cfg = cfg.service.clone();
        let svc = tokio::task::spawn_blocking(move || LocalService::new(service_cfg))
            .await?
            .map_err(|e| anyhow!("{e}"))
            .context("opening the agent registry")?;
        let svc = Arc::new(svc);
        let env_file = match &cfg.env_file {
            Some(p) => p.clone(),
            None => {
                let s = svc.clone();
                let settings = tokio::task::spawn_blocking(move || s.settings())
                    .await?
                    .map_err(|e| anyhow!("{e}"))?;
                settings
                    .gateway_env_file
                    .map(|p| expand_home(&cfg.home, &p))
                    .unwrap_or_else(|| default_env_file(&cfg.home))
            }
        };
        Ok(Registry { svc, env_file })
    }

    /// The env file `env:` references resolve against.
    pub fn env_file(&self) -> &PathBuf {
        &self.env_file
    }

    pub async fn agents(&self) -> Result<Vec<AgentSummary>> {
        let s = self.svc.clone();
        tokio::task::spawn_blocking(move || s.list_agents())
            .await?
            .map_err(|e| anyhow!("{e}"))
    }

    pub async fn agent(&self, id: &AgentId) -> Result<AgentDetail> {
        let s = self.svc.clone();
        let id = id.clone();
        tokio::task::spawn_blocking(move || s.get_agent(&id))
            .await?
            .map_err(|e| anyhow!("{e}"))
    }

    /// The agent named on the command line (`AgentId` syntax checked first).
    pub async fn find(&self, id: &str) -> Result<AgentDetail> {
        let parsed = AgentId::new(id).map_err(|e| anyhow!("{id:?} is not an agent id: {e}"))?;
        self.agent(&parsed)
            .await
            .with_context(|| format!("agent {id}"))
    }
}
