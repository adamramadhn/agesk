//! A runtime child process speaking JSONL on stdio: spawn, write records, read records
//! (split on LF only, as Pi's rpc.md requires), keep a stderr tail, shut down politely.

use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

const STDERR_LINES: usize = 20;

/// The writing half, shared with the reader task (it answers Pi's dialogs and Claude's
/// control requests).
pub type Stdin = Arc<tokio::sync::Mutex<Option<ChildStdin>>>;

pub struct Proc {
    child: Child,
    pub stdin: Stdin,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
}

pub fn debug_enabled() -> bool {
    std::env::var_os("AGESK_GATEWAY_DEBUG").is_some_and(|v| !v.is_empty() && v != "0")
}

impl Proc {
    /// Starts `program args` in `cwd`, in its own process group (so tools it started go
    /// with it on shutdown). Returns the process and its stdout.
    pub fn spawn(program: &Path, args: &[String], cwd: &Path) -> Result<(Proc, ChildStdout)> {
        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // A gateway started from inside a Claude Code session must not look nested.
            .env_remove("CLAUDECODE")
            .process_group(0)
            .kill_on_drop(true);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("starting {}", program.display()))?;
        let stdin = child.stdin.take().context("no stdin")?;
        let stdout = child.stdout.take().context("no stdout")?;
        let stderr = child.stderr.take().context("no stderr")?;
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let name = program
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        tokio::spawn(read_stderr(stderr, tail.clone(), name));
        Ok((
            Proc {
                child,
                stdin: Arc::new(tokio::sync::Mutex::new(Some(stdin))),
                stderr_tail: tail,
            },
            stdout,
        ))
    }

    /// `false` once the process has exited.
    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub async fn send(&self, record: &Value) -> Result<()> {
        write_record(&self.stdin, record).await
    }

    /// The last stderr lines, for an error message when the process dies.
    pub fn stderr_tail(&self) -> String {
        tail_text(&self.stderr_tail)
    }

    pub fn tail_handle(&self) -> Arc<Mutex<VecDeque<String>>> {
        self.stderr_tail.clone()
    }

    /// Closes stdin (the runtimes' orderly shutdown), then SIGTERM, then SIGKILL, to the
    /// whole process group.
    pub async fn shutdown(mut self) {
        self.stdin.lock().await.take();
        if tokio::time::timeout(Duration::from_secs(5), self.child.wait())
            .await
            .is_ok()
        {
            return;
        }
        if let Some(pid) = self.child.id() {
            // SAFETY: kill(2) on our own child's process group.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGTERM);
            }
        }
        if tokio::time::timeout(Duration::from_secs(3), self.child.wait())
            .await
            .is_err()
        {
            if let Some(pid) = self.child.id() {
                // SAFETY: as above.
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = self.child.wait().await;
        }
    }
}

pub fn tail_text(tail: &Mutex<VecDeque<String>>) -> String {
    let t = tail.lock().unwrap_or_else(|e| e.into_inner());
    t.iter().cloned().collect::<Vec<_>>().join("\n")
}

pub async fn write_record(stdin: &Stdin, record: &Value) -> Result<()> {
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    let mut guard = stdin.lock().await;
    let w = guard
        .as_mut()
        .ok_or_else(|| anyhow!("the runtime is shutting down"))?;
    w.write_all(&line).await.context("writing to the runtime")?;
    w.flush().await.context("writing to the runtime")?;
    Ok(())
}

/// Reads JSONL records, splitting on LF only. `None` at EOF. Lines that are not JSON
/// objects are skipped (logged in debug mode).
pub struct Records<R> {
    reader: BufReader<R>,
    buf: Vec<u8>,
}

impl<R: AsyncRead + Unpin> Records<R> {
    pub fn new(r: R) -> Self {
        Self {
            reader: BufReader::new(r),
            buf: Vec::new(),
        }
    }

    pub async fn next(&mut self) -> Option<Value> {
        loop {
            self.buf.clear();
            match self.reader.read_until(b'\n', &mut self.buf).await {
                Ok(0) | Err(_) => return None,
                Ok(_) => {}
            }
            let mut line = &self.buf[..];
            if line.ends_with(b"\n") {
                line = &line[..line.len() - 1];
            }
            if line.ends_with(b"\r") {
                line = &line[..line.len() - 1];
            }
            if line.is_empty() {
                continue;
            }
            match serde_json::from_slice::<Value>(line) {
                Ok(v) if v.is_object() => return Some(v),
                _ => {
                    if debug_enabled() {
                        eprintln!("[runtime] non-JSON stdout line skipped");
                    }
                }
            }
        }
    }
}

async fn read_stderr(
    stderr: tokio::process::ChildStderr,
    tail: Arc<Mutex<VecDeque<String>>>,
    name: String,
) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if debug_enabled() {
            eprintln!("[{name} stderr] {line}");
        }
        let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
        if t.len() == STDERR_LINES {
            t.pop_front();
        }
        t.push_back(line);
    }
}
