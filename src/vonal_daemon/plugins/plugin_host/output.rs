//! A plugin's stdout and stderr: printed by vonal with the plugin's name,
//! and the last lines of stderr are kept, e.g. a Rust panic's message, to
//! show why a plugin stopped.

use std::{
    collections::VecDeque,
    io::Write,
    sync::{Arc, Mutex},
};

use bytes::Bytes;
use wasmtime_wasi::{
    async_trait,
    cli::{IsTerminal, StdoutStream},
    p2::{OutputStream, Pollable, StreamError},
};

/// The most a plugin can write at once
const WRITE_BUDGET: usize = 64 * 1024;
/// The lines which are kept
const KEPT_LINES: usize = 8;

#[derive(Clone)]
pub struct GuestOutput {
    prefix: Arc<str>,
    is_stderr: bool,
    state: Arc<Mutex<OutputState>>,
}

#[derive(Default)]
struct OutputState {
    /// The line which is being written
    line: Vec<u8>,
    lines: VecDeque<String>,
}

impl GuestOutput {
    pub fn new(name: &str, is_stderr: bool) -> Self {
        Self {
            prefix: Arc::from(format!("[{name}] ")),
            is_stderr,
            state: Default::default(),
        }
    }

    /// The last lines, without a Rust panic's "note: run with RUST_BACKTRACE"
    pub fn last_lines(&self) -> Vec<String> {
        let Ok(state) = self.state.lock() else {
            return Vec::new();
        };
        let unfinished = String::from_utf8_lossy(&state.line).to_string();
        state
            .lines
            .iter()
            .cloned()
            .chain(Some(unfinished))
            .filter(|line| !line.trim().is_empty() && !line.starts_with("note: "))
            .collect()
    }

    /// Forgets the lines, e.g. before a call, to know what it printed
    pub fn clear(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.lines.clear();
            state.line.clear();
        }
    }

    fn write_bytes(&self, bytes: &[u8]) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        for byte in bytes {
            if *byte != b'\n' {
                state.line.push(*byte);
                // a line without an end isn't kept forever
                if state.line.len() < WRITE_BUDGET {
                    continue;
                }
            }
            let line = String::from_utf8_lossy(&state.line).to_string();
            state.line.clear();
            self.print(&line);
            if state.lines.len() == KEPT_LINES {
                state.lines.pop_front();
            }
            state.lines.push_back(line);
        }
    }

    fn print(&self, line: &str) {
        let line = format!("{}{line}\n", self.prefix);
        let _ = if self.is_stderr {
            std::io::stderr().write_all(line.as_bytes())
        } else {
            std::io::stdout().write_all(line.as_bytes())
        };
    }
}

impl IsTerminal for GuestOutput {
    fn is_terminal(&self) -> bool {
        false
    }
}

impl StdoutStream for GuestOutput {
    fn p2_stream(&self) -> Box<dyn OutputStream> {
        Box::new(self.clone())
    }

    fn async_stream(&self) -> Box<dyn tokio::io::AsyncWrite + Send + Sync> {
        // only for WASIp3, which vonal doesn't offer
        Box::new(tokio::io::sink())
    }
}

#[async_trait]
impl OutputStream for GuestOutput {
    fn write(&mut self, bytes: Bytes) -> Result<(), StreamError> {
        if bytes.len() > WRITE_BUDGET {
            return Err(StreamError::Trap(wasmtime::format_err!(
                "it wrote more than it was allowed to"
            )));
        }
        self.write_bytes(&bytes);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), StreamError> {
        Ok(())
    }

    fn check_write(&mut self) -> Result<usize, StreamError> {
        Ok(WRITE_BUDGET)
    }
}

#[async_trait]
impl Pollable for GuestOutput {
    async fn ready(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_lines() {
        let output = GuestOutput::new("test", true);
        output.write_bytes(b"thread 'main' panicked at src/lib.rs:1:1:\nboom\n");
        output.write_bytes(b"note: run with `RUST_BACKTRACE=1`\n");
        assert_eq!(
            output.last_lines(),
            vec!["thread 'main' panicked at src/lib.rs:1:1:", "boom"]
        );
        for i in 0..20 {
            output.write_bytes(format!("{i}\n").as_bytes());
        }
        assert_eq!(output.last_lines().len(), KEPT_LINES);
        assert_eq!(output.last_lines().last().unwrap(), "19");
        output.clear();
        assert!(output.last_lines().is_empty());
    }

    #[test]
    fn an_unfinished_line_is_kept_too() {
        let output = GuestOutput::new("test", true);
        output.write_bytes(b"no newline");
        assert_eq!(output.last_lines(), vec!["no newline"]);
    }
}
