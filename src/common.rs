use serde::{Deserialize, Serialize};

use std::path::PathBuf;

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
pub enum Command {
    Show,
    Hide,
    Toggle,
    SetQuery { query: String },
    Restart,
    /// `vonalc <name> [args…]`: a command of a plugin.
    /// The client waits for a `PluginReply` on the same connection.
    Plugin {
        name: String,
        args: Vec<String>,
        /// Only sent when the plugin asked for it with `PluginReply::NeedsStdin`
        stdin: Option<String>,
        /// Where `vonalc` runs, and its environment, e.g. for the commands of a menu
        cwd: Option<String>,
        env: Env,
    },
    /// `vonalc __complete <words…>`: the candidates for the last word, which is
    /// being typed. The first word is a command. Answered with `PluginReply::Completions`.
    Complete { words: Vec<String> },
}

/// Environment variables. Their values are never logged: they may be secrets.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Env(pub Vec<(String, String)>);

impl std::fmt::Debug for Env {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Env({} variables)", self.0.len())
    }
}

/// The commands of vonal itself. Any other first argument of `vonalc` is a plugin's command.
#[allow(dead_code)]
pub const BUILT_IN_COMMANDS: [&str; 7] = ["show", "hide", "toggle", "set_query", "restart", "completions", "__complete"];

fn parse_command(
    command: &str,
    tokens: &mut dyn Iterator<Item = &str>,
) -> Result<Command, CommandParseError> {
    match command {
        "show" => Ok(Command::Show),
        "hide" => Ok(Command::Hide),
        "toggle" => Ok(Command::Toggle),
        "restart" => Ok(Command::Restart),
        "set_query" => Ok(Command::SetQuery {
            query: tokens
                .next()
                .ok_or(CommandParseError::EmptyArgument)?
                .to_string(),
        }),
        command => Err(CommandParseError::UnknownCommand {
            command: command.into(),
        }),
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Commands(pub Vec<Command>);

#[derive(Debug)]
pub enum CommandParseError {
    UnknownCommand { command: String },
    EmptyArgument,
}

pub struct CommandParseResult(pub Result<Commands, CommandParseError>);

impl<'a> FromIterator<&'a str> for CommandParseResult {
    fn from_iter<T: IntoIterator<Item = &'a str>>(iter: T) -> Self {
        let mut tokens = iter.into_iter();
        let mut commands = Vec::new();
        while let Some(command) = tokens.next() {
            let parsed_command = parse_command(command, &mut tokens);
            commands.push(parsed_command);
        }

        let commands: Result<Vec<Command>, CommandParseError> = commands.into_iter().collect();
        let commands = commands.map(Commands);
        CommandParseResult(commands)
    }
}

/// Exit code of a plugin command that was cancelled, e.g. nobody answered it
pub const EXIT_CANCELLED: u8 = 1;
/// Exit code of a plugin command that failed, e.g. the daemon isn't running
pub const EXIT_ERROR: u8 = 2;

/// The answer to `Command::Plugin`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PluginReply {
    /// What `vonalc` prints, and its exit code
    Output(PluginOutput),
    /// The plugin needs stdin: the client sends the command again with it
    NeedsStdin,
    /// The plugin reads stdin as it comes: the client copies it to the
    /// connection, closes its writing side at the end, and waits for the output
    StreamStdin,
    /// The answer to `Command::Complete`: each candidate, and its description
    Completions(Vec<(String, String)>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: u8,
}

#[allow(dead_code)]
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

    /// The message is printed to stderr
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
