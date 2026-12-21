//! Lets code outside the event loop, e.g. a plugin's background thread, control the daemon
//! the same way `vonalc` does.

use std::sync::OnceLock;

use crate::common::Command;

type Handler = Box<dyn Fn(Vec<Command>) + Send + Sync>;

static HANDLER: OnceLock<Handler> = OnceLock::new();

/// Called once by `main`, the handler passes the commands to the event loop.
pub fn set_command_handler(handler: impl Fn(Vec<Command>) + Send + Sync + 'static) {
    if HANDLER.set(Box::new(handler)).is_err() {
        eprintln!("The daemon command handler is already set");
    }
}

#[cfg_attr(not(feature = "plugin_host"), allow(dead_code))]
/// Runs the commands like `vonalc` would. They are handled by the event loop,
/// so it works from any thread and even while the window is hidden.
pub fn send_commands(commands: Vec<Command>) {
    match HANDLER.get() {
        Some(handler) => handler(commands),
        None => eprintln!("Commands are ignored, because the daemon isn't running: {commands:?}"),
    }
}
