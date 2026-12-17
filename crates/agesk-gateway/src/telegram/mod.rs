//! Telegram: one long-polling task per bot (one bot per agent), one worker per
//! conversation. Only users in `allowed_user_ids` are served; groups only with
//! `allow_groups`. Answers stream by editing one message about once a second.
//!
//! Living next to pi-gateway: this never calls setWebhook or deleteWebhook. A 409 from
//! getUpdates means another poller or a webhook owns the bot: that bot is stopped and
//! the others keep running.

pub mod api;

use crate::commands::{self, COMMANDS, Input};
use crate::config::Config;
use crate::conversation::{Conversation, Reply, Sent};
use crate::runner::{AgentSpec, RunnerEvent};
use crate::secrets::Secret;
use crate::store::Store;
use agesk_protocol::{ChannelKind, Command, ConversationKey};
use api::{Api, ApiError};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::JoinHandle;

/// Shared by every bot.
pub struct Ctx {
    pub cfg: Config,
    pub store: Store,
    /// Turns running at once, across all chats (`limits.max_sessions`).
    pub turns: Arc<Semaphore>,
}

pub struct BotSpec {
    pub agent: AgentSpec,
    pub token: Secret,
    pub allowed_users: HashSet<i64>,
    pub allow_groups: bool,
}

const POLL_TIMEOUT: u64 = 50;
const EDIT_EVERY: Duration = Duration::from_millis(1100);
const TYPING_EVERY: Duration = Duration::from_secs(5);

/// Runs one bot until `stop` turns true or the bot cannot run.
pub async fn run_bot(ctx: Arc<Ctx>, spec: BotSpec, mut stop: watch::Receiver<bool>) {
    let agent = spec.agent.id.clone();
    let api = match Api::new(spec.token.clone()) {
        Ok(a) => a,
        Err(e) => {
            log!("telegram {agent}: {e}");
            return;
        }
    };
    let bot_id = api.bot_id();

    // Who am I (also checks the token).
    let empty = json!({});
    let username = loop {
        tokio::select! {
            _ = stop.changed() => return,
            r = api.call("getMe", &empty) => match r {
                Ok(me) => break me["username"].as_str().unwrap_or_default().to_owned(),
                Err(ApiError::Unauthorized(d)) => {
                    log!("telegram {agent}: the bot token was rejected ({d}); this bot is off");
                    return;
                }
                Err(e) => {
                    log!("telegram {agent}: getMe failed ({e}); retrying in 30 s");
                    tokio::select! {
                        _ = stop.changed() => return,
                        _ = tokio::time::sleep(Duration::from_secs(30)) => {}
                    }
                }
            }
        }
    };
    let commands: Vec<Value> = COMMANDS
        .iter()
        .map(|(c, d)| json!({"command": c, "description": d}))
        .collect();
    if let Err(e) = api
        .call("setMyCommands", &json!({"commands": commands}))
        .await
    {
        log!("telegram {agent}: setMyCommands failed: {e}");
    }
    log!(
        "telegram {agent}: polling as @{username} ({} allowed user(s), groups {})",
        spec.allowed_users.len(),
        if spec.allow_groups { "on" } else { "off" }
    );

    let offset_key = format!("telegram:{bot_id}:offset");
    let mut offset: i64 = ctx
        .store
        .get(&offset_key)
        .await
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut workers: HashMap<String, (mpsc::UnboundedSender<String>, JoinHandle<()>)> =
        HashMap::new();
    let mut backoff = 5u64;

    loop {
        let body = json!({
            "offset": offset,
            "timeout": POLL_TIMEOUT,
            "allowed_updates": ["message"],
        });
        let result = tokio::select! {
            _ = stop.changed() => break,
            r = api.call("getUpdates", &body) => r,
        };
        let updates = match result {
            Ok(u) => {
                backoff = 5;
                u
            }
            Err(ApiError::Conflict(d)) => {
                log!(
                    "telegram {agent}: getUpdates answered 409 ({d}). The token is used by another \
                     process (likely pi-gateway) or has a webhook. This bot is off; the gateway \
                     does not touch webhooks. Give this agent its own bot."
                );
                break;
            }
            Err(ApiError::Unauthorized(d)) => {
                log!("telegram {agent}: the bot token was rejected ({d}); this bot is off");
                break;
            }
            Err(ApiError::RetryAfter(s)) => {
                tokio::time::sleep(Duration::from_secs(s + 1)).await;
                continue;
            }
            Err(e) => {
                log!("telegram {agent}: getUpdates failed ({e}); retrying in {backoff} s");
                tokio::select! {
                    _ = stop.changed() => break,
                    _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
                }
                backoff = (backoff * 2).min(60);
                continue;
            }
        };
        let Some(list) = updates.as_array() else {
            continue;
        };
        for u in list {
            if let Some(id) = u["update_id"].as_i64() {
                offset = offset.max(id + 1);
            }
            handle_update(&ctx, &spec, &api, &bot_id, &username, &mut workers, u).await;
        }
        if !list.is_empty() {
            let _ = ctx.store.set(&offset_key, &offset.to_string()).await;
        }
        workers.retain(|_, (_, h)| !h.is_finished());
    }

    // Closing the senders ends every worker, which closes its runtime process.
    let handles: Vec<JoinHandle<()>> = workers.into_values().map(|(_, h)| h).collect();
    for h in handles {
        let _ = h.await;
    }
    log!("telegram {agent}: stopped");
}

async fn handle_update(
    ctx: &Arc<Ctx>,
    spec: &BotSpec,
    api: &Api,
    bot_id: &str,
    username: &str,
    workers: &mut HashMap<String, (mpsc::UnboundedSender<String>, JoinHandle<()>)>,
    u: &Value,
) {
    let agent = &spec.agent.id;
    let msg = &u["message"];
    let (Some(chat), Some(from), Some(message_id)) = (
        msg["chat"]["id"].as_i64(),
        msg["from"]["id"].as_i64(),
        msg["message_id"].as_i64(),
    ) else {
        return;
    };
    if !spec.allowed_users.contains(&from) {
        log!("telegram {agent}: ignored a message from user {from} (not in allowed_user_ids)");
        return;
    }
    let private = msg["chat"]["type"] == "private";
    if !private && !spec.allow_groups {
        log!("telegram {agent}: ignored a message in group {chat} (allow_groups is off)");
        return;
    }
    let thread = if msg["is_topic_message"] == true {
        msg["message_thread_id"].as_i64()
    } else {
        None
    };
    match ctx
        .store
        .first_seen(
            &format!("telegram:{bot_id}"),
            &format!("{chat}:{message_id}"),
        )
        .await
    {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => log!("telegram {agent}: database: {e:#}"),
    }
    let Some(text) = msg["text"].as_str() else {
        let _ = api
            .send_message(chat, thread, "Only text messages are supported for now.")
            .await;
        return;
    };
    let key = ConversationKey::new(
        ChannelKind::Telegram,
        chat.to_string(),
        thread.map(|t| t.to_string()),
        Some(from.to_string()),
    )
    .to_string();
    let alive = workers
        .get(&key)
        .is_some_and(|(tx, h)| !h.is_finished() && !tx.is_closed());
    if !alive {
        let (tx, rx) = mpsc::unbounded_channel();
        let h = tokio::spawn(worker(
            ctx.clone(),
            api.clone(),
            spec.agent.clone(),
            key.clone(),
            chat,
            thread,
            username.to_owned(),
            rx,
        ));
        workers.insert(key.clone(), (tx, h));
    }
    if let Some((tx, _)) = workers.get(&key) {
        let _ = tx.send(text.to_owned());
    }
}

/// One answer being streamed into Telegram messages.
struct TurnView {
    chat: i64,
    thread: Option<i64>,
    messages: Vec<i64>,
    shown: Vec<String>,
    text: String,
    final_text: Option<String>,
    tool: Option<String>,
    errors: Vec<String>,
    dirty: bool,
    next_edit: Instant,
    last_typing: Option<Instant>,
    _permit: Option<OwnedSemaphorePermit>,
}

impl TurnView {
    fn new(chat: i64, thread: Option<i64>, permit: Option<OwnedSemaphorePermit>) -> Self {
        TurnView {
            chat,
            thread,
            messages: Vec::new(),
            shown: Vec::new(),
            text: String::new(),
            final_text: None,
            tool: None,
            errors: Vec::new(),
            dirty: false,
            next_edit: Instant::now(),
            last_typing: None,
            _permit: permit,
        }
    }

    fn apply(&mut self, ev: &RunnerEvent) {
        match ev {
            RunnerEvent::TextDelta(t) => {
                self.text.push_str(t);
                self.tool = None;
                self.dirty = true;
            }
            RunnerEvent::Tool(name) => {
                self.tool = Some(name.clone());
                self.dirty = true;
            }
            RunnerEvent::Final(t) => self.final_text = Some(t.clone()),
            RunnerEvent::Error(m) => {
                self.errors.push(m.clone());
                self.dirty = true;
            }
            RunnerEvent::Settled { .. } => {}
        }
    }

    fn render(&self, done: Option<bool>) -> String {
        let mut body = if self.text.trim().is_empty() {
            self.final_text.clone().unwrap_or_default()
        } else {
            self.text.trim_end().to_owned()
        };
        let mut push = |s: &str| {
            if !body.is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(s);
        };
        for e in &self.errors {
            push(&format!("⚠️ {e}"));
        }
        match done {
            None => {
                if let Some(t) = &self.tool {
                    push(&format!("⚙️ {t}…"));
                }
            }
            Some(true) => push("⏹ stopped"),
            Some(false) => {}
        }
        if body.trim().is_empty() {
            body = if done.is_some() { "(no answer)" } else { "…" }.into();
        }
        body
    }

    /// Writes the rendered text into the chat (send or edit). `done`: `Some(aborted)`
    /// for the last write.
    async fn flush(&mut self, api: &Api, done: Option<bool>) {
        if done.is_none() && (!self.dirty || Instant::now() < self.next_edit) {
            return;
        }
        self.dirty = false;
        let parts = api::split(&self.render(done));
        for (i, part) in parts.iter().enumerate() {
            let r = if let Some(&id) = self.messages.get(i) {
                if self.shown[i] == *part {
                    continue;
                }
                api.edit_message(self.chat, id, part).await
            } else {
                match api.send_message(self.chat, self.thread, part).await {
                    Ok(id) => {
                        self.messages.push(id);
                        self.shown.push(String::new());
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            };
            match r {
                Ok(()) => self.shown[i] = part.clone(),
                Err(ApiError::RetryAfter(s)) => {
                    self.dirty = true;
                    self.next_edit = Instant::now() + Duration::from_secs(s + 1);
                    if done.is_some() {
                        tokio::time::sleep(Duration::from_secs(s + 1)).await;
                        let _ = api.edit_message(self.chat, self.messages[i], part).await;
                    }
                    return;
                }
                Err(e) => {
                    log!("telegram: sending the answer failed: {e}");
                    return;
                }
            }
        }
        self.next_edit = Instant::now() + EDIT_EVERY;
    }

    async fn typing(&mut self, api: &Api) {
        if !self.messages.is_empty() {
            return;
        }
        if self.last_typing.is_none_or(|t| t.elapsed() >= TYPING_EVERY) {
            self.last_typing = Some(Instant::now());
            api.typing(self.chat, self.thread).await;
        }
    }
}

async fn take_permit(ctx: &Ctx, api: &Api, chat: i64, thread: Option<i64>) -> OwnedSemaphorePermit {
    match ctx.turns.clone().try_acquire_owned() {
        Ok(p) => p,
        Err(_) => {
            let _ = api
                .send_message(
                    chat,
                    thread,
                    "The gateway is busy with other chats; your message waits for a free slot.",
                )
                .await;
            ctx.turns
                .clone()
                .acquire_owned()
                .await
                .expect("the semaphore is never closed")
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn worker(
    ctx: Arc<Ctx>,
    api: Api,
    agent: AgentSpec,
    key: String,
    chat: i64,
    thread: Option<i64>,
    username: String,
    mut inbox: mpsc::UnboundedReceiver<String>,
) {
    let (tx, mut events) = mpsc::unbounded_channel();
    let mut conv = match Conversation::open(
        &ctx.cfg,
        ctx.store.clone(),
        key.clone(),
        agent.clone(),
        false,
        tx,
    )
    .await
    {
        Ok(c) => c,
        Err(e) => {
            log!("telegram {}: cannot start the agent: {e:#}", agent.id);
            let _ = api
                .send_message(chat, thread, &format!("⚠️ Cannot start the agent: {e:#}"))
                .await;
            return;
        }
    };
    let idle = Duration::from_secs(ctx.cfg.idle_minutes * 60);
    let mut view: Option<TurnView> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut last_idle_check = Instant::now();

    loop {
        tokio::select! {
            msg = inbox.recv() => {
                let Some(text) = msg else { break };
                match commands::parse(&text, Some(&username)) {
                    Input::Text(t) if t.trim().is_empty() => {}
                    Input::Text(t) => {
                        if conv.is_busy() {
                            match conv.send(&t).await {
                                Ok(Sent::Queued) => {
                                    let _ = api.send_message(chat, thread, "Queued: it goes in when the current answer ends.").await;
                                }
                                Ok(Sent::Started) => {}
                                Err(e) => { let _ = api.send_message(chat, thread, &format!("⚠️ {e:#}")).await; }
                            }
                            continue;
                        }
                        let permit = take_permit(&ctx, &api, chat, thread).await;
                        match conv.send(&t).await {
                            Ok(_) => {
                                let mut v = TurnView::new(chat, thread, Some(permit));
                                v.typing(&api).await;
                                view = Some(v);
                            }
                            Err(e) => {
                                log!("telegram {}: {e:#}", agent.id);
                                let _ = api.send_message(chat, thread, &format!("⚠️ {e:#}")).await;
                            }
                        }
                    }
                    Input::Help => {
                        let _ = api.send_message(chat, thread, &format!("{} ({})\n\n{}", agent.name, agent.runtime.as_str(), commands::help_text())).await;
                    }
                    Input::Invalid(m) => { let _ = api.send_message(chat, thread, &m).await; }
                    Input::Command(cmd) => {
                        let quiet = matches!(cmd, Command::Stop) && conv.is_busy();
                        let starts_turn = matches!(cmd, Command::Compact { .. });
                        let permit = if starts_turn && !conv.is_busy() {
                            Some(take_permit(&ctx, &api, chat, thread).await)
                        } else {
                            None
                        };
                        match conv.command(cmd).await {
                            Ok(Reply::Text(t)) => {
                                if !quiet {
                                    let _ = api.send_message(chat, thread, &t).await;
                                }
                            }
                            Ok(Reply::Turn) => view = Some(TurnView::new(chat, thread, permit)),
                            Err(e) => { let _ = api.send_message(chat, thread, &format!("⚠️ {e:#}")).await; }
                        }
                    }
                }
            }
            Some(ev) = events.recv() => {
                if view.is_none() {
                    // e.g. an error from a process that died between turns.
                    view = Some(TurnView::new(chat, thread, None));
                }
                if let Some(v) = view.as_mut() {
                    v.apply(&ev);
                }
                if let RunnerEvent::Settled { aborted } = ev {
                    if let Some(mut v) = view.take() {
                        v.flush(&api, Some(aborted)).await;
                    }
                    match conv.settled().await {
                        Ok(true) => {
                            let permit = take_permit(&ctx, &api, chat, thread).await;
                            view = Some(TurnView::new(chat, thread, Some(permit)));
                        }
                        Ok(false) => {}
                        Err(e) => { let _ = api.send_message(chat, thread, &format!("⚠️ {e:#}")).await; }
                    }
                }
            }
            _ = tick.tick() => {
                if let Some(v) = view.as_mut() {
                    v.typing(&api).await;
                    v.flush(&api, None).await;
                }
                if view.is_none() && last_idle_check.elapsed() >= Duration::from_secs(60) {
                    last_idle_check = Instant::now();
                    if conv.close_if_idle(idle).await {
                        log!("telegram {}: closed an idle runtime process", agent.id);
                    }
                }
            }
        }
    }
    if conv.is_busy() {
        let _ = conv.runner_abort().await;
    }
    conv.shutdown().await;
}
