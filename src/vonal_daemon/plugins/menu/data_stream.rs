use std::{
    io::Read,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        mpsc::{channel, Receiver, Sender},
        Arc, Mutex,
    },
};

use crate::common::Caller;

#[derive(Debug, PartialEq)]
pub enum Event {
    Text(String),
    End { failure: Option<String> },
}

/// `None` until the first frame
type RunId = u64;

pub type Waker = Arc<Mutex<Option<egui::Context>>>;

pub struct DataStream {
    events_of_runs: Receiver<(RunId, Event)>,
    sender: Sender<(RunId, Event)>,
    pub waker: Waker,
    latest_run: RunId,
    process_group: Option<i32>,
}

impl DataStream {
    pub fn new() -> Self {
        let (sender, events_of_runs) = channel();
        Self {
            events_of_runs,
            sender,
            waker: Waker::default(),
            latest_run: 0,
            process_group: None,
        }
    }

    pub fn start_reading(&mut self, reader: impl Read + Send + 'static) {
        self.latest_run += 1;
        let (run, sender, waker) = (self.latest_run, self.sender.clone(), self.waker.clone());
        std::thread::spawn(move || {
            send_text(reader, run, &sender, &waker);
            let _ = sender.send((run, Event::End { failure: None }));
            wake(&waker);
        });
    }

    /// Replaces the previous run, what it still sends is dropped
    pub fn run_command(&mut self, command: &str, query: &str, caller: &Caller) {
        self.stop_command();
        self.latest_run += 1;
        const NEW_GROUP: i32 = 0;
        let mut process = Command::new("sh");
        if !caller.env.0.is_empty() {
            process.env_clear().envs(caller.env.0.iter().cloned());
        }
        process
            .args(["-c", command])
            .env("VONAL_QUERY", query)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(NEW_GROUP);
        if let Some(dir) = &caller.cwd {
            process.current_dir(dir);
        }
        let (run, sender, waker) = (self.latest_run, self.sender.clone(), self.waker.clone());
        let mut child = match process.spawn() {
            Ok(child) => child,
            Err(error) => {
                let _ = sender.send((run, Event::End { failure: Some(format!("couldn't run the data command: {error}")) }));
                return;
            }
        };
        self.process_group = Some(child.id() as i32);
        std::thread::spawn(move || {
            let mut stderr = child.stderr.take().unwrap();
            let errors = std::thread::spawn(move || {
                let mut text = String::new();
                let _ = stderr.read_to_string(&mut text);
                text
            });
            send_text(child.stdout.take().unwrap(), run, &sender, &waker);
            let errors = errors.join().unwrap_or_default();
            let failure = match child.wait() {
                Ok(status) if status.success() => None,
                Ok(status) if errors.trim().is_empty() => Some(format!("the data command failed: {status}")),
                _ => Some(errors.trim_end().to_string()),
            };
            let _ = sender.send((run, Event::End { failure }));
            wake(&waker);
        });
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        while let Ok((run, event)) = self.events_of_runs.try_recv() {
            if run != self.latest_run {
                continue;
            }
            if matches!(event, Event::End { .. }) {
                self.process_group = None;
            }
            events.push(event);
        }
        events
    }

    fn stop_command(&mut self) {
        if let Some(group) = self.process_group.take() {
            // SAFETY: a signal to the process group which was started
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
    }
}

impl Drop for DataStream {
    fn drop(&mut self) {
        self.stop_command();
    }
}

fn wake(waker: &Waker) {
    if let Some(ctx) = waker.lock().ok().and_then(|ctx| ctx.clone()) {
        ctx.request_repaint();
    }
}

/// A character cut between two reads waits for its end
fn send_text(mut reader: impl Read, run: RunId, sender: &Sender<(RunId, Event)>, waker: &Waker) {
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
    use crate::common::Env;
    use std::time::{Duration, Instant};

    fn until_end(stream: &mut DataStream) -> (String, Option<String>) {
        let mut text = String::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            for event in stream.take_events() {
                match event {
                    Event::Text(part) => text.push_str(&part),
                    Event::End { failure } => return (text, failure),
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no end, so far {text:?}");
    }

    #[test]
    fn reads_as_it_comes() {
        let (mut writer, reader) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut stream = DataStream::new();
        stream.start_reading(reader);
        std::io::Write::write_all(&mut writer, "a\né".as_bytes()[..3].as_ref()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(stream.take_events(), [Event::Text("a\n".into())]);
        std::io::Write::write_all(&mut writer, &"é".as_bytes()[1..]).unwrap();
        drop(writer);
        assert_eq!(until_end(&mut stream), ("é".into(), None));
    }

    #[test]
    fn the_query_is_in_the_environment_only() {
        let mut stream = DataStream::new();
        let query = "$(touch /tmp/vonal-injected) `id` \"'; echo no";
        stream.run_command("printf '%s' \"$VONAL_QUERY\"", query, &Caller::default());
        assert_eq!(until_end(&mut stream), (query.to_string(), None));
        assert!(!std::path::Path::new("/tmp/vonal-injected").exists());
        stream.run_command("pwd", "", &Caller { cwd: Some("/".into()), ..Default::default() });
        assert_eq!(until_end(&mut stream).0, "/\n");
        let path = std::env::var("PATH").unwrap();
        let env = vec![("VONAL_TEST_CALLER".to_string(), "from vonalc".to_string()), ("PATH".to_string(), path)];
        let caller = Caller { env: Env(env), ..Default::default() };
        stream.run_command("echo \"$VONAL_TEST_CALLER|$VONAL_QUERY|${HOME-none}\"", "q", &caller);
        assert_eq!(until_end(&mut stream).0, "from vonalc|q|none\n");
    }

    #[test]
    fn a_new_run_stops_the_old_one() {
        let mut stream = DataStream::new();
        stream.run_command("echo old; sleep 5; echo late", "", &Caller::default());
        std::thread::sleep(Duration::from_millis(200));
        let group = stream.process_group.unwrap();
        stream.run_command("echo \"new $VONAL_QUERY\"", "b", &Caller::default());
        assert_eq!(until_end(&mut stream), ("new b\n".into(), None));
        std::thread::sleep(Duration::from_millis(100));
        // SAFETY: only asks whether the group exists
        assert_ne!(unsafe { libc::kill(-group, 0) }, 0, "the old run is still running");
        stream.run_command("sleep 5", "", &Caller::default());
        let group = stream.process_group.unwrap();
        drop(stream);
        std::thread::sleep(Duration::from_millis(100));
        assert_ne!(unsafe { libc::kill(-group, 0) }, 0);
    }

    #[test]
    fn a_failing_command_tells_why() {
        let mut stream = DataStream::new();
        stream.run_command("echo partial; echo 'no such thing' >&2; exit 3", "", &Caller::default());
        assert_eq!(until_end(&mut stream), ("partial\n".into(), Some("no such thing".into())));
        stream.run_command("exit 4", "", &Caller::default());
        assert!(until_end(&mut stream).1.unwrap().contains("4"));
    }
}
