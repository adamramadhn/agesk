//! Slash commands, shared by the terminal chat and Telegram (PROTOCOL.md §3).

use crate::runner::parse_thinking;
use agesk_protocol::{Command, SessionId};

/// Commands shown in help and registered with Telegram's `setMyCommands`.
pub const COMMANDS: &[(&str, &str)] = &[
    ("new", "Start a new session"),
    ("sessions", "List this chat's sessions"),
    ("switch", "Continue another session: /switch <number>"),
    ("compact", "Compact the context: /compact [instructions]"),
    ("stop", "Stop the running turn"),
    ("model", "Change the model: /model <id> or /model default"),
    (
        "thinking",
        "Set thinking: /thinking off|minimal|low|medium|high|xhigh|max",
    ),
    ("status", "Show agent, model and session"),
];

pub enum Input {
    Text(String),
    Command(Command),
    Help,
    /// A slash command that is unknown or has bad arguments: the message to show.
    Invalid(String),
}

pub fn help_text() -> String {
    COMMANDS
        .iter()
        .map(|(c, d)| format!("/{c} — {d}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parses one message. `bot` is the Telegram bot's username, for `/cmd@bot`.
pub fn parse(text: &str, bot: Option<&str>) -> Input {
    let t = text.trim();
    let Some(rest) = t.strip_prefix('/') else {
        return Input::Text(text.to_owned());
    };
    let (head, args) = match rest.split_once(char::is_whitespace) {
        Some((h, a)) => (h, a.trim()),
        None => (rest, ""),
    };
    let name = match head.split_once('@') {
        Some((n, target)) => {
            if bot.is_some_and(|b| !b.eq_ignore_ascii_case(target)) {
                // Addressed to another bot in a group.
                return Input::Text(String::new());
            }
            n
        }
        None => head,
    };
    let cmd = match name.to_ascii_lowercase().as_str() {
        "new" | "reset" => Command::NewSession,
        "sessions" => Command::ListSessions,
        "switch" | "resume" => {
            if args.is_empty() {
                return Input::Invalid("usage: /switch <number from /sessions>".into());
            }
            Command::Switch {
                session: SessionId::new(args),
            }
        }
        "compact" => Command::Compact {
            instructions: (!args.is_empty()).then(|| args.to_owned()),
        },
        "stop" | "abort" => Command::Stop,
        "model" => {
            if args.is_empty() {
                return Input::Invalid(
                    "usage: /model <id>, /model <provider>/<id> or /model default".into(),
                );
            }
            Command::SetModel {
                model: args.to_owned(),
            }
        }
        "thinking" => match parse_thinking(args) {
            Some(level) => Command::SetThinking { level },
            None => {
                return Input::Invalid(
                    "usage: /thinking off|minimal|low|medium|high|xhigh|max".into(),
                );
            }
        },
        "status" => Command::Status,
        "help" | "start" => return Input::Help,
        other => return Input::Invalid(format!("unknown command /{other}. /help lists them.")),
    };
    Input::Command(cmd)
}
