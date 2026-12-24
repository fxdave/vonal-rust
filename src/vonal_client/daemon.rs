use std::{io::Write, os::unix::net::UnixStream};

use crate::common::{socket_path, Commands, PluginReply};

pub fn connect() -> Result<UnixStream, String> {
    let socket = socket_path();
    UnixStream::connect(&socket).map_err(|error| {
        format!(
            "cannot reach vonal on {}: {error}.\n\
             Is the daemon running? Start it first.",
            socket.display()
        )
    })
}

pub fn send(daemon: &mut UnixStream, commands: &Commands) -> Result<(), String> {
    let message = bincode::serialize(commands).map_err(|error| format!("could not encode command: {error}"))?;
    daemon
        .write_all(&message)
        .map_err(|error| format!("couldn't send message: {error}"))
}

pub fn wait_for_reply(daemon: &mut UnixStream) -> Result<PluginReply, String> {
    bincode::deserialize_from(daemon)
        .map_err(|_| "vonal didn't answer. Is the daemon older than vonalc? Restart it.".into())
}
