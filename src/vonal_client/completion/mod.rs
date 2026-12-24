//! `vonalc completions SHELL` prints a script, which runs
//! `vonalc __complete <words…>` for the candidates of the last word.

use std::{collections::HashSet, process::ExitCode, time::Duration};

use crate::{
    common::{find_built_in_command, ClientCommand, Command, Commands, Completion, PluginReply, RunsIn, BUILT_IN_COMMANDS},
    daemon,
    plugin_command::current_dir,
};

const DAEMON_TIMEOUT: Duration = Duration::from_millis(300);

const SCRIPTS: &[(&str, &str)] = &[
    ("fish", include_str!("vonalc.fish")),
    ("bash", include_str!("vonalc.bash")),
    ("zsh", include_str!("vonalc.zsh")),
];

pub fn print_script(args: &[String]) -> ExitCode {
    let script = SCRIPTS.iter().find(|(shell, _)| args.first().is_some_and(|arg| arg == shell));
    match script {
        Some((_, script)) => {
            print!("{script}");
            ExitCode::SUCCESS
        }
        None => {
            let shells: Vec<&str> = SCRIPTS.iter().map(|(shell, _)| *shell).collect();
            eprintln!("Usage: vonalc completions {}", shells.join("|"));
            ExitCode::from(2)
        }
    }
}

pub fn print_candidates(words: &[String]) -> ExitCode {
    let last_word = words.last().map_or("", String::as_str);
    let mut printed = HashSet::new();
    for Completion { text, description } in candidates(words) {
        if !text.starts_with(last_word) || !printed.insert(text.clone()) {
            continue;
        }
        match description.is_empty() {
            true => println!("{text}"),
            false => println!("{text}\t{description}"),
        }
    }
    ExitCode::SUCCESS
}

fn candidates(words: &[String]) -> Vec<Completion> {
    let [command, args @ ..] = words else {
        return command_candidates(words);
    };
    if args.is_empty() {
        return command_candidates(words);
    }
    match find_built_in_command(command).map(|command| &command.runs_in) {
        Some(RunsIn::Client(ClientCommand::PrintCompletionScript)) if args.len() == 1 => {
            SCRIPTS.iter().map(|(shell, _)| Completion::new(*shell, "")).collect()
        }
        Some(_) => Vec::new(),
        None => ask_daemon(words).unwrap_or_default(),
    }
}

fn command_candidates(words: &[String]) -> Vec<Completion> {
    BUILT_IN_COMMANDS
        .iter()
        .filter_map(|command| Some(Completion::new(command.name, command.description?)))
        .chain(ask_daemon(words).unwrap_or_default())
        .collect()
}

fn ask_daemon(words: &[String]) -> Result<Vec<Completion>, String> {
    let mut daemon = daemon::connect()?;
    daemon
        .set_read_timeout(Some(DAEMON_TIMEOUT))
        .and_then(|()| daemon.set_write_timeout(Some(DAEMON_TIMEOUT)))
        .map_err(|error| error.to_string())?;
    let command = Command::CompleteLastWord {
        words: words.to_vec(),
        cwd: current_dir(),
    };
    daemon::send(&mut daemon, &Commands(vec![command]))?;
    match daemon::wait_for_reply(&mut daemon)? {
        PluginReply::Completions(candidates) => Ok(candidates),
        _ => Err("vonal answered something else".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate_texts(words: &[&str]) -> Vec<String> {
        let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
        candidates(&words).into_iter().map(|candidate| candidate.text).collect()
    }

    #[test]
    fn completes_built_in_commands_without_the_daemon() {
        std::env::set_var("XDG_RUNTIME_DIR", "/nonexistent-vonal-test");
        let commands = candidate_texts(&["s"]);
        for command in BUILT_IN_COMMANDS {
            let is_offered = commands.iter().any(|name| name == command.name);
            assert_eq!(is_offered, command.description.is_some(), "{}", command.name);
        }
        assert_eq!(candidate_texts(&["completions", ""]), ["fish", "bash", "zsh"]);
        assert!(candidate_texts(&["show", ""]).is_empty());
    }
}
