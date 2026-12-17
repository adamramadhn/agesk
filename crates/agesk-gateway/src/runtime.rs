//! The runtimes' CLIs on this machine: where they are, their version, and whether their
//! `--help` lists every flag the runners pass.

use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

/// Flags `ClaudeRunner` passes (checked against `claude --help`).
pub const CLAUDE_FLAGS: &[&str] = &[
    "--print",
    "--input-format",
    "--output-format",
    "--verbose",
    "--include-partial-messages",
    "--session-id",
    "--resume",
    "--permission-mode",
    "--allowedTools",
    "--model",
    "--effort",
];

/// Flags `PiRunner` passes (checked against `pi --help`).
pub const PI_FLAGS: &[&str] = &[
    "--mode",
    "--session-dir",
    "--provider",
    "--model",
    "--thinking",
];

pub struct Probe {
    pub program: &'static str,
    pub path: Option<PathBuf>,
    pub version: Option<String>,
    pub missing_flags: Vec<&'static str>,
    pub error: Option<String>,
}

/// `program` on `$PATH`.
pub fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(program))
        .find(|p| is_executable(p))
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

async fn run(path: &Path, arg: &str) -> Result<String, String> {
    let out = tokio::time::timeout(
        Duration::from_secs(20),
        Command::new(path)
            .arg(arg)
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| format!("`{arg}` timed out"))?
    .map_err(|e| format!("`{arg}`: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!("`{arg}` exited with {}", out.status))
    }
}

pub async fn probe(program: &'static str, flags: &[&'static str]) -> Probe {
    let mut p = Probe {
        program,
        path: which(program),
        version: None,
        missing_flags: Vec::new(),
        error: None,
    };
    let Some(path) = p.path.clone() else {
        p.error = Some("not found on PATH".into());
        return p;
    };
    match run(&path, "--version").await {
        Ok(v) => p.version = v.lines().next().map(|l| l.trim().to_owned()),
        Err(e) => p.error = Some(e),
    }
    match run(&path, "--help").await {
        Ok(help) => {
            p.missing_flags = flags
                .iter()
                .copied()
                .filter(|f| !help_has_flag(&help, f))
                .collect();
        }
        Err(e) => p.error = Some(e),
    }
    p
}

/// Whether `flag` appears in `help` as a whole word (not as the start of a longer flag).
fn help_has_flag(help: &str, flag: &str) -> bool {
    help.match_indices(flag).any(|(i, _)| {
        let next = help[i + flag.len()..].chars().next();
        !matches!(next, Some(c) if c.is_ascii_alphanumeric() || c == '-')
    })
}
