use common::socket_path;
use std::{
    env,
    io::{IsTerminal, Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    process::ExitCode,
};

use crate::common::{Command, CommandParseResult, Commands, MenuReply};

#[path = "../common.rs"]
mod common;
mod menu;

/// For errors, so scripts can tell them apart from a cancelled menu
const ERROR: u8 = 2;

fn main() -> ExitCode {
    // `args` returns the arguments passed to the program
    let args: Vec<String> = env::args().collect();
    let args: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();

    if let Some((&"menu", menu_args)) = args.split_first() {
        return run_menu(menu_args);
    }

    let commands: Commands = match args.into_iter().collect::<CommandParseResult>().0 {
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

fn run_menu(args: &[&str]) -> ExitCode {
    let mut menu_args = match menu::parse_args(args) {
        Ok(menu::Parsed::Menu(menu_args)) => menu_args,
        Ok(menu::Parsed::Help) => {
            print!("{}", menu::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("vonalc menu: {error}");
            return ExitCode::from(ERROR);
        }
    };

    let stdin = std::io::stdin();
    let reads_stdin = menu_args.json || menu::wants_stdin_items(&menu_args);
    if reads_stdin && !stdin.is_terminal() {
        let mut input = String::new();
        if let Err(error) = stdin.lock().read_to_string(&mut input) {
            eprintln!("vonalc menu: couldn't read stdin: {error}");
            return ExitCode::from(ERROR);
        }
        if menu_args.json {
            match menu::parse_json(&input) {
                Ok(request) => {
                    menu_args.request.questions = request.questions;
                    menu_args.request.timeout = request.timeout.or(menu_args.request.timeout);
                }
                Err(error) => {
                    eprintln!("vonalc menu --json: {error}");
                    return ExitCode::from(ERROR);
                }
            }
        } else {
            menu::add_stdin_items(&mut menu_args, &input);
        }
    }

    if let Err(error) = menu::validate(&menu_args.request) {
        eprintln!("vonalc menu: {error}");
        return ExitCode::from(ERROR);
    }

    let commands = Commands(vec![Command::Menu(menu_args.request.clone())]);
    let reply = send(&commands).and_then(|mut stream| {
        // the answer comes when the user answers, which can take any time
        let mut buffer = Vec::new();
        stream
            .read_to_end(&mut buffer)
            .map_err(|error| format!("couldn't read the answer: {error}"))?;
        bincode::deserialize::<MenuReply>(&buffer).map_err(|_| {
            "vonal didn't answer. Is the daemon older than vonalc? Restart it.".to_string()
        })
    });

    let output = match reply {
        Ok(reply) => menu::format_reply(&menu_args, reply),
        Err(error) => {
            eprintln!("vonalc menu: {error}");
            return ExitCode::from(ERROR);
        }
    };
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    ExitCode::from(output.code)
}

/// Sends the commands, the daemon may answer on the returned stream
fn send(commands: &Commands) -> Result<UnixStream, String> {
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

    // the daemon reads until the end, then it can answer
    stream
        .shutdown(Shutdown::Write)
        .map_err(|error| format!("couldn't send message: {error}"))?;

    Ok(stream)
}
