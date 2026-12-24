//! `vonalc <plugin> [args…]`: commands sent to a plugin, which answers on the same connection.

use std::{
    io::Write,
    net::Shutdown,
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::Duration,
};

use crate::common::{Caller, Completion, PluginOutput, PluginReply};

const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

/// The connection of a `vonalc` waiting for a plugin's answer.
/// When it's dropped without an answer, the command is cancelled.
pub struct PluginClient {
    stream: Option<UnixStream>,
}

impl PluginClient {
    pub fn new(stream: UnixStream) -> Self {
        Self {
            stream: Some(stream),
        }
    }

    pub fn reply(mut self, output: PluginOutput) {
        self.send(&PluginReply::Output(output));
    }

    pub fn reply_with_completions(mut self, candidates: Vec<Completion>) {
        self.send(&PluginReply::Completions(candidates));
    }

    /// `vonalc` sends the command again, with its whole stdin
    #[allow(dead_code)]
    pub fn ask_for_stdin(mut self) {
        self.send(&PluginReply::NeedsStdin);
    }

    /// The returned connection gives the stdin of `vonalc` until its end.
    /// The client still waits for the reply.
    #[allow(dead_code)]
    pub fn stream_stdin(&mut self) -> Option<UnixStream> {
        let mut stream = self.stream.as_ref()?.try_clone().ok()?;
        let bytes = bincode::serialize(&PluginReply::StreamStdin).ok()?;
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        stream.write_all(&bytes).ok()?;
        let _ = stream.set_read_timeout(None);
        Some(stream)
    }

    fn send(&mut self, reply: &PluginReply) {
        let Some(mut stream) = self.stream.take() else {
            return;
        };
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        match bincode::serialize(reply) {
            Ok(bytes) => {
                if let Err(error) = stream.write_all(&bytes) {
                    eprintln!("Couldn't send the answer of a plugin: {error}");
                }
            }
            Err(error) => eprintln!("Couldn't encode the answer of a plugin: {error}"),
        }
        let _ = stream.shutdown(Shutdown::Both);
    }

    #[allow(dead_code)]
    pub fn close_without_reply(mut self) {
        self.stream = None;
    }

    #[allow(dead_code)]
    pub fn is_gone(&self) -> bool {
        let Some(stream) = &self.stream else {
            return true;
        };
        let mut poll = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: 0,
            revents: 0,
        };
        // SAFETY: one valid pollfd is given, with a zero timeout
        let ready = unsafe { libc::poll(&mut poll, 1, 0) };
        ready > 0 && poll.revents & (libc::POLLHUP | libc::POLLERR) != 0
    }
}

impl Drop for PluginClient {
    fn drop(&mut self) {
        self.send(&PluginReply::Output(PluginOutput::cancelled()));
    }
}

/// What a plugin can do outside of a frame: when it gets a command, or the window is hidden
pub struct CommandContext<'a> {
    #[allow(dead_code)]
    pub query: &'a mut String,
    show_window: bool,
    pub caller: Caller,
}

impl<'a> CommandContext<'a> {
    pub fn new(query: &'a mut String) -> Self {
        Self {
            query,
            show_window: false,
            caller: Caller::default(),
        }
    }

    #[allow(dead_code)]
    pub fn show_window(&mut self) {
        self.show_window = true;
    }

    pub fn wants_window(&self) -> bool {
        self.show_window
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;
    use crate::common::EXIT_CANCELLED;

    fn client_and_daemon_ends() -> (UnixStream, PluginClient) {
        let (client, daemon) = UnixStream::pair().unwrap();
        (client, PluginClient::new(daemon))
    }

    fn read_reply(mut stream: UnixStream) -> PluginReply {
        let mut buffer = Vec::new();
        stream.read_to_end(&mut buffer).unwrap();
        bincode::deserialize(&buffer).unwrap()
    }

    #[test]
    fn replies_once() {
        let (stream, client) = client_and_daemon_ends();
        client.reply(PluginOutput::stdout("hi\n".into()));
        assert_eq!(
            read_reply(stream),
            PluginReply::Output(PluginOutput::stdout("hi\n".into()))
        );
    }

    #[test]
    fn dropped_client_is_cancelled() {
        let (stream, client) = client_and_daemon_ends();
        drop(client);
        let PluginReply::Output(output) = read_reply(stream) else {
            panic!("expected an output");
        };
        assert_eq!(output.exit_code, EXIT_CANCELLED);
    }

    #[test]
    fn asks_for_stdin() {
        let (stream, client) = client_and_daemon_ends();
        client.ask_for_stdin();
        assert_eq!(read_reply(stream), PluginReply::NeedsStdin);
    }

    #[test]
    fn streams_stdin_then_replies() {
        let (mut stream, mut client) = client_and_daemon_ends();
        let mut reader = client.stream_stdin().unwrap();
        let reply: PluginReply = bincode::deserialize_from(&mut stream).unwrap();
        assert_eq!(reply, PluginReply::StreamStdin);
        stream.write_all(b"a\nb").unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut stdin = String::new();
        reader.read_to_string(&mut stdin).unwrap();
        assert_eq!(stdin, "a\nb");
        assert!(!client.is_gone());
        client.reply(PluginOutput::stdout("b\n".into()));
        assert_eq!(read_reply(stream), PluginReply::Output(PluginOutput::stdout("b\n".into())));
    }

    #[test]
    fn notices_a_gone_client() {
        let (stream, client) = client_and_daemon_ends();
        assert!(!client.is_gone());
        drop(stream);
        assert!(client.is_gone());
        client.close_without_reply();
    }
}
