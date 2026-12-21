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
    SetQuery {
        query: String,
    },
    Restart,
    /// Asks the user, the answer is written back to the client
    Menu(MenuRequest),
}

fn parse_command(
    command: &str,
    tokens: &mut dyn Iterator<Item = &str>,
) -> Result<Command, CommandParseError> {
    match command {
        "show" => Ok(Command::Show),
        "hide" => Ok(Command::Hide),
        "toggle" => Ok(Command::Toggle),
        "restart" => Ok(Command::Restart),
        "menu" => Err(CommandParseError::MenuNotFirst),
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
    UnknownCommand {
        command: String,
    },
    EmptyArgument,
    /// `menu` takes every argument after it, so it can only be the first command
    MenuNotFirst,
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

/// A menu asked by `vonalc menu`. The answer is sent back on the same connection.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuRequest {
    /// Asked one after another
    pub questions: Vec<Question>,
    /// Cancels the menu after this many seconds
    pub timeout: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestionKind {
    /// Pick one of the options
    #[default]
    Select,
    /// Pick any number of the options
    Multi,
    /// Type some text
    Text,
    /// Type some text, which is masked
    Password,
    /// Yes or no
    Confirm,
    /// Type a number
    Number,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub id: String,
    pub kind: QuestionKind,
    pub prompt: String,
    pub options: Vec<Choice>,
    /// The preselected options, or the prefilled text
    pub defaults: Vec<String>,
    /// An empty answer is not accepted
    pub required: bool,
    /// Typed text is accepted as well, not only the options
    pub allow_text: bool,
}

/// An option of a question. The label is shown, the value is the answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub label: String,
    pub value: String,
}

impl Choice {
    /// `label<TAB>value`, or just the text for both
    #[allow(dead_code)]
    pub fn parse(line: &str) -> Self {
        match line.split_once('\t') {
            Some((label, value)) => Self {
                label: label.into(),
                value: value.into(),
            },
            None => Self {
                label: line.into(),
                value: line.into(),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MenuReply {
    /// One answer for each question, in order
    Answered(Vec<AnswerValue>),
    /// Escape, hiding the window, or another menu took its place
    Cancelled,
    TimedOut,
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnswerValue {
    /// The picked options of a select or multi question
    Picked(Vec<Pick>),
    Text(String),
    Bool(bool),
    Number(f64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    /// The index of the option, or `None` for typed text
    pub index: Option<usize>,
    pub value: String,
}
