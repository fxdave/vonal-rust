use std::{fmt, slice};

use super::{Command, Commands};

pub struct BuiltInCommand {
    pub name: &'static str,
    /// Hidden from the shell completion without one
    pub description: Option<&'static str>,
    pub runs_in: RunsIn,
}

pub enum RunsIn {
    Daemon(fn(&mut Arguments) -> Result<Command, CommandParseError>),
    Client(ClientCommand),
}

#[derive(Clone, Copy)]
pub enum ClientCommand {
    PrintCompletionScript,
    PrintCompletionCandidates,
}

pub type Arguments<'a> = slice::Iter<'a, String>;

pub const BUILT_IN_COMMANDS: &[BuiltInCommand] = &[
    BuiltInCommand {
        name: "show",
        description: Some("Show the window"),
        runs_in: RunsIn::Daemon(|_| Ok(Command::Show)),
    },
    BuiltInCommand {
        name: "hide",
        description: Some("Hide the window"),
        runs_in: RunsIn::Daemon(|_| Ok(Command::Hide)),
    },
    BuiltInCommand {
        name: "toggle",
        description: Some("Show or hide the window"),
        runs_in: RunsIn::Daemon(|_| Ok(Command::Toggle)),
    },
    BuiltInCommand {
        name: "set_query",
        description: Some("Set the search text"),
        runs_in: RunsIn::Daemon(|arguments| {
            let query = arguments.next().ok_or(CommandParseError::MissingArgument("set_query"))?;
            Ok(Command::SetQuery { query: query.clone() })
        }),
    },
    BuiltInCommand {
        name: "restart",
        description: Some("Restart the daemon"),
        runs_in: RunsIn::Daemon(|_| Ok(Command::Restart)),
    },
    BuiltInCommand {
        name: "completions",
        description: Some("Print a shell completion script"),
        runs_in: RunsIn::Client(ClientCommand::PrintCompletionScript),
    },
    BuiltInCommand {
        name: "__complete",
        description: None,
        runs_in: RunsIn::Client(ClientCommand::PrintCompletionCandidates),
    },
];

pub fn find_built_in_command(name: &str) -> Option<&'static BuiltInCommand> {
    BUILT_IN_COMMANDS.iter().find(|command| command.name == name)
}

pub fn parse_daemon_commands(arguments: &[String]) -> Result<Commands, CommandParseError> {
    let mut arguments = arguments.iter();
    let mut commands = Vec::new();
    while let Some(name) = arguments.next() {
        let Some(BuiltInCommand { runs_in: RunsIn::Daemon(parse), .. }) = find_built_in_command(name) else {
            return Err(CommandParseError::UnknownCommand(name.clone()));
        };
        commands.push(parse(&mut arguments)?);
    }
    Ok(Commands(commands))
}

#[derive(Debug, PartialEq)]
pub enum CommandParseError {
    UnknownCommand(String),
    MissingArgument(&'static str),
}

impl fmt::Display for CommandParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownCommand(name) => write!(f, "unknown command \"{name}\""),
            Self::MissingArgument(command) => write!(f, "{command} needs an argument"),
        }
    }
}
