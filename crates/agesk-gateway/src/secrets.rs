//! Resolving `env:NAME` references from the gateway's env file. Values are read only
//! for the names asked for, and never logged or shown.

use agesk_protocol::SecretRef;
use anyhow::{Result, bail};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// A secret value. `Debug` never prints it.
#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// The value of `reference` in `env_file`. Refuses a file others can read.
pub fn resolve(env_file: &Path, reference: &SecretRef) -> Result<Secret> {
    let SecretRef::Env(name) = reference else {
        bail!("{reference}: the gateway resolves only env: references");
    };
    let meta =
        std::fs::metadata(env_file).map_err(|e| anyhow::anyhow!("{}: {e}", env_file.display()))?;
    if meta.permissions().mode() & 0o077 != 0 {
        bail!(
            "{} can be read by other users: run `chmod 600` on it",
            env_file.display()
        );
    }
    let text = std::fs::read_to_string(env_file)
        .map_err(|e| anyhow::anyhow!("{}: {e}", env_file.display()))?;
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((n, value)) = line.split_once('=') else {
            continue;
        };
        if n.trim() != name {
            continue;
        }
        let v = value.trim();
        let v = v
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(v);
        if v.is_empty() {
            bail!("{reference} is empty in {}", env_file.display());
        }
        return Ok(Secret(v.to_owned()));
    }
    bail!("{reference} is not set in {}", env_file.display())
}
