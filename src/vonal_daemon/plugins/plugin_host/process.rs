//! Programs started by plugins, if the user allowed them.

use std::{
    io::Write,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

/// What a finished program printed
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// A program started with `run`, its output is collected in the background
pub struct Process {
    pid: u32,
    finished: Arc<Mutex<Option<Finished>>>,
}

impl Process {
    /// Starts it, `done` is called when it finished
    pub fn start(
        program: &str,
        args: &[String],
        stdin: Option<String>,
        done: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Self> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let pid = child.id();
        // in its own thread, so a program which prints a lot before it
        // reads all its input doesn't wait for vonal forever
        if let (Some(mut pipe), Some(stdin)) = (child.stdin.take(), stdin) {
            thread::spawn(move || {
                let _ = pipe.write_all(stdin.as_bytes());
            });
        }
        let finished = Arc::new(Mutex::new(None));
        let thread_finished = finished.clone();
        thread::spawn(move || {
            let result = match child.wait_with_output() {
                Ok(output) => Finished {
                    status: output.status.code(),
                    stdout: String::from_utf8_lossy(&output.stdout).to_string(),
                    stderr: String::from_utf8_lossy(&output.stderr).to_string(),
                },
                Err(error) => Finished {
                    status: None,
                    stdout: String::new(),
                    stderr: error.to_string(),
                },
            };
            if let Ok(mut finished) = thread_finished.lock() {
                *finished = Some(result);
            }
            done();
        });
        Ok(Self { pid, finished })
    }

    /// Its output, once it has finished
    pub fn poll(&self) -> Option<Finished> {
        self.finished.lock().ok()?.clone()
    }

    /// Stops it, if it still runs
    pub fn kill(&self) {
        let Ok(finished) = self.finished.lock() else {
            return;
        };
        // its output is stored right after it was reaped, so the pid is
        // its own, but for that moment
        if finished.is_none() {
            // SAFETY: only sends a signal
            unsafe {
                libc::kill(self.pid as libc::pid_t, libc::SIGTERM);
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Starts a program which runs on its own, like an application
pub fn spawn(program: &str, args: &[String]) -> std::io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // reaped when it ends, so it isn't left as a zombie
    thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;

    #[test]
    fn collects_the_output() {
        let (sender, receiver) = mpsc::channel();
        let process = Process::start(
            "sh",
            &["-c".into(), "cat; echo err >&2; exit 3".into()],
            Some("hello".into()),
            move || sender.send(()).unwrap(),
        )
        .unwrap();
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(
            process.poll(),
            Some(Finished {
                status: Some(3),
                stdout: "hello".into(),
                stderr: "err\n".into(),
            })
        );
    }

    #[test]
    fn can_be_stopped() {
        let (sender, receiver) = mpsc::channel();
        let process =
            Process::start("sleep", &["30".into()], None, move || sender.send(()).unwrap())
                .unwrap();
        assert_eq!(process.poll(), None);
        process.kill();
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(process.poll().unwrap().status, None);
    }
}
