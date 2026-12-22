use common::socket_path;
use std::{env, io::Write, net::Shutdown, os::unix::net::UnixStream, process::ExitCode};

use crate::common::{CommandParseResult, Commands, BUILT_IN_COMMANDS};

#[path = "../common.rs"]
mod common;
mod plugins;

fn main() -> ExitCode {
    // `args` returns the arguments passed to the program
    let args: Vec<String> = env::args().skip(1).collect();

    // anything else is a plugin's command, which takes every argument after it
    if let Some((name, plugin_args)) = args.split_first() {
        if !BUILT_IN_COMMANDS.contains(&name.as_str()) {
            return plugins::run(name, plugin_args);
        }
    }

    let commands: Commands = match args
        .iter()
        .map(String::as_str)
        .collect::<CommandParseResult>()
        .0
    {
        Ok(commands) => commands,
        Err(error) => {
            eprintln!("vonalc: could not parse arguments: {error:?}");
            return ExitCode::FAILURE;
        }
    };

    match send(&commands) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vonalc: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Sends the commands, the daemon may answer on the returned stream
fn send(commands: &Commands) -> Result<UnixStream, String> {
    let stream = send_open(commands)?;
    // the daemon reads until the end, then it can answer
    stream
        .shutdown(Shutdown::Write)
        .map_err(|error| format!("couldn't send message: {error}"))?;
    Ok(stream)
}

/// Like `send`, but the writing side stays open, e.g. for stdin
fn send_open(commands: &Commands) -> Result<UnixStream, String> {
    let socket = socket_path();

    // Connect to socket
    let mut stream = UnixStream::connect(&socket).map_err(|error| {
        format!(
            "cannot reach vonal on {}: {error}.\n\
             Is the daemon running? Start it first.",
            socket.display()
        )
    })?;

    let command_binary = bincode::serialize(commands)
        .map_err(|error| format!("could not encode command: {error}"))?;

    // Send message
    stream
        .write_all(&command_binary)
        .map_err(|error| format!("couldn't send message: {error}"))?;
    Ok(stream)
}
