//! Where the data of a menu comes from: stdin of `vonalc`, or a command,
//! read as it comes by a thread

use std::{
    io::Read,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex,
    },
};

#[derive(Debug, PartialEq)]
pub enum Event {
    Text(String),
    /// The end, with why the command failed
    End(Option<String>),
}

/// Wakes the window when data comes, once it's known
pub type Waker = Arc<Mutex<Option<egui::Context>>>;

pub struct Source {
    /// The events of every run, by the number of the run
    events: Receiver<(u64, Event)>,
    sender: Sender<(u64, Event)>,
    pub waker: Waker,
    run: u64,
    /// The process group of the running command
    running: Option<i32>,
}

impl Source {
    pub fn new() -> Self {
        let (sender, events) = channel();
        Self {
            events,
            sender,
            waker: Waker::default(),
            run: 0,
            running: None,
        }
    }

    /// Reads from `reader` until its end
    pub fn read(&mut self, reader: impl Read + Send + 'static) {
        self.run += 1;
        let (run, sender, waker) = (self.run, self.sender.clone(), self.waker.clone());
        std::thread::spawn(move || {
            read_into(reader, run, &sender, &waker);
            let _ = sender.send((run, Event::End(None)));
            wake(&waker);
        });
    }

    /// Runs the command with `sh -c` in `dir`, with `env` (of `vonalc`) and the
    /// query in `$VONAL_QUERY`. The previous run is stopped, and what it still
    /// sends is dropped.
    pub fn run(&mut self, command: &str, query: &str, dir: Option<&str>, env: &[(String, String)]) {
        self.stop();
        self.run += 1;
        let mut process = Command::new("sh");
        if !env.is_empty() {
            process.env_clear().envs(env.iter().cloned());
        }
        process
            .args(["-c", command])
            .env("VONAL_QUERY", query)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // its own group, so the whole pipeline can be stopped
            .process_group(0);
        if let Some(dir) = dir {
            process.current_dir(dir);
        }
        let (run, sender, waker) = (self.run, self.sender.clone(), self.waker.clone());
        let mut child = match process.spawn() {
            Ok(child) => child,
            Err(error) => {
                let _ = sender.send((run, Event::End(Some(format!("couldn't run the data command: {error}")))));
                return;
            }
        };
        self.running = Some(child.id() as i32);
        std::thread::spawn(move || {
            let mut stderr = child.stderr.take().unwrap();
            let errors = std::thread::spawn(move || {
                let mut text = String::new();
                let _ = stderr.read_to_string(&mut text);
                text
            });
            read_into(child.stdout.take().unwrap(), run, &sender, &waker);
            let errors = errors.join().unwrap_or_default();
            let failure = match child.wait() {
                Ok(status) if status.success() => None,
                Ok(status) if errors.trim().is_empty() => Some(format!("the data command failed: {status}")),
                _ => Some(errors.trim_end().to_string()),
            };
            let _ = sender.send((run, Event::End(failure)));
            wake(&waker);
        });
    }

    /// The events of the latest run
    pub fn poll(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok((run, event)) = self.events.try_recv() {
            if run != self.run {
                continue;
            }
            if matches!(event, Event::End(_)) {
                self.running = None;
            }
            events.push(event);
        }
        events
    }

    fn stop(&mut self) {
        if let Some(group) = self.running.take() {
            // SAFETY: a signal to the process group which was started
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        self.stop();
    }
}

fn wake(waker: &Waker) {
    if let Some(ctx) = waker.lock().ok().and_then(|ctx| ctx.clone()) {
        ctx.request_repaint();
    }
}

/// Sends what's read, as text. A character cut between reads waits for its end.
fn read_into(mut reader: impl Read, run: u64, sender: &Sender<(u64, Event)>, waker: &Waker) {
    let mut buffer = vec![0; 64 * 1024];
    let mut pending = Vec::new();
    while let Ok(read @ 1..) = reader.read(&mut buffer) {
        pending.extend_from_slice(&buffer[..read]);
        let whole = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(error) if error.error_len().is_none() => error.valid_up_to(),
            Err(_) => pending.len(),
        };
        let text = String::from_utf8_lossy(&pending[..whole]).into_owned();
        pending.drain(..whole);
        if sender.send((run, Event::Text(text))).is_err() {
            return;
        }
        wake(waker);
    }
    if !pending.is_empty() {
        let _ = sender.send((run, Event::Text(String::from_utf8_lossy(&pending).into_owned())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The events until the end of the latest run
    fn until_end(source: &mut Source) -> (String, Option<String>) {
        let mut text = String::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            for event in source.poll() {
                match event {
                    Event::Text(part) => text.push_str(&part),
                    Event::End(failure) => return (text, failure),
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no end, so far {text:?}");
    }

    #[test]
    fn reads_as_it_comes() {
        let (mut writer, reader) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut source = Source::new();
        source.read(reader);
        std::io::Write::write_all(&mut writer, "a\né".as_bytes()[..3].as_ref()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        // the cut é waits
        assert_eq!(source.poll(), [Event::Text("a\n".into())]);
        std::io::Write::write_all(&mut writer, &"é".as_bytes()[1..]).unwrap();
        drop(writer);
        assert_eq!(until_end(&mut source), ("é".into(), None));
    }

    #[test]
    fn the_query_is_in_the_environment_only() {
        let mut source = Source::new();
        let query = "$(touch /tmp/vonal-injected) `id` \"'; echo no";
        source.run("printf '%s' \"$VONAL_QUERY\"", query, None, &[]);
        assert_eq!(until_end(&mut source), (query.to_string(), None));
        assert!(!std::path::Path::new("/tmp/vonal-injected").exists());
        source.run("pwd", "", Some("/"), &[]);
        assert_eq!(until_end(&mut source).0, "/\n");
        // the environment of `vonalc`, instead of the daemon's
        let path = std::env::var("PATH").unwrap();
        let env = [("VONAL_TEST_CALLER".to_string(), "from vonalc".to_string()), ("PATH".to_string(), path)];
        source.run("echo \"$VONAL_TEST_CALLER|$VONAL_QUERY|${HOME-none}\"", "q", None, &env);
        assert_eq!(until_end(&mut source).0, "from vonalc|q|none\n");
    }

    #[test]
    fn a_new_run_stops_the_old_one() {
        let mut source = Source::new();
        source.run("echo old; sleep 5; echo late", "", None, &[]);
        std::thread::sleep(Duration::from_millis(200));
        let group = source.running.unwrap();
        source.run("echo \"new $VONAL_QUERY\"", "b", None, &[]);
        // what the old run sent is dropped
        assert_eq!(until_end(&mut source), ("new b\n".into(), None));
        std::thread::sleep(Duration::from_millis(100));
        // SAFETY: only asks whether the group exists
        assert_ne!(unsafe { libc::kill(-group, 0) }, 0, "the old run is still running");
        // stopped with the menu too
        source.run("sleep 5", "", None, &[]);
        let group = source.running.unwrap();
        drop(source);
        std::thread::sleep(Duration::from_millis(100));
        assert_ne!(unsafe { libc::kill(-group, 0) }, 0);
    }

    #[test]
    fn a_failing_command_tells_why() {
        let mut source = Source::new();
        source.run("echo partial; echo 'no such thing' >&2; exit 3", "", None, &[]);
        assert_eq!(until_end(&mut source), ("partial\n".into(), Some("no such thing".into())));
        source.run("exit 4", "", None, &[]);
        assert!(until_end(&mut source).1.unwrap().contains("4"));
    }
}
