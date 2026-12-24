//! `vonalc <plugin> [args…]`. Nothing here is about one plugin: the plugin in
//! the daemon parses the arguments, reads the files and makes the output.

use std::{
    io::{self, IsTerminal, Read},
    net::Shutdown,
    os::unix::net::UnixStream,
    process::ExitCode,
    thread,
};

use crate::{
    common::{Caller, Command, Commands, Env, PluginOutput, PluginReply, EXIT_ERROR},
    daemon,
};

pub fn run(name: &str, args: &[String]) -> ExitCode {
    match request_output(name, args) {
        Ok(output) => {
            print!("{}", output.stdout);
            eprint!("{}", output.stderr);
            ExitCode::from(output.exit_code)
        }
        Err(error) => {
            eprintln!("vonalc {name}: {error}");
            ExitCode::from(EXIT_ERROR)
        }
    }
}

fn request_output(name: &str, args: &[String]) -> Result<PluginOutput, String> {
    let (mut reply, mut daemon) = send_command(name, args, None)?;
    if reply == PluginReply::NeedsStdin {
        (reply, daemon) = send_command(name, args, Some(read_piped_stdin()?))?;
    }
    if reply == PluginReply::StreamStdin {
        stream_stdin_in_background(&daemon)?;
        reply = daemon::wait_for_reply(&mut daemon)?;
    }
    match reply {
        PluginReply::Output(output) => Ok(output),
        PluginReply::NeedsStdin | PluginReply::StreamStdin => Err("the plugin asked for stdin again".into()),
        PluginReply::Completions(_) => Err("vonal answered something else".into()),
    }
}

fn send_command(name: &str, args: &[String], stdin: Option<String>) -> Result<(PluginReply, UnixStream), String> {
    let command = Command::Plugin {
        name: name.into(),
        args: args.to_vec(),
        stdin,
        caller: Caller {
            cwd: current_dir(),
            env: Env(std::env::vars().collect()),
        },
    };
    let mut daemon = daemon::connect()?;
    daemon::send(&mut daemon, &Commands(vec![command]))?;
    Ok((daemon::wait_for_reply(&mut daemon)?, daemon))
}

pub fn current_dir() -> Option<String> {
    let dir = std::env::current_dir().ok()?;
    Some(dir.to_string_lossy().into_owned())
}

fn read_piped_stdin() -> Result<String, String> {
    let mut input = String::new();
    if !io::stdin().is_terminal() {
        io::stdin()
            .read_to_string(&mut input)
            .map_err(|error| format!("couldn't read stdin: {error}"))?;
    }
    Ok(input)
}

fn stream_stdin_in_background(daemon: &UnixStream) -> Result<(), String> {
    let mut daemon = daemon
        .try_clone()
        .map_err(|error| format!("couldn't send stdin: {error}"))?;
    thread::spawn(move || {
        if !io::stdin().is_terminal() {
            // fails when the daemon has read enough
            let _ = io::copy(&mut io::stdin().lock(), &mut daemon);
        }
        let _ = daemon.shutdown(Shutdown::Write);
    });
    Ok(())
}
