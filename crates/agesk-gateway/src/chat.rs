//! `agesk-gateway chat <agent>`: a conversation in the terminal, to try the runners
//! (over SSH on the VPS) before any channel.

use crate::commands::{self, Input};
use crate::config::Config;
use crate::conversation::{Conversation, Reply, Sent};
use crate::registry::Registry;
use crate::runner::{AgentSpec, Choices, RunnerEvent, thinking_name};
use crate::store::Store;
use agesk_protocol::{ChannelKind, Command, ConversationKey};
use anyhow::Result;
use std::io::Write;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

struct Screen {
    at_line_start: bool,
    streamed: bool,
}

impl Screen {
    fn print(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        print!("{s}");
        let _ = std::io::stdout().flush();
        self.at_line_start = s.ends_with('\n');
    }

    fn line(&mut self, s: &str) {
        if !self.at_line_start {
            self.print("\n");
        }
        self.print(&format!("{s}\n"));
    }

    fn prompt(&mut self) {
        if !self.at_line_start {
            self.print("\n");
        }
        self.print("› ");
        self.at_line_start = false;
    }
}

/// The terminal's conversation key: one per agent and local user.
fn terminal_key(agent: &str) -> String {
    let user = std::env::var("USER").ok();
    ConversationKey::new(ChannelKind::Other("terminal".into()), agent, None, user).to_string()
}

fn level_list(c: &Choices) -> String {
    let mut levels: Vec<&str> = c.levels.iter().map(|l| thinking_name(*l)).collect();
    if c.has_default {
        levels.push("default");
    }
    format!(
        "Thinking now: {}. Choices: {}\n/thinking <level> sets it.",
        c.current_level.map(thinking_name).unwrap_or("default"),
        levels.join(", ")
    )
}

fn model_list(c: &Choices) -> String {
    let mut out = format!(
        "Model now: {}\n",
        c.current_model.as_deref().unwrap_or("runtime default")
    );
    for (i, (value, label)) in c.models.iter().enumerate() {
        let mark = if c.current_model.as_deref() == Some(value.as_str()) {
            "▶"
        } else {
            " "
        };
        out.push_str(&format!("{mark} {:>2}. {label}  ({value})\n", i + 1));
    }
    if c.has_default {
        out.push_str("    0. Default (the runtime's own model)\n");
    }
    out.push_str("/model <number> picks one; then /thinking.\n");
    out.push_str(&level_list(c));
    out
}

pub async fn run(cfg: &Config, agent_id: &str, fresh: bool) -> Result<()> {
    let mut cfg = cfg.clone();
    let cfg = &mut cfg;
    let reg = Registry::open(cfg).await?;
    reg.fill_claude_choices(cfg).await;
    let cfg = &*cfg;
    let detail = reg.find(agent_id).await?;
    let agent = AgentSpec::from_detail(&detail);
    let store = Store::open(&cfg.database)?;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let key = terminal_key(&agent.id);
    let mut conv = Conversation::open(cfg, store, key, agent.clone(), fresh, tx).await?;

    println!(
        "{} ({}) in {}\n/help lists commands, /quit or Ctrl-D leaves, Ctrl-C stops a turn.",
        agent.name,
        agent.runtime.as_str(),
        agent.cwd.display()
    );
    if !fresh && let Some(s) = conv.resumed().await? {
        println!(
            "Continuing session #{}{} (/new starts another).",
            s.id,
            s.title.map(|t| format!(" “{t}”")).unwrap_or_default()
        );
    }
    let mut screen = Screen {
        at_line_start: true,
        streamed: false,
    };
    screen.prompt();

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut last_models: Vec<String> = Vec::new();
    let mut has_default = false;
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Ok(Some(line)) = line else { break };
                screen.at_line_start = true;
                if line.trim().is_empty() {
                    if !conv.is_busy() { screen.prompt(); }
                    continue;
                }
                if matches!(line.trim(), "/quit" | "/exit") {
                    break;
                }
                match commands::parse(&line, None) {
                    Input::Text(t) => match conv.send(&t).await {
                        Ok(Sent::Started) => screen.streamed = false,
                        Ok(Sent::Queued) => screen.line("(queued until the turn ends)"),
                        Err(e) => { screen.line(&format!("! {e:#}")); screen.prompt(); }
                    },
                    Input::Help => {
                        screen.line(&format!("{}\n/quit — leave", commands::help_text()));
                        if !conv.is_busy() { screen.prompt(); }
                    }
                    Input::Invalid(m) => {
                        screen.line(&m);
                        if !conv.is_busy() { screen.prompt(); }
                    }
                    Input::SessionMenu => {
                        match conv.command(Command::ListSessions).await {
                            Ok(Reply::Text(t)) => screen.line(&t),
                            Ok(Reply::Turn) => {}
                            Err(e) => screen.line(&format!("! {e:#}")),
                        }
                        if !conv.is_busy() { screen.prompt(); }
                    }
                    Input::ModelMenu | Input::ThinkingMenu => {
                        let model_menu = matches!(commands::parse(&line, None), Input::ModelMenu);
                        match conv.choices().await {
                            Ok(c) => {
                                let text = if model_menu { model_list(&c) } else { level_list(&c) };
                                screen.line(text.trim_end());
                                last_models = c.models.iter().map(|(v, _)| v.clone()).collect();
                                has_default = c.has_default;
                            }
                            Err(e) => screen.line(&format!("! {e:#}")),
                        }
                        if !conv.is_busy() { screen.prompt(); }
                    }
                    Input::ThinkingDefault => {
                        match conv.set_thinking(None).await {
                            Ok(()) => screen.line("Thinking set to default."),
                            Err(e) => screen.line(&format!("! {e:#}")),
                        }
                        if !conv.is_busy() { screen.prompt(); }
                    }
                    Input::Command(Command::SetModel { model }) if model.trim().parse::<usize>().is_ok() => {
                        let n: usize = model.trim().parse().unwrap_or(usize::MAX);
                        let value = match n {
                            0 if has_default => Some(None),
                            n if n >= 1 && n <= last_models.len() => Some(Some(last_models[n - 1].clone())),
                            _ => None,
                        };
                        match value {
                            None => screen.line("No such number: /model lists the choices."),
                            Some(v) => match conv.set_model(v.as_deref()).await {
                                Ok(()) => screen.line(&format!("Model set to {}.", v.as_deref().unwrap_or("default"))),
                                Err(e) => screen.line(&format!("! {e:#}")),
                            },
                        }
                        if !conv.is_busy() { screen.prompt(); }
                    }
                    Input::Command(cmd) => {
                        // Stopping a turn: its Settled event reports it.
                        let quiet = matches!(cmd, Command::Stop) && conv.is_busy();
                        match conv.command(cmd).await {
                            Ok(Reply::Text(t)) => {
                                if !quiet {
                                    screen.line(&t);
                                    if !conv.is_busy() { screen.prompt(); }
                                }
                            }
                            Ok(Reply::Turn) => screen.streamed = false,
                            Err(e) => {
                                screen.line(&format!("! {e:#}"));
                                if !conv.is_busy() { screen.prompt(); }
                            }
                        }
                    }
                }
            }
            Some(ev) = rx.recv() => match ev {
                RunnerEvent::TextDelta(t) => {
                    screen.streamed = true;
                    screen.print(&t);
                }
                RunnerEvent::Tool(name) => screen.line(&format!("  · {name}")),
                RunnerEvent::Final(t) => {
                    if !screen.streamed { screen.print(&t); }
                }
                RunnerEvent::Error(m) => screen.line(&format!("! {m}")),
                RunnerEvent::Settled { aborted } => {
                    if aborted { screen.line("(stopped)"); }
                    screen.streamed = false;
                    match conv.settled().await {
                        Ok(true) => screen.line("· sending queued message"),
                        Ok(false) => screen.prompt(),
                        Err(e) => { screen.line(&format!("! {e:#}")); screen.prompt(); }
                    }
                }
            },
            _ = tokio::signal::ctrl_c() => {
                if conv.is_busy() {
                    if let Err(e) = conv.runner_abort().await {
                        screen.line(&format!("! {e:#}"));
                    }
                } else {
                    break;
                }
            }
        }
    }
    println!();
    conv.shutdown().await;
    Ok(())
}
