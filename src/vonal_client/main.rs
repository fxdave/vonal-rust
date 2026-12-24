use std::{env, process::ExitCode};

use common::{find_built_in_command, parse_daemon_commands, ClientCommand, RunsIn};

#[allow(dead_code)]
#[path = "../common/mod.rs"]
mod common;
mod completion;
mod daemon;
mod plugin_command;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((name, rest)) = args.split_first() else {
        return run_daemon_commands(&args);
    };
    match find_built_in_command(name).map(|command| &command.runs_in) {
        Some(RunsIn::Client(ClientCommand::PrintCompletionScript)) => completion::print_script(rest),
        Some(RunsIn::Client(ClientCommand::PrintCompletionCandidates)) => completion::print_candidates(rest),
        Some(RunsIn::Daemon(_)) => run_daemon_commands(&args),
        None => plugin_command::run(name, rest),
    }
}

fn run_daemon_commands(args: &[String]) -> ExitCode {
    let sent = parse_daemon_commands(args)
        .map_err(|error| error.to_string())
        .and_then(|commands| daemon::send(&mut daemon::connect()?, &commands));
    match sent {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vonalc: {error}");
            ExitCode::FAILURE
        }
    }
}
