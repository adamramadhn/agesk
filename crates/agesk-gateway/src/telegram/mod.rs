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
use crate::conversation::{Conversation, Reply, Sent, SessionItem};
use crate::runner::{AgentSpec, Choices, RunnerEvent, parse_thinking, thinking_name};
use crate::secrets::Secret;
use crate::store::Store;
use agesk_protocol::{ChannelKind, Command, ConversationKey, ThinkingLevel};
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
    let mut workers: Workers = HashMap::new();
    let mut backoff = 5u64;

    loop {
        let body = json!({
            "offset": offset,
            "timeout": POLL_TIMEOUT,
            "allowed_updates": ["message", "callback_query"],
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

/// What a conversation's worker receives.
enum Inbound {
    Text(String),
    /// An inline-keyboard button: its callback id, the message it is on, its data.
    Button {
        query: String,
        message: i64,
        data: String,
    },
}

type Workers = HashMap<String, (mpsc::UnboundedSender<Inbound>, JoinHandle<()>)>;

async fn handle_update(
    ctx: &Arc<Ctx>,
    spec: &BotSpec,
    api: &Api,
    bot_id: &str,
    username: &str,
    workers: &mut Workers,
    u: &Value,
) {
    let agent = &spec.agent.id;
    let callback = &u["callback_query"];
    let is_button = callback.is_object();
    let msg = if is_button {
        &callback["message"]
    } else {
        &u["message"]
    };
    let from_field = if is_button {
        &callback["from"]
    } else {
        &msg["from"]
    };
    let (Some(chat), Some(from), Some(message_id)) = (
        msg["chat"]["id"].as_i64(),
        from_field["id"].as_i64(),
        msg["message_id"].as_i64(),
    ) else {
        return;
    };
    if !spec.allowed_users.contains(&from) {
        log!("telegram {agent}: ignored a message from user {from} (not in allowed_user_ids)");
        if let Some(id) = callback["id"].as_str() {
            api.answer_callback(id, None).await;
        }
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
    let seen_id = match callback["id"].as_str() {
        Some(id) => format!("cb:{id}"),
        None => format!("{chat}:{message_id}"),
    };
    match ctx
        .store
        .first_seen(&format!("telegram:{bot_id}"), &seen_id)
        .await
    {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => log!("telegram {agent}: database: {e:#}"),
    }
    let inbound = if is_button {
        let (Some(query), Some(data)) = (callback["id"].as_str(), callback["data"].as_str()) else {
            return;
        };
        Inbound::Button {
            query: query.to_owned(),
            message: message_id,
            data: data.to_owned(),
        }
    } else {
        let Some(text) = msg["text"].as_str() else {
            let _ = api
                .send_message(chat, thread, "Only text messages are supported for now.")
                .await;
            return;
        };
        Inbound::Text(text.to_owned())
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
        let _ = tx.send(inbound);
    }
}

/// The `/model`, `/thinking` and `/sessions` pickers (inline keyboards). Button data:
/// `m:<n>` (a model from the last menu), `m:d` (runtime default), `m:k` (keep, go to
/// effort), `t:<level>`, `t:d` (default), `t:k` (keep), `s:<session>`, `s:new`.
#[derive(Default)]
struct Picker {
    /// Model values offered by the last model menu, by index.
    models: Vec<String>,
}

fn button(text: &str, data: &str) -> Value {
    json!({"text": text, "callback_data": data})
}

fn label_of(c: &Choices, value: Option<&str>) -> String {
    match value {
        None => "runtime default".into(),
        Some(v) => c
            .models
            .iter()
            .find(|(m, _)| m == v)
            .map(|(_, l)| format!("{l} ({v})"))
            .unwrap_or_else(|| v.to_owned()),
    }
}

fn level_label(l: Option<ThinkingLevel>) -> &'static str {
    l.map(thinking_name).unwrap_or("default")
}

impl Picker {
    fn model_menu(&mut self, c: &Choices) -> (String, Value) {
        self.models = c.models.iter().map(|(v, _)| v.clone()).collect();
        let mut rows: Vec<Vec<Value>> = Vec::new();
        for (i, chunk) in c.models.chunks(2).enumerate() {
            rows.push(
                chunk
                    .iter()
                    .enumerate()
                    .map(|(j, (v, l))| {
                        let mark = if c.current_model.as_deref() == Some(v.as_str()) {
                            "✓ "
                        } else {
                            ""
                        };
                        button(&format!("{mark}{l}"), &format!("m:{}", i * 2 + j))
                    })
                    .collect(),
            );
        }
        let mut last = Vec::new();
        if c.has_default {
            let mark = if c.current_model.is_none() {
                "✓ "
            } else {
                ""
            };
            last.push(button(&format!("{mark}Default"), "m:d"));
        }
        last.push(button("Keep, choose effort →", "m:k"));
        rows.push(last);
        let text = format!(
            "Model: {}\nEffort: {}\n\nChoose a model:",
            label_of(c, c.current_model.as_deref()),
            level_label(c.current_level)
        );
        (text, json!({"inline_keyboard": rows}))
    }

    fn level_menu(c: &Choices, note: &str) -> (String, Value) {
        let mut buttons: Vec<Value> = c
            .levels
            .iter()
            .map(|l| {
                let mark = if c.current_level == Some(*l) {
                    "✓ "
                } else {
                    ""
                };
                button(
                    &format!("{mark}{}", thinking_name(*l)),
                    &format!("t:{}", thinking_name(*l)),
                )
            })
            .collect();
        if c.has_default {
            let mark = if c.current_level.is_none() {
                "✓ "
            } else {
                ""
            };
            buttons.push(button(&format!("{mark}default"), "t:d"));
        }
        let mut rows: Vec<Vec<Value>> = buttons.chunks(3).map(|r| r.to_vec()).collect();
        rows.push(vec![button("Keep", "t:k")]);
        let text = format!(
            "{note}Model: {}\nEffort: {}\n\nChoose the effort:",
            label_of(c, c.current_model.as_deref()),
            level_label(c.current_level)
        );
        (text, json!({"inline_keyboard": rows}))
    }
}

/// `/sessions`: one button per session, then "New session".
fn session_menu(items: &[SessionItem]) -> (String, Value) {
    let mut rows: Vec<Vec<Value>> = items
        .iter()
        .map(|s| {
            let title: String = s.title.chars().take(32).collect();
            let more = if s.title.chars().count() > 32 {
                "…"
            } else {
                ""
            };
            let mark = if s.active { "▶ " } else { "" };
            vec![button(
                &format!("{mark}#{} · {} · {title}{more}", s.id, s.ago),
                &format!("s:{}", s.id),
            )]
        })
        .collect();
    rows.push(vec![button("➕ New session", "s:new")]);
    let text = if items.is_empty() {
        "No sessions yet.".to_owned()
    } else {
        "Sessions (▶ = current). Choose one to continue:".to_owned()
    };
    (text, json!({"inline_keyboard": rows}))
}

/// Handles one picker button. Returns the toast to show on the button.
async fn press(
    conv: &mut Conversation,
    picker: &mut Picker,
    api: &Api,
    chat: i64,
    message: i64,
    data: &str,
) -> Option<String> {
    if conv.is_busy() {
        return Some("Busy: wait for the answer or /stop first".into());
    }
    let result: anyhow::Result<(String, Option<Value>)> = async {
        match data.split_once(':') {
            Some(("m", which)) => {
                match which {
                    "k" => {}
                    "d" => conv.set_model(None).await?,
                    n => {
                        let value = n
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| picker.models.get(i).cloned())
                            .ok_or_else(|| {
                                anyhow::anyhow!("this menu is old: send /model again")
                            })?;
                        conv.set_model(Some(&value)).await?;
                    }
                }
                let c = conv.choices().await?;
                let note = if which == "k" { "" } else { "Model set ✓\n" };
                let (text, kb) = Picker::level_menu(&c, note);
                Ok((text, Some(kb)))
            }
            Some(("s", which)) => {
                let cmd = match which {
                    "new" => Command::NewSession,
                    id => Command::Switch {
                        session: agesk_protocol::SessionId::new(id),
                    },
                };
                match conv.command(cmd).await? {
                    Reply::Text(t) => Ok((t, None)),
                    Reply::Turn => Ok(("…".into(), None)),
                }
            }
            Some(("t", which)) => {
                match which {
                    "k" => {}
                    "d" => conv.set_thinking(None).await?,
                    l => {
                        let level = parse_thinking(l)
                            .ok_or_else(|| anyhow::anyhow!("unknown level {l}"))?;
                        conv.set_thinking(Some(level)).await?;
                    }
                }
                let c = conv.choices().await?;
                Ok((
                    format!(
                        "Model: {}\nEffort: {} ✓",
                        label_of(&c, c.current_model.as_deref()),
                        level_label(c.current_level)
                    ),
                    None,
                ))
            }
            _ => Err(anyhow::anyhow!("unknown button")),
        }
    }
    .await;
    match result {
        Ok((text, kb)) => {
            if let Err(e) = api.edit_markup(chat, message, &text, kb.as_ref()).await {
                log!("telegram: updating the picker failed: {e}");
            }
            None
        }
        Err(e) => Some(format!("{e:#}")),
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
    mut inbox: mpsc::UnboundedReceiver<Inbound>,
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
    let mut picker = Picker::default();
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    let mut last_idle_check = Instant::now();

    loop {
        tokio::select! {
            msg = inbox.recv() => {
                let text = match msg {
                    None => break,
                    Some(Inbound::Text(t)) => t,
                    Some(Inbound::Button { query, message, data }) => {
                        let toast = press(&mut conv, &mut picker, &api, chat, message, &data).await;
                        api.answer_callback(&query, toast.as_deref()).await;
                        continue;
                    }
                };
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
                    Input::SessionMenu => {
                        match conv.session_list().await {
                            Ok(items) => {
                                let (t, kb) = session_menu(&items);
                                if let Err(e) = api.send_markup(chat, thread, &t, &kb).await {
                                    log!("telegram {}: sending the picker failed: {e}", agent.id);
                                }
                            }
                            Err(e) => { let _ = api.send_message(chat, thread, &format!("⚠️ {e:#}")).await; }
                        }
                    }
                    Input::ModelMenu | Input::ThinkingMenu => {
                        let model = matches!(commands::parse(&text, Some(&username)), Input::ModelMenu);
                        match conv.choices().await {
                            Ok(c) => {
                                let (t, kb) = if model { picker.model_menu(&c) } else { Picker::level_menu(&c, "") };
                                if let Err(e) = api.send_markup(chat, thread, &t, &kb).await {
                                    log!("telegram {}: sending the picker failed: {e}", agent.id);
                                }
                            }
                            Err(e) => { let _ = api.send_message(chat, thread, &format!("⚠️ {e:#}")).await; }
                        }
                    }
                    Input::ThinkingDefault => {
                        let r = match conv.set_thinking(None).await {
                            Ok(()) => "Effort set to default.".to_owned(),
                            Err(e) => format!("⚠️ {e:#}"),
                        };
                        let _ = api.send_message(chat, thread, &r).await;
                    }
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
