//! The client side of the plugins: `vonalc <plugin> [args…]`.
//!
//! The plugin in the daemon parses the arguments and makes the output.
//! A client part is only needed for what can only be done in `vonalc`.

use std::{
    io::{IsTerminal, Read},
    net::Shutdown,
    os::unix::net::UnixStream,
    process::ExitCode,
};

use crate::common::{Command, Commands, Env, PluginOutput, PluginReply, EXIT_ERROR};

pub trait ClientPlugin {
    /// The arguments sent to the daemon, e.g. with what only `vonalc` knows
    fn args(&self, args: &[String]) -> Result<Vec<String>, String> {
        Ok(args.to_vec())
    }

    /// Reads stdin, when the plugin asked for it.
    /// A terminal isn't read, nobody would type the end of it.
    fn read_stdin(&self) -> Result<String, String> {
        let stdin = std::io::stdin();
        let mut input = String::new();
        if !stdin.is_terminal() {
            stdin
                .lock()
                .read_to_string(&mut input)
                .map_err(|error| format!("couldn't read stdin: {error}"))?;
        }
        Ok(input)
    }

    /// Candidates which only `vonalc` knows, like its files, instead of the daemon's
    fn complete(&self, _args: &[String]) -> Option<Vec<(String, String)>> {
        None
    }

    /// Prints the output of the plugin, and returns the exit code of `vonalc`
    fn print(&self, output: PluginOutput) -> ExitCode {
        print!("{}", output.stdout);
        eprint!("{}", output.stderr);
        ExitCode::from(output.exit_code)
    }
}

/// For the plugins without a client part
struct Generic;
impl ClientPlugin for Generic {}

/// `vonalc menu`: a template file is where the script is, not where the daemon is
struct Menu;
impl ClientPlugin for Menu {
    fn args(&self, args: &[String]) -> Result<Vec<String>, String> {
        let mut sent = Vec::with_capacity(args.len() + 2);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if arg == "--" {
                sent.push(arg.clone());
                sent.extend(args.by_ref().cloned());
                break;
            }
            let (name, value) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_string())),
                None => (arg.as_str(), None),
            };
            let value = match (name, value) {
                ("--template", None) => args.next().cloned(),
                (_, value) => value,
            };
            match (name, value) {
                ("--template", Some(value)) => {
                    let text = match value.strip_prefix('@') {
                        Some(path) => std::fs::read_to_string(path)
                            .map_err(|error| format!("couldn't read the template {path}: {error}"))?,
                        None => value,
                    };
                    sent.extend(["--template".into(), text]);
                }
                _ => sent.push(arg.clone()),
            }
        }
        Ok(sent)
    }

    /// The files of `--template @FILE`
    fn complete(&self, args: &[String]) -> Option<Vec<(String, String)>> {
        let (word, before) = args.split_last()?;
        let prefix = match word.split_once('@') {
            Some(("", _)) if before.last().is_some_and(|arg| arg == "--template") => "@",
            Some(("--template=", _)) => "--template=@",
            _ => return None,
        };
        let files = crate::complete::files(&word[prefix.len()..]);
        Some(files.into_iter().map(|file| (format!("{prefix}{file}"), String::new())).collect())
    }
}

pub fn client_part(name: &str) -> Box<dyn ClientPlugin> {
    match name {
        "menu" => Box::new(Menu),
        _ => Box::new(Generic),
    }
}

/// Runs the plugin's command, and returns the exit code of `vonalc`
pub fn run(name: &str, args: &[String]) -> ExitCode {
    let plugin = client_part(name);
    match request(plugin.as_ref(), name, args) {
        Ok(output) => plugin.print(output),
        Err(error) => {
            eprintln!("vonalc {name}: {error}");
            ExitCode::from(EXIT_ERROR)
        }
    }
}

fn request(
    plugin: &dyn ClientPlugin,
    name: &str,
    args: &[String],
) -> Result<PluginOutput, String> {
    let args = plugin.args(args)?;
    // stdin is only read when the plugin needs it: it may be a pipe that's never closed
    let mut stdin = None;
    loop {
        let commands = Commands(vec![Command::Plugin {
            name: name.into(),
            args: args.clone(),
            stdin: stdin.clone(),
            cwd: std::env::current_dir().ok().map(|dir| dir.to_string_lossy().into_owned()),
            env: Env(std::env::vars().collect()),
        }]);
        let mut stream = crate::send_open(&commands)?;
        match read_reply(&mut stream)? {
            PluginReply::Output(output) => return Ok(output),
            PluginReply::NeedsStdin if stdin.is_none() => stdin = Some(plugin.read_stdin()?),
            PluginReply::NeedsStdin => return Err("the plugin asked for stdin again".into()),
            PluginReply::Completions(_) => return Err("vonal answered something else".into()),
            PluginReply::StreamStdin => {
                stream_stdin(&stream)?;
                return match read_reply(&mut stream)? {
                    PluginReply::Output(output) => Ok(output),
                    _ => Err("the plugin asked for stdin again".into()),
                };
            }
        }
    }
}

/// Copies stdin to the daemon as it comes, while the answer is awaited
fn stream_stdin(stream: &UnixStream) -> Result<(), String> {
    let mut writer = stream
        .try_clone()
        .map_err(|error| format!("couldn't send stdin: {error}"))?;
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        if !stdin.is_terminal() {
            // an error means the daemon has stopped reading
            let _ = std::io::copy(&mut stdin.lock(), &mut writer);
        }
        let _ = writer.shutdown(Shutdown::Write);
    });
    Ok(())
}

fn read_reply(stream: &mut UnixStream) -> Result<PluginReply, String> {
    // the reply may come when the user has answered, which can take any time
    bincode::deserialize_from(stream)
        .map_err(|_| "vonal didn't answer. Is the daemon older than vonalc? Restart it.".into())
}
