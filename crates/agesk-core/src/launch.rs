//! The command that starts an agent's runtime in its folder (the agent header's "Open in
//! Terminal"): `claude` or `pi`, with the manifest's model and thinking level as flags.
//! Flags checked against `claude --help` and `pi --help`.

use agesk_protocol::{LaunchCommand, ModelSpec, RuntimeKind, ThinkingLevel};
use std::path::Path;

fn level(t: ThinkingLevel) -> &'static str {
    match t {
        ThinkingLevel::Off => "off",
        ThinkingLevel::Minimal => "minimal",
        ThinkingLevel::Low => "low",
        ThinkingLevel::Medium => "medium",
        ThinkingLevel::High => "high",
        ThinkingLevel::Xhigh => "xhigh",
        ThinkingLevel::Max => "max",
    }
}

/// The command for `runtime` in `cwd`; `None` for a runtime agesk cannot start.
pub fn command(
    runtime: RuntimeKind,
    model: Option<&ModelSpec>,
    cwd: &Path,
) -> Option<LaunchCommand> {
    let model = model.cloned().unwrap_or_default();
    let mut args = Vec::new();
    let program = match runtime {
        RuntimeKind::ClaudeCode => {
            if let Some(id) = &model.id {
                args.extend(["--model".to_owned(), id.clone()]);
            }
            // `--effort` takes low, medium, high, xhigh and max.
            if let Some(t) = model.thinking
                && !matches!(t, ThinkingLevel::Off | ThinkingLevel::Minimal)
            {
                args.extend(["--effort".to_owned(), level(t).to_owned()]);
            }
            "claude"
        }
        RuntimeKind::Pi => {
            if let Some(id) = &model.id {
                // `--provider` only narrows `--model`.
                if let Some(p) = &model.provider {
                    args.extend(["--provider".to_owned(), p.clone()]);
                }
                args.extend(["--model".to_owned(), id.clone()]);
            }
            if let Some(t) = model.thinking {
                args.extend(["--thinking".to_owned(), level(t).to_owned()]);
            }
            "pi"
        }
        RuntimeKind::Generic => return None,
    };
    Some(LaunchCommand {
        cwd: cwd.to_path_buf(),
        program: program.to_owned(),
        args,
    })
}

/// `s` quoted for a POSIX shell (single quotes; a `'` inside becomes `'\''`).
pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,".contains(c))
    {
        return s.to_owned();
    }
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The command as one shell line.
pub fn shell_line(c: &LaunchCommand) -> String {
    std::iter::once(c.program.as_str())
        .chain(c.args.iter().map(String::as_str))
        .map(shell_quote)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A `.command` script that opens in the user's terminal app: cd into the agent's
/// folder, run the runtime, then keep the window's shell open.
pub fn script(agent_name: &str, c: &LaunchCommand) -> String {
    let line = shell_line(c);
    format!(
        "#!/bin/zsh -il\n\
         # Written by agesk to open {name} in a terminal. Safe to delete.\n\
         cd {cwd} || exit 1\n\
         print -r -- {banner}\n\
         {line}\n\
         exec \"$SHELL\" -l\n",
        name = agent_name.replace(['\n', '\r'], " "),
        cwd = shell_quote(&c.cwd.to_string_lossy()),
        banner = shell_quote(&format!(
            "agesk: {} · {line}",
            agent_name.replace(['\n', '\r'], " ")
        )),
    )
}
