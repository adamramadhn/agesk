//! A minimal Telegram Bot API client (HTTPS JSON calls with reqwest + rustls). The
//! token is in every URL, so errors are stripped of their URL before they go anywhere.
//! The gateway never calls setWebhook or deleteWebhook (pi-gateway may own other bots).

use crate::secrets::Secret;
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Debug)]
pub enum ApiError {
    /// 409: another poller (likely pi-gateway) or a webhook uses this bot.
    Conflict(String),
    /// 401/404: the token is wrong or revoked.
    Unauthorized(String),
    /// 429: wait this many seconds.
    RetryAfter(u64),
    /// Telegram answered with an error (e.g. "message is not modified").
    Api(i64, String),
    /// Network, timeout or a reply that is not JSON.
    Transport(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Conflict(d) => write!(f, "409 conflict: {d}"),
            ApiError::Unauthorized(d) => write!(f, "unauthorized: {d}"),
            ApiError::RetryAfter(s) => write!(f, "rate limited for {s} s"),
            ApiError::Api(c, d) => write!(f, "{c}: {d}"),
            ApiError::Transport(d) => write!(f, "{d}"),
        }
    }
}

#[derive(Clone)]
pub struct Api {
    http: reqwest::Client,
    token: Secret,
}

/// Telegram's limit for one message's text.
pub const MAX_TEXT: usize = 4096;

impl Api {
    pub fn new(token: Secret) -> Result<Api, ApiError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(75))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| ApiError::Transport(e.without_url().to_string()))?;
        Ok(Api { http, token })
    }

    /// The bot's numeric id: the token's part before ':' (not secret).
    pub fn bot_id(&self) -> String {
        self.token
            .expose()
            .split(':')
            .next()
            .unwrap_or_default()
            .to_owned()
    }

    pub async fn call(&self, method: &str, body: &Value) -> Result<Value, ApiError> {
        let url = format!(
            "https://api.telegram.org/bot{}/{method}",
            self.token.expose()
        );
        let resp = self
            .http
            .post(url)
            .json(body)
            .send()
            .await
            .map_err(|e| ApiError::Transport(e.without_url().to_string()))?;
        let status = resp.status().as_u16();
        let v: Value = resp
            .json()
            .await
            .map_err(|e| ApiError::Transport(format!("{status}: {}", e.without_url())))?;
        if v["ok"] == true {
            return Ok(v["result"].clone());
        }
        let code = v["error_code"].as_i64().unwrap_or(status as i64);
        let desc = v["description"].as_str().unwrap_or("error").to_owned();
        Err(match code {
            409 => ApiError::Conflict(desc),
            401 | 404 => ApiError::Unauthorized(desc),
            429 => ApiError::RetryAfter(v["parameters"]["retry_after"].as_u64().unwrap_or(5)),
            c => ApiError::Api(c, desc),
        })
    }

    /// Like `call`, waiting out one rate limit.
    pub async fn call_retry(&self, method: &str, body: &Value) -> Result<Value, ApiError> {
        match self.call(method, body).await {
            Err(ApiError::RetryAfter(s)) => {
                tokio::time::sleep(Duration::from_secs(s.min(60) + 1)).await;
                self.call(method, body).await
            }
            r => r,
        }
    }

    pub async fn send_message(
        &self,
        chat: i64,
        thread: Option<i64>,
        text: &str,
    ) -> Result<i64, ApiError> {
        let mut body = json!({
            "chat_id": chat,
            "text": text,
            "link_preview_options": {"is_disabled": true},
        });
        if let Some(t) = thread {
            body["message_thread_id"] = t.into();
        }
        let r = self.call_retry("sendMessage", &body).await?;
        Ok(r["message_id"].as_i64().unwrap_or_default())
    }

    pub async fn edit_message(&self, chat: i64, message: i64, text: &str) -> Result<(), ApiError> {
        let body = json!({
            "chat_id": chat,
            "message_id": message,
            "text": text,
            "link_preview_options": {"is_disabled": true},
        });
        match self.call("editMessageText", &body).await {
            Ok(_) => Ok(()),
            Err(ApiError::Api(400, d)) if d.contains("not modified") => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// A message with an inline keyboard.
    pub async fn send_markup(
        &self,
        chat: i64,
        thread: Option<i64>,
        text: &str,
        markup: &Value,
    ) -> Result<i64, ApiError> {
        let mut body = json!({"chat_id": chat, "text": text, "reply_markup": markup});
        if let Some(t) = thread {
            body["message_thread_id"] = t.into();
        }
        let r = self.call_retry("sendMessage", &body).await?;
        Ok(r["message_id"].as_i64().unwrap_or_default())
    }

    /// Replaces a message's text and keyboard (`None` removes the keyboard).
    pub async fn edit_markup(
        &self,
        chat: i64,
        message: i64,
        text: &str,
        markup: Option<&Value>,
    ) -> Result<(), ApiError> {
        let body = json!({
            "chat_id": chat,
            "message_id": message,
            "text": text,
            "reply_markup": markup.cloned().unwrap_or_else(|| json!({"inline_keyboard": []})),
        });
        match self.call_retry("editMessageText", &body).await {
            Ok(_) => Ok(()),
            Err(ApiError::Api(400, d)) if d.contains("not modified") => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Stops the button's spinner, with an optional toast.
    pub async fn answer_callback(&self, query: &str, text: Option<&str>) {
        let mut body = json!({"callback_query_id": query});
        if let Some(t) = text {
            body["text"] = t.into();
        }
        let _ = self.call("answerCallbackQuery", &body).await;
    }

    pub async fn typing(&self, chat: i64, thread: Option<i64>) {
        let mut body = json!({"chat_id": chat, "action": "typing"});
        if let Some(t) = thread {
            body["message_thread_id"] = t.into();
        }
        let _ = self.call("sendChatAction", &body).await;
    }
}

/// `text` cut into pieces of at most `MAX_TEXT` characters (UTF-16 units, as Telegram
/// counts), at a line break when there is one in the second half.
pub fn split(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut units = 0;
        let mut cut = rest.len();
        for (i, c) in rest.char_indices() {
            units += c.len_utf16();
            if units > MAX_TEXT {
                cut = i;
                break;
            }
        }
        if cut < rest.len()
            && let Some(nl) = rest[..cut].rfind('\n')
            && nl > cut / 2
        {
            cut = nl + 1;
        }
        out.push(rest[..cut].to_owned());
        rest = &rest[cut..];
    }
    out
}
