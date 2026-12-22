//! The client side of the plugins: `vonalc <plugin> [args…]`.
//!
//! The plugin in the daemon parses the arguments and makes the output.
//! A client part is only needed for what can only be done in `vonalc`.

use std::{
    io::{IsTerminal, Read},
    process::ExitCode,
};

use crate::common::{Command, Commands, PluginOutput, PluginReply, EXIT_ERROR};

pub trait ClientPlugin {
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

/// The client parts, by the name of the plugin's command
const CLIENT_PARTS: &[(&str, fn() -> Box<dyn ClientPlugin>)] = &[];

fn client_part(name: &str) -> Box<dyn ClientPlugin> {
    CLIENT_PARTS
        .iter()
        .find(|(command, _)| *command == name)
        .map_or_else(|| Box::new(Generic) as Box<dyn ClientPlugin>, |(_, new)| new())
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
    // stdin is only read when the plugin needs it: it may be a pipe that's never closed
    let mut stdin = None;
    loop {
        let commands = Commands(vec![Command::Plugin {
            name: name.into(),
            args: args.to_vec(),
            stdin: stdin.clone(),
        }]);
        match reply(&commands)? {
            PluginReply::Output(output) => return Ok(output),
            PluginReply::NeedsStdin if stdin.is_none() => stdin = Some(plugin.read_stdin()?),
            PluginReply::NeedsStdin => return Err("the plugin asked for stdin again".into()),
        }
    }
}

fn reply(commands: &Commands) -> Result<PluginReply, String> {
    let mut stream = crate::send(commands)?;
    // the reply may come when the user has answered, which can take any time
    let mut buffer = Vec::new();
    stream
        .read_to_end(&mut buffer)
        .map_err(|error| format!("couldn't read the answer: {error}"))?;
    bincode::deserialize(&buffer)
        .map_err(|_| "vonal didn't answer. Is the daemon older than vonalc? Restart it.".into())
}
