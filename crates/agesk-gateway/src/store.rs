//! The gateway's SQLite database: conversations (by `ConversationKey` string), the
//! runtime sessions of each, messages already handled (idempotency), and channel state
//! such as Telegram update offsets. Message text is never stored; a session's title is
//! the start of its first message, shown only to the same conversation.

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS conversations (
    key TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    runtime TEXT NOT NULL,
    active_session INTEGER,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    conv_key TEXT NOT NULL,
    agent TEXT NOT NULL,
    runtime TEXT NOT NULL,
    runtime_session TEXT NOT NULL,
    started INTEGER NOT NULL DEFAULT 0,
    title TEXT,
    created_at INTEGER NOT NULL,
    last_used INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sessions_conv ON sessions (conv_key, agent);
CREATE TABLE IF NOT EXISTS processed (
    channel TEXT NOT NULL,
    msg_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (channel, msg_id)
);
CREATE TABLE IF NOT EXISTS kv (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

const TITLE_CHARS: usize = 60;
const PROCESSED_KEEP_SECS: i64 = 7 * 24 * 3600;

#[derive(Clone, Debug)]
pub struct SessionRow {
    pub id: i64,
    pub runtime_session: String,
    pub started: bool,
    pub title: Option<String>,
    pub last_used: i64,
}

#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn title_of(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut t: String = one_line.chars().take(TITLE_CHARS).collect();
    if one_line.chars().count() > TITLE_CHARS {
        t.push('…');
    }
    t
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        conn.execute(
            "DELETE FROM processed WHERE at < ?1",
            params![now() - PROCESSED_KEEP_SECS],
        )?;
        Ok(Store {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Runs `f` with the connection on the blocking pool.
    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> Result<T> {
        let conn = self.conn.clone();
        tokio::task::spawn_blocking(move || {
            let mut c = conn.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut c)
        })
        .await?
        .map_err(Into::into)
    }

    /// The active session of `key` with `agent`, if the conversation is still on it.
    pub async fn active_session(&self, key: &str, agent: &str) -> Result<Option<SessionRow>> {
        let (key, agent) = (key.to_owned(), agent.to_owned());
        self.with(move |c| {
            c.query_row(
                "SELECT s.id, s.runtime_session, s.started, s.title, s.last_used
                 FROM conversations v JOIN sessions s ON s.id = v.active_session
                 WHERE v.key = ?1 AND v.agent = ?2 AND s.agent = ?2",
                params![key, agent],
                row_to_session,
            )
            .optional()
        })
        .await
    }

    /// Records that `key` is on runtime session `runtime_session`. An unused active
    /// session row is reused (no empty rows pile up); a different one becomes new.
    /// `first_text` titles a session that has none.
    pub async fn record_session(
        &self,
        key: &str,
        agent: &str,
        runtime: &str,
        runtime_session: &str,
        started: bool,
        first_text: Option<&str>,
    ) -> Result<i64> {
        let (key, agent, runtime, rs) = (
            key.to_owned(),
            agent.to_owned(),
            runtime.to_owned(),
            runtime_session.to_owned(),
        );
        let title = first_text.map(title_of).filter(|t| !t.is_empty());
        self.with(move |c| {
            let tx = c.transaction()?;
            let t = now();
            tx.execute(
                "INSERT INTO conversations (key, agent, runtime, updated_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(key) DO UPDATE SET agent = ?2, runtime = ?3, updated_at = ?4,
                   active_session = CASE WHEN conversations.agent = ?2 THEN active_session END",
                params![key, agent, runtime, t],
            )?;
            // This runtime session already has a row in this conversation?
            let existing: Option<i64> = tx
                .query_row(
                    "SELECT id FROM sessions WHERE conv_key = ?1 AND agent = ?2 AND runtime_session = ?3",
                    params![key, agent, rs],
                    |r| r.get(0),
                )
                .optional()?;
            let id = match existing {
                Some(id) => id,
                None => {
                    let unused: Option<i64> = tx
                        .query_row(
                            "SELECT s.id FROM conversations v JOIN sessions s ON s.id = v.active_session
                             WHERE v.key = ?1 AND s.agent = ?2 AND s.started = 0",
                            params![key, agent],
                            |r| r.get(0),
                        )
                        .optional()?;
                    match unused {
                        Some(id) => {
                            tx.execute(
                                "UPDATE sessions SET runtime_session = ?2, created_at = ?3 WHERE id = ?1",
                                params![id, rs, t],
                            )?;
                            id
                        }
                        None => {
                            tx.execute(
                                "INSERT INTO sessions (conv_key, agent, runtime, runtime_session, created_at, last_used)
                                 VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                                params![key, agent, runtime, rs, t],
                            )?;
                            tx.last_insert_rowid()
                        }
                    }
                }
            };
            tx.execute(
                "UPDATE sessions SET last_used = ?2, started = MAX(started, ?3),
                   title = COALESCE(title, ?4) WHERE id = ?1",
                params![id, t, started as i64, title],
            )?;
            tx.execute(
                "UPDATE conversations SET active_session = ?2 WHERE key = ?1",
                params![key, id],
            )?;
            tx.commit()?;
            Ok(id)
        })
        .await
    }

    /// The sessions of `key` with `agent`, most recently used first.
    pub async fn sessions(&self, key: &str, agent: &str, limit: usize) -> Result<Vec<SessionRow>> {
        let (key, agent) = (key.to_owned(), agent.to_owned());
        self.with(move |c| {
            let mut st = c.prepare(
                "SELECT id, runtime_session, started, title, last_used FROM sessions
                 WHERE conv_key = ?1 AND agent = ?2 AND (started = 1 OR id = (
                   SELECT active_session FROM conversations WHERE key = ?1))
                 ORDER BY last_used DESC, id DESC LIMIT ?3",
            )?;
            st.query_map(params![key, agent, limit as i64], row_to_session)?
                .collect()
        })
        .await
    }

    pub async fn session(&self, key: &str, agent: &str, id: i64) -> Result<Option<SessionRow>> {
        let (key, agent) = (key.to_owned(), agent.to_owned());
        self.with(move |c| {
            c.query_row(
                "SELECT id, runtime_session, started, title, last_used FROM sessions
                 WHERE conv_key = ?1 AND agent = ?2 AND id = ?3",
                params![key, agent, id],
                row_to_session,
            )
            .optional()
        })
        .await
    }

    /// `true` the first time `(channel, msg_id)` is seen.
    #[allow(dead_code)] // Telegram (G4)
    pub async fn first_seen(&self, channel: &str, msg_id: &str) -> Result<bool> {
        let (channel, msg_id) = (channel.to_owned(), msg_id.to_owned());
        self.with(move |c| {
            c.execute(
                "INSERT OR IGNORE INTO processed (channel, msg_id, at) VALUES (?1, ?2, ?3)",
                params![channel, msg_id, now()],
            )
            .map(|n| n == 1)
        })
        .await
    }

    #[allow(dead_code)] // Telegram (G4)
    pub async fn get(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_owned();
        self.with(move |c| {
            c.query_row("SELECT value FROM kv WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()
        })
        .await
    }

    #[allow(dead_code)] // Telegram (G4)
    pub async fn set(&self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (key.to_owned(), value.to_owned());
        self.with(move |c| {
            c.execute(
                "INSERT INTO kv (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?2",
                params![key, value],
            )
            .map(|_| ())
        })
        .await
    }
}

fn row_to_session(r: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRow> {
    Ok(SessionRow {
        id: r.get(0)?,
        runtime_session: r.get(1)?,
        started: r.get::<_, i64>(2)? != 0,
        title: r.get(3)?,
        last_used: r.get(4)?,
    })
}
