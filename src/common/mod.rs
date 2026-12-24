use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod commands;
pub use commands::*;

/// Absolute path to the IPC socket.
///
/// This must not be a relative path: the daemon and `vonalc` are generally
/// started from different working directories, so a relative path made
/// `vonalc` silently connect to the wrong place (or nothing at all) unless it
/// happened to be invoked from the daemon's cwd.
pub fn socket_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("vonal.sock"),
        _ => {
            let user = std::env::var("USER").unwrap_or_else(|_| "default".into());
            PathBuf::from(format!("/tmp/vonal-{user}.sock"))
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Commands(pub Vec<Command>);

#[derive(Debug, Serialize, Deserialize)]
pub enum Command {
    Show,
    Hide,
    Toggle,
    SetQuery {
        query: String,
    },
    Restart,
    /// Answered with `PluginReply` on the same connection
    Plugin {
        name: String,
        args: Vec<String>,
        /// Only sent after `PluginReply::NeedsStdin`
        stdin: Option<String>,
        caller: Caller,
    },
    /// Answered with `PluginReply::Completions`
    CompleteLastWord {
        words: Vec<String>,
        cwd: Option<String>,
    },
}

/// The `vonalc` process which sent a command
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Caller {
    pub cwd: Option<String>,
    pub env: Env,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Env(pub Vec<(String, String)>);

impl std::fmt::Debug for Env {
    /// Without the values, which may be secrets
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Env({} variables)", self.0.len())
    }
}

pub const EXIT_CANCELLED: u8 = 1;
pub const EXIT_ERROR: u8 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PluginReply {
    Output(PluginOutput),
    /// The client sends the command again, with its whole stdin
    NeedsStdin,
    /// The client copies its stdin to the connection, closes the writing side
    /// at the end, and waits for the output
    StreamStdin,
    Completions(Vec<Completion>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Completion {
    pub text: String,
    pub description: String,
}

impl Completion {
    pub fn new(text: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            description: description.into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: u8,
}

impl PluginOutput {
    pub fn exit(exit_code: u8) -> Self {
        Self {
            exit_code,
            ..Default::default()
        }
    }

    pub fn stdout(stdout: String) -> Self {
        Self {
            stdout,
            ..Default::default()
        }
    }

    pub fn cancelled() -> Self {
        Self::exit(EXIT_CANCELLED)
    }

    pub fn error(message: impl Into<String>) -> Self {
        let mut stderr = message.into();
        if !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        Self {
            stderr,
            ..Self::exit(EXIT_ERROR)
        }
    }
}
