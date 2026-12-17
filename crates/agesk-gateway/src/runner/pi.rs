//! Pi: `pi --mode rpc --session-dir <state>/pi/<agent>` in the agent's folder (Pi's
//! docs/rpc.md, rpc-commands.md, json.md). Commands carry an `id` and get a `response`
//! with it; a turn ends at `agent_settled`. A stored session is reopened with
//! `--session <file>`.

use super::proc::{Proc, Records, Stdin, debug_enabled, tail_text, write_record};
use super::{
    AgentSpec, Choices, Events, Runner, RunnerEvent, SessionRef, model_args, parse_thinking,
    thinking_name,
};
use crate::runtime::which;
use agesk_protocol::{RuntimeKind, ThinkingLevel};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

#[derive(Default)]
struct Shared {
    busy: AtomicBool,
    pending: Mutex<HashMap<String, oneshot::Sender<Value>>>,
}

pub struct PiRunner {
    program: PathBuf,
    agent: AgentSpec,
    session_dir: PathBuf,
    /// The session file to open at the next start (`--session`), then the current one.
    session: Option<SessionRef>,
    proc: Option<Proc>,
    shared: Arc<Shared>,
    events: Events,
    next_id: u64,
}

impl PiRunner {
    pub fn new(
        agent: &AgentSpec,
        session_dir: PathBuf,
        session: Option<SessionRef>,
        events: Events,
    ) -> Result<PiRunner> {
        let program = which("pi").context("`pi` is not on PATH")?;
        Ok(PiRunner {
            program,
            agent: agent.clone(),
            session_dir,
            session,
            proc: None,
            shared: Arc::new(Shared::default()),
            events,
            next_id: 0,
        })
    }

    async fn ensure_started(&mut self) -> Result<()> {
        if let Some(p) = &mut self.proc {
            if p.is_alive() {
                return Ok(());
            }
            self.stop_process().await;
        }
        std::fs::create_dir_all(&self.session_dir)
            .with_context(|| format!("creating {}", self.session_dir.display()))?;
        let mut args = vec![
            "--mode".to_owned(),
            "rpc".to_owned(),
            "--session-dir".to_owned(),
            self.session_dir.to_string_lossy().into_owned(),
        ];
        // A session file Pi never wrote (no message yet) cannot be reopened: start fresh.
        if let Some(s) = &self.session
            && std::path::Path::new(&s.id).is_file()
        {
            args.extend(["--session".to_owned(), s.id.clone()]);
        }
        args.extend(model_args(
            RuntimeKind::Pi,
            self.agent.model.as_ref(),
            None,
            None,
        ));
        if debug_enabled() {
            eprintln!("[pi] {}", args.join(" "));
        }
        let (proc, stdout) = Proc::spawn(&self.program, &args, &self.agent.cwd)?;
        tokio::spawn(read_loop(
            Records::new(stdout),
            proc.stdin.clone(),
            proc.tail_handle(),
            self.shared.clone(),
            self.events.clone(),
        ));
        self.proc = Some(proc);
        if let Err(e) = self.refresh_session().await {
            self.stop_process().await;
            return Err(e);
        }
        Ok(())
    }

    async fn refresh_session(&mut self) -> Result<()> {
        let state = self.request(json!({"type": "get_state"}), 60).await?;
        if let Some(file) = state["sessionFile"].as_str() {
            self.session = Some(SessionRef {
                id: file.to_owned(),
                started: std::path::Path::new(file).is_file(),
            });
        }
        Ok(())
    }

    /// Sends a command and waits for its response's `data`.
    async fn request(&mut self, mut cmd: Value, timeout_secs: u64) -> Result<Value> {
        let proc = self.proc.as_ref().context("pi is not running")?;
        self.next_id += 1;
        let id = format!("agesk-{}", self.next_id);
        cmd["id"] = Value::String(id.clone());
        let (tx, rx) = oneshot::channel();
        self.shared
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), tx);
        proc.send(&cmd).await?;
        let command = cmd["type"].as_str().unwrap_or("command").to_owned();
        let resp = tokio::time::timeout(Duration::from_secs(timeout_secs), rx)
            .await
            .map_err(|_| anyhow!("pi did not answer {command}"))?
            .map_err(|_| {
                anyhow!(
                    "pi exited{}",
                    self.proc
                        .as_ref()
                        .map(|p| format!(": {}", p.stderr_tail()))
                        .unwrap_or_default()
                )
            })?;
        if resp["success"] != true {
            bail!("{command}: {}", resp["error"].as_str().unwrap_or("failed"));
        }
        Ok(resp["data"].clone())
    }

    async fn stop_process(&mut self) {
        if let Some(p) = self.proc.take() {
            p.shutdown().await;
        }
        self.shared.busy.store(false, Ordering::SeqCst);
    }

    fn refuse_while_busy(&self, what: &str) -> Result<()> {
        if self.is_busy() {
            bail!("{what} is not possible during a turn: /stop first");
        }
        Ok(())
    }
}

impl Runner for PiRunner {
    async fn prompt(&mut self, text: &str) -> Result<()> {
        self.ensure_started().await?;
        let mut cmd = json!({"type": "prompt", "message": text});
        let was_busy = self.shared.busy.swap(true, Ordering::SeqCst);
        if was_busy {
            cmd["streamingBehavior"] = "followUp".into();
        }
        let data = match self.request(cmd, 60).await {
            Ok(d) => d,
            Err(e) => {
                if !was_busy {
                    self.shared.busy.store(false, Ordering::SeqCst);
                }
                return Err(e);
            }
        };
        if let Some(s) = &mut self.session {
            s.started = true;
        }
        // Consumed by an extension command: no run, so no agent_settled will come.
        if data["disposition"] == "handled" && !was_busy {
            self.shared.busy.store(false, Ordering::SeqCst);
            let _ = self.events.send(RunnerEvent::Settled { aborted: false });
        }
        Ok(())
    }

    async fn abort(&mut self) -> Result<()> {
        if self.proc.is_none() || !self.is_busy() {
            return Ok(());
        }
        self.request(json!({"type": "clear_queue"}), 10).await?;
        self.request(json!({"type": "abort"}), 60).await.map(|_| ())
    }

    async fn new_session(&mut self) -> Result<()> {
        self.refuse_while_busy("/new")?;
        if self.proc.is_none() {
            // The next start opens a fresh session.
            self.session = None;
            return Ok(());
        }
        let data = self.request(json!({"type": "new_session"}), 30).await?;
        if data["cancelled"] == true {
            bail!("an extension cancelled the new session");
        }
        self.refresh_session().await
    }

    async fn switch_session(&mut self, session: &SessionRef) -> Result<()> {
        self.refuse_while_busy("/switch")?;
        if self.proc.is_none() {
            self.session = Some(session.clone());
            return Ok(());
        }
        let data = self
            .request(
                json!({"type": "switch_session", "sessionPath": session.id}),
                30,
            )
            .await?;
        if data["cancelled"] == true {
            bail!("an extension cancelled the switch");
        }
        self.refresh_session().await
    }

    async fn compact(&mut self, instructions: Option<&str>) -> Result<Option<String>> {
        self.refuse_while_busy("/compact")?;
        self.ensure_started().await?;
        let mut cmd = json!({"type": "compact"});
        if let Some(i) = instructions.filter(|i| !i.trim().is_empty()) {
            cmd["customInstructions"] = i.trim().into();
        }
        let data = self.request(cmd, 600).await?;
        Ok(Some(
            match (
                data["tokensBefore"].as_u64(),
                data["estimatedTokensAfter"].as_u64(),
            ) {
                (Some(b), Some(a)) => format!("compacted: {b} → about {a} tokens"),
                _ => "compacted".to_owned(),
            },
        ))
    }

    async fn set_model(&mut self, model: &str) -> Result<()> {
        self.refuse_while_busy("/model")?;
        self.ensure_started().await?;
        let model = model.trim();
        let (provider, id) = match model.split_once('/') {
            Some((p, i)) => (p.to_owned(), i.to_owned()),
            None => {
                let state = self.request(json!({"type": "get_state"}), 30).await?;
                let p = state["model"]["provider"]
                    .as_str()
                    .context("no current provider: use /model <provider>/<id>")?;
                (p.to_owned(), model.to_owned())
            }
        };
        self.request(
            json!({"type": "set_model", "provider": provider, "modelId": id}),
            30,
        )
        .await
        .map(|_| ())
    }

    async fn set_thinking(&mut self, level: Option<ThinkingLevel>) -> Result<()> {
        self.refuse_while_busy("/thinking")?;
        let Some(level) = level else {
            bail!("Pi has no default level to go back to: pick one");
        };
        self.ensure_started().await?;
        self.request(
            json!({"type": "set_thinking_level", "level": thinking_name(level)}),
            30,
        )
        .await
        .map(|_| ())
    }

    async fn choices(&mut self) -> Result<Choices> {
        self.ensure_started().await?;
        let models = self
            .request(json!({"type": "get_available_models"}), 30)
            .await?;
        let list = models["models"].as_array().cloned().unwrap_or_default();
        let providers: std::collections::BTreeSet<&str> =
            list.iter().filter_map(|m| m["provider"].as_str()).collect();
        let several = providers.len() > 1;
        let models = list
            .iter()
            .filter_map(|m| {
                let p = m["provider"].as_str()?;
                let id = m["id"].as_str()?;
                let name = m["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
                let label = if several {
                    format!("{p} · {name}")
                } else {
                    name.to_owned()
                };
                Some((format!("{p}/{id}"), label))
            })
            .collect();
        let state = self.request(json!({"type": "get_state"}), 30).await?;
        let current_model = match (
            state["model"]["provider"].as_str(),
            state["model"]["id"].as_str(),
        ) {
            (Some(p), Some(i)) => Some(format!("{p}/{i}")),
            _ => None,
        };
        let levels = self
            .request(json!({"type": "get_available_thinking_levels"}), 30)
            .await?;
        let levels = levels["levels"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|l| l.as_str().and_then(parse_thinking))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Choices {
            models,
            current_model,
            levels,
            current_level: state["thinkingLevel"].as_str().and_then(parse_thinking),
            has_default: false,
        })
    }

    async fn status(&mut self) -> Result<String> {
        self.ensure_started().await?;
        let s = self.request(json!({"type": "get_state"}), 30).await?;
        let model = match (s["model"]["provider"].as_str(), s["model"]["id"].as_str()) {
            (Some(p), Some(i)) => format!("{p}/{i}"),
            (None, Some(i)) => i.to_owned(),
            _ => "none".into(),
        };
        Ok(format!(
            "runtime   pi\nsession   {}\nmodel     {model}\nthinking  {}\nmessages  {}\nbusy      {}",
            s["sessionId"].as_str().unwrap_or("?"),
            s["thinkingLevel"].as_str().unwrap_or("?"),
            s["messageCount"].as_u64().unwrap_or(0),
            s["isStreaming"].as_bool().unwrap_or(false),
        ))
    }

    fn session(&self) -> Option<SessionRef> {
        self.session.clone()
    }

    fn is_busy(&self) -> bool {
        self.shared.busy.load(Ordering::SeqCst)
    }

    async fn shutdown(&mut self) {
        self.stop_process().await;
    }
}

fn message_text(m: &Value) -> String {
    match &m["content"] {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

async fn read_loop(
    mut records: Records<tokio::process::ChildStdout>,
    stdin: Stdin,
    tail: Arc<Mutex<VecDeque<String>>>,
    shared: Arc<Shared>,
    events: Events,
) {
    let mut had_text = false;
    let mut last_text = String::new();
    while let Some(r) = records.next().await {
        if debug_enabled() {
            let t = r["type"].as_str().unwrap_or("?");
            if t != "message_update" {
                let extra = match t {
                    "response" => format!(" {} {}", r["command"], r["success"]),
                    "agent_settled" => format!(" aborted={}", r["aborted"]),
                    "queue_update" => format!(" {} {}", r["steering"], r["followUp"]),
                    "message_end" | "message_start" => format!(" {}", r["message"]["role"]),
                    _ => String::new(),
                };
                eprintln!("[pi] < {t}{extra}");
            }
        }
        match r["type"].as_str().unwrap_or("") {
            "response" => match r["id"].as_str() {
                Some(id) => {
                    let tx = shared
                        .pending
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(id);
                    if let Some(tx) = tx {
                        let _ = tx.send(r.clone());
                    }
                }
                None => {
                    let msg = r["error"].as_str().unwrap_or("pi rejected a command");
                    let _ = events.send(RunnerEvent::Error(msg.to_owned()));
                }
            },
            "message_update" => {
                let e = &r["assistantMessageEvent"];
                match e["type"].as_str() {
                    Some("text_start") if had_text => {
                        let _ = events.send(RunnerEvent::TextDelta("\n\n".into()));
                    }
                    Some("text_delta") => {
                        if let Some(d) = e["delta"].as_str() {
                            had_text = true;
                            let _ = events.send(RunnerEvent::TextDelta(d.to_owned()));
                        }
                    }
                    _ => {}
                }
            }
            "tool_execution_start" => {
                if let Some(name) = r["toolName"].as_str() {
                    let _ = events.send(RunnerEvent::Tool(name.to_owned()));
                }
            }
            "message_end" if r["message"]["role"] == "assistant" => {
                let m = &r["message"];
                let text = message_text(m);
                if !text.is_empty() {
                    last_text = text;
                }
                if m["stopReason"] == "error" {
                    let msg = m["errorMessage"]
                        .as_str()
                        .unwrap_or("the model call failed");
                    let _ = events.send(RunnerEvent::Error(msg.to_owned()));
                }
            }
            "auto_retry_end" if r["success"] == false => {
                let msg = r["finalError"].as_str().unwrap_or("retries failed");
                let _ = events.send(RunnerEvent::Error(msg.to_owned()));
            }
            "compaction_end" => {
                if let Some(msg) = r["errorMessage"].as_str() {
                    let _ = events.send(RunnerEvent::Error(format!("compaction: {msg}")));
                }
            }
            "agent_settled" => {
                let aborted = r["aborted"] == true;
                if !aborted && !last_text.is_empty() {
                    let _ = events.send(RunnerEvent::Final(std::mem::take(&mut last_text)));
                }
                last_text.clear();
                had_text = false;
                shared.busy.store(false, Ordering::SeqCst);
                let _ = events.send(RunnerEvent::Settled { aborted });
            }
            // Extension dialogs block until answered; headless, so cancel them.
            "extension_ui_request" => {
                let dialog = matches!(
                    r["method"].as_str(),
                    Some("select" | "confirm" | "input" | "editor")
                );
                if dialog && let Some(id) = r["id"].as_str() {
                    let _ = write_record(
                        &stdin,
                        &json!({"type": "extension_ui_response", "id": id, "cancelled": true}),
                    )
                    .await;
                }
            }
            _ => {}
        }
    }
    shared
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    if shared.busy.swap(false, Ordering::SeqCst) {
        let tail = tail_text(&tail);
        let msg = if tail.is_empty() {
            "pi exited during the turn".to_owned()
        } else {
            format!("pi exited during the turn:\n{tail}")
        };
        let _ = events.send(RunnerEvent::Error(msg));
        let _ = events.send(RunnerEvent::Settled { aborted: false });
    }
}
