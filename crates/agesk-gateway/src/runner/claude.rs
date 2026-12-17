//! Claude Code headless: `claude -p --input-format stream-json --output-format stream-json
//! --verbose --include-partial-messages`, one process per session, started on the first
//! prompt (`--session-id` for a new session, `--resume` for a stored one).
//!
//! Records seen with claude 2.1: `stream_event` (Anthropic stream events: text deltas,
//! `tool_use` blocks), `assistant`/`user` messages, `result` at the end of every turn
//! (`subtype: success`, or `error_during_execution` with `terminal_reason:
//! aborted_streaming` after an interrupt), and `control_response` to our
//! `control_request`s.

use super::proc::{Proc, Records, Stdin, debug_enabled, tail_text, write_record};
use super::{
    AgentSpec, Choices, Events, Runner, RunnerEvent, SessionRef, model_args, thinking_name,
};
use crate::config::ClaudeConfig;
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
    /// /stop was sent for the running turn.
    aborting: AtomicBool,
    pending: Mutex<HashMap<String, oneshot::Sender<Value>>>,
}

pub struct ClaudeRunner {
    program: PathBuf,
    agent: AgentSpec,
    permission_mode: String,
    allowed_tools: Vec<String>,
    catalog: Vec<(String, String)>,
    levels: Vec<ThinkingLevel>,
    model: Option<String>,
    thinking: Option<ThinkingLevel>,
    session: SessionRef,
    proc: Option<Proc>,
    shared: Arc<Shared>,
    events: Events,
    next_id: u64,
}

fn new_session() -> SessionRef {
    SessionRef {
        id: uuid::Uuid::new_v4().to_string(),
        started: false,
    }
}

impl ClaudeRunner {
    pub fn new(
        agent: &AgentSpec,
        cfg: &ClaudeConfig,
        session: Option<SessionRef>,
        events: Events,
    ) -> Result<ClaudeRunner> {
        let program = which("claude").context("`claude` is not on PATH")?;
        Ok(ClaudeRunner {
            program,
            agent: agent.clone(),
            permission_mode: cfg.permission_mode.clone(),
            allowed_tools: cfg.allowed_tools.clone(),
            catalog: cfg.models.clone(),
            levels: cfg.levels.clone(),
            model: None,
            thinking: None,
            session: session.unwrap_or_else(new_session),
            proc: None,
            shared: Arc::new(Shared::default()),
            events,
            next_id: 0,
        })
    }

    fn args(&self) -> Vec<String> {
        let mut a: Vec<String> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-mode",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        a.push(self.permission_mode.clone());
        if !self.allowed_tools.is_empty() {
            a.push("--allowedTools".into());
            a.extend(self.allowed_tools.iter().cloned());
        }
        a.push(if self.session.started {
            "--resume".into()
        } else {
            "--session-id".into()
        });
        a.push(self.session.id.clone());
        a.extend(model_args(
            RuntimeKind::ClaudeCode,
            self.agent.model.as_ref(),
            self.model.as_deref(),
            self.thinking,
        ));
        a
    }

    async fn ensure_started(&mut self) -> Result<()> {
        if let Some(p) = &mut self.proc {
            if p.is_alive() {
                return Ok(());
            }
            self.stop_process().await;
        }
        let args = self.args();
        if debug_enabled() {
            eprintln!("[claude] {}", args.join(" "));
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
        Ok(())
    }

    async fn stop_process(&mut self) {
        if let Some(p) = self.proc.take() {
            p.shutdown().await;
        }
        self.shared.busy.store(false, Ordering::SeqCst);
    }

    /// Sends a control request and waits for its response.
    async fn control(&mut self, request: Value) -> Result<Value> {
        let proc = self.proc.as_ref().context("claude is not running")?;
        self.next_id += 1;
        let id = format!("agesk-{}", self.next_id);
        let (tx, rx) = oneshot::channel();
        self.shared
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id.clone(), tx);
        proc.send(&json!({"type": "control_request", "request_id": id, "request": request}))
            .await?;
        let resp = tokio::time::timeout(Duration::from_secs(15), rx)
            .await
            .map_err(|_| anyhow!("claude did not answer"))?
            .map_err(|_| anyhow!("claude exited"))?;
        if resp["subtype"] == "error" {
            bail!(
                "{}",
                resp["error"].as_str().unwrap_or("control request failed")
            );
        }
        Ok(resp)
    }

    fn refuse_while_busy(&self, what: &str) -> Result<()> {
        if self.is_busy() {
            bail!("{what} is not possible during a turn: /stop first");
        }
        Ok(())
    }
}

impl Runner for ClaudeRunner {
    async fn prompt(&mut self, text: &str) -> Result<()> {
        self.ensure_started().await?;
        self.shared.busy.store(true, Ordering::SeqCst);
        let msg = json!({"type": "user", "message": {"role": "user", "content": text}});
        let sent = match &self.proc {
            Some(p) => p.send(&msg).await,
            None => Err(anyhow!("claude is not running")),
        };
        if let Err(e) = sent {
            self.stop_process().await;
            return Err(e);
        }
        self.session.started = true;
        Ok(())
    }

    async fn abort(&mut self) -> Result<()> {
        if !self.is_busy() {
            return Ok(());
        }
        self.shared.aborting.store(true, Ordering::SeqCst);
        self.control(json!({"subtype": "interrupt"}))
            .await
            .map(|_| ())
    }

    async fn new_session(&mut self) -> Result<()> {
        self.refuse_while_busy("/new")?;
        self.stop_process().await;
        self.session = new_session();
        Ok(())
    }

    async fn switch_session(&mut self, session: &SessionRef) -> Result<()> {
        self.refuse_while_busy("/switch")?;
        self.stop_process().await;
        self.session = session.clone();
        Ok(())
    }

    async fn compact(&mut self, instructions: Option<&str>) -> Result<Option<String>> {
        self.refuse_while_busy("/compact")?;
        if !self.session.started {
            return Ok(Some("nothing to compact yet".into()));
        }
        let text = match instructions {
            Some(i) if !i.trim().is_empty() => format!("/compact {}", i.trim()),
            _ => "/compact".to_owned(),
        };
        self.prompt(&text).await?;
        Ok(None)
    }

    async fn set_model(&mut self, model: &str) -> Result<()> {
        self.refuse_while_busy("/model")?;
        let model = model.trim();
        self.model = match model {
            "" | "default" => None,
            m => Some(m.to_owned()),
        };
        // Takes effect when the process restarts (with --resume) on the next prompt.
        self.stop_process().await;
        Ok(())
    }

    async fn set_thinking(&mut self, level: Option<ThinkingLevel>) -> Result<()> {
        self.refuse_while_busy("/thinking")?;
        self.thinking = level;
        self.stop_process().await;
        Ok(())
    }

    async fn choices(&mut self) -> Result<Choices> {
        Ok(Choices {
            models: self.catalog.clone(),
            current_model: self
                .model
                .clone()
                .or_else(|| self.agent.model.as_ref().and_then(|m| m.id.clone())),
            levels: self.levels.clone(),
            current_level: self
                .thinking
                .or(self.agent.model.as_ref().and_then(|m| m.thinking)),
            has_default: true,
        })
    }

    async fn status(&mut self) -> Result<String> {
        let model = match (
            &self.model,
            self.agent.model.as_ref().and_then(|m| m.id.clone()),
        ) {
            (Some(m), _) => format!("{m} (set with /model)"),
            (None, Some(m)) => format!("{m} (manifest)"),
            (None, None) => "runtime default".into(),
        };
        let effort = self
            .thinking
            .or(self.agent.model.as_ref().and_then(|m| m.thinking))
            .map(thinking_name)
            .unwrap_or("default");
        Ok(format!(
            "runtime   claude-code\nsession   {}{}\nmodel     {model}\neffort    {effort}\npermission {}\nprocess   {}\nbusy      {}",
            self.session.id,
            if self.session.started { "" } else { " (new)" },
            self.permission_mode,
            if self.proc.is_some() {
                "running"
            } else {
                "stopped"
            },
            self.is_busy()
        ))
    }

    fn session(&self) -> Option<SessionRef> {
        Some(self.session.clone())
    }

    fn is_busy(&self) -> bool {
        self.shared.busy.load(Ordering::SeqCst)
    }

    async fn shutdown(&mut self) {
        self.stop_process().await;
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
    while let Some(r) = records.next().await {
        match r["type"].as_str().unwrap_or("") {
            "stream_event" => {
                let e = &r["event"];
                match e["type"].as_str() {
                    Some("content_block_start") => {
                        let block = &e["content_block"];
                        match block["type"].as_str() {
                            Some("tool_use") | Some("server_tool_use") => {
                                if let Some(name) = block["name"].as_str() {
                                    let _ = events.send(RunnerEvent::Tool(name.to_owned()));
                                }
                            }
                            Some("text") if had_text => {
                                let _ = events.send(RunnerEvent::TextDelta("\n\n".into()));
                            }
                            _ => {}
                        }
                    }
                    Some("content_block_delta") if e["delta"]["type"] == "text_delta" => {
                        if let Some(t) = e["delta"]["text"].as_str() {
                            had_text = true;
                            let _ = events.send(RunnerEvent::TextDelta(t.to_owned()));
                        }
                    }
                    _ => {}
                }
            }
            "result" => {
                let aborted = shared.aborting.swap(false, Ordering::SeqCst)
                    || r["terminal_reason"]
                        .as_str()
                        .is_some_and(|t| t.contains("abort"));
                if debug_enabled() {
                    eprintln!(
                        "[claude] result {} {}",
                        r["subtype"].as_str().unwrap_or("?"),
                        r["terminal_reason"].as_str().unwrap_or("?")
                    );
                }
                if aborted {
                    // An interrupted turn: Settled { aborted } says it all.
                } else if r["subtype"] == "success" && r["is_error"] != true {
                    let text = r["result"].as_str().unwrap_or_default().to_owned();
                    let _ = events.send(RunnerEvent::Final(text));
                } else {
                    let msg = r["result"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .or_else(|| r["errors"].as_array().map(|a| join_strings(a)))
                        .unwrap_or_else(|| r["subtype"].as_str().unwrap_or("error").to_owned());
                    let _ = events.send(RunnerEvent::Error(msg));
                }
                had_text = false;
                shared.busy.store(false, Ordering::SeqCst);
                let _ = events.send(RunnerEvent::Settled { aborted });
            }
            "control_response" => {
                let resp = &r["response"];
                if let Some(id) = resp["request_id"].as_str() {
                    let tx = shared
                        .pending
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(id);
                    if let Some(tx) = tx {
                        let _ = tx.send(resp.clone());
                    }
                }
            }
            // The CLI asking us something (e.g. a permission prompt): headless, so refuse.
            "control_request" => {
                if let Some(id) = r["request_id"].as_str() {
                    let _ = write_record(
                        &stdin,
                        &json!({"type": "control_response", "response": {
                            "subtype": "error", "request_id": id,
                            "error": "agesk-gateway cannot answer prompts"}}),
                    )
                    .await;
                }
            }
            _ => {}
        }
    }
    // EOF: the process ended.
    shared
        .pending
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    if shared.busy.swap(false, Ordering::SeqCst) {
        shared.aborting.store(false, Ordering::SeqCst);
        let tail = tail_text(&tail);
        let msg = if tail.is_empty() {
            "claude exited during the turn".to_owned()
        } else {
            format!("claude exited during the turn:\n{tail}")
        };
        let _ = events.send(RunnerEvent::Error(msg));
        let _ = events.send(RunnerEvent::Settled { aborted: false });
    }
}

fn join_strings(a: &[Value]) -> String {
    a.iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join("; ")
}
