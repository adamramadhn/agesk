//! What differs between the desktops agesk runs on: words in the UI, and the two things
//! the app starts itself (the launch script in a terminal, a file in the external
//! editor). Revealing and opening files go through nsh (`reveal_path`, `open_path`) on
//! every platform.

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

/// What the platform calls its file manager, for labels and notes.
pub const FILE_MANAGER: &str = if cfg!(target_os = "macos") {
    "Finder"
} else {
    "the file manager"
};

/// The label of the button that shows a folder in the file manager.
pub const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else {
    "Show in Folder"
};

/// The platform's secret store that `keychain:` references point to.
pub const KEYCHAIN: &str = if cfg!(target_os = "macos") {
    "this Mac's keychain"
} else {
    "the keychain (checked on macOS only)"
};

/// The example in the external editor field of Settings.
pub const EDITOR_PLACEHOLDER: &str = if cfg!(target_os = "macos") {
    "e.g. Zed"
} else {
    "e.g. zed or code"
};

/// Opens the launch script (`LaunchScript::script`) in the user's terminal.
pub fn open_in_terminal(script: &Path) -> io::Result<()> {
    imp::open_in_terminal(script)
}

/// Opens `path` with the external editor from Settings: an app name on macOS
/// (`open -a`), a command elsewhere.
pub fn open_with(editor: &str, path: &Path) -> io::Result<()> {
    imp::open_with(editor, path)
}

/// Starts `cmd` without waiting for it: terminals and editors keep running.
#[allow(dead_code)]
fn detach(mut cmd: Command) -> io::Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

#[cfg(target_os = "macos")]
mod imp {
    use std::io;
    use std::path::Path;
    use std::process::Command;

    fn open(args: &[&std::ffi::OsStr]) -> io::Result<()> {
        let status = Command::new("/usr/bin/open").args(args).status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("`open` failed ({status})")))
        }
    }

    /// `open` runs a `.command` file in Terminal (or the user's default terminal app).
    pub fn open_in_terminal(script: &Path) -> io::Result<()> {
        open(&[script.as_os_str()])
    }

    pub fn open_with(editor: &str, path: &Path) -> io::Result<()> {
        open(&["-a".as_ref(), editor.as_ref(), path.as_os_str()])
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::detach;
    use std::io;
    use std::path::Path;
    use std::process::Command;

    /// Terminal emulators tried in order after `$TERMINAL`, each with the arguments that
    /// come before the program it runs.
    const TERMINALS: &[(&str, &[&str])] = &[
        ("x-terminal-emulator", &["-e"]),
        ("gnome-terminal", &["--"]),
        ("ptyxis", &["--"]),
        ("kgx", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("tilix", &["-e"]),
        ("kitty", &[]),
        ("alacritty", &["-e"]),
        ("wezterm", &["start", "--"]),
        ("foot", &[]),
        ("xterm", &["-e"]),
    ];

    pub fn open_in_terminal(script: &Path) -> io::Result<()> {
        let from_env = std::env::var("TERMINAL")
            .ok()
            .filter(|t| !t.trim().is_empty());
        let candidates = from_env
            .iter()
            .map(|t| (t.as_str(), &["-e"][..]))
            .chain(TERMINALS.iter().copied());
        for (program, before) in candidates {
            let mut cmd = Command::new(program);
            cmd.args(before).arg(script);
            match detach(cmd) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no terminal emulator found: set $TERMINAL, or install one such as gnome-terminal, konsole or xterm",
        ))
    }

    /// The editor setting is a command (`code`, `zed`, `gedit`), with no shell.
    pub fn open_with(editor: &str, path: &Path) -> io::Result<()> {
        let mut cmd = Command::new(editor.trim());
        cmd.arg(path);
        detach(cmd)
    }
}
