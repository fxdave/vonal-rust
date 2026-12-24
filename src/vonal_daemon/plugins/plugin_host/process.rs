//! Programs started by plugins, if the user allowed them.

use std::{
    io::Write,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

#[derive(Clone, Debug, PartialEq)]
pub struct ProcessResult {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Its output is collected in the background
pub struct Process {
    pid: u32,
    finished: Arc<Mutex<Option<ProcessResult>>>,
}

impl Process {
    pub fn start(
        program: &str,
        args: &[String],
        stdin: Option<String>,
        on_finished: impl FnOnce() + Send + 'static,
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
        // a program may print a lot before it reads all of its input, which would
        // be a deadlock on one thread
        if let (Some(mut pipe), Some(stdin)) = (child.stdin.take(), stdin) {
            thread::spawn(move || {
                let _ = pipe.write_all(stdin.as_bytes());
            });
        }
        let finished = Arc::new(Mutex::new(None));
        let thread_finished = finished.clone();
        thread::spawn(move || {
            let result = match child.wait_with_output() {
                Ok(output) => ProcessResult {
                    status: output.status.code(),
                    stdout: String::from_utf8_lossy(&output.stdout).to_string(),
                    stderr: String::from_utf8_lossy(&output.stderr).to_string(),
                },
                Err(error) => ProcessResult {
                    status: None,
                    stdout: String::new(),
                    stderr: error.to_string(),
                },
            };
            if let Ok(mut finished) = thread_finished.lock() {
                *finished = Some(result);
            }
            on_finished();
        });
        Ok(Self { pid, finished })
    }

    pub fn result_if_finished(&self) -> Option<ProcessResult> {
        self.finished.lock().ok()?.clone()
    }

    pub fn kill_if_running(&self) {
        let Ok(finished) = self.finished.lock() else {
            return;
        };
        // the result is stored right after the process was reaped, so until then
        // the pid isn't another one's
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
        self.kill_if_running();
    }
}

pub fn spawn_detached(program: &str, args: &[String]) -> std::io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let reap_zombie = move || child.wait();
    thread::spawn(reap_zombie);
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
            process.result_if_finished(),
            Some(ProcessResult {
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
        assert_eq!(process.result_if_finished(), None);
        process.kill_if_running();
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(process.result_if_finished().unwrap().status, None);
    }
}
