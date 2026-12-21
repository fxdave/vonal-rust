//! Runs one script plugin as a child process.
//!
//! Every process has three threads, so the UI never waits for a script:
//! a writer that feeds stdin from a channel, a reader that handles the lines on stdout,
//! and one that logs stderr and keeps its last lines for the error message.

use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    os::unix::process::CommandExt,
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Map, Value};

use super::protocol::{FromScript, Row, ToScript, PROTOCOL_VERSION};

/// How many lines of stderr are kept for the error message
const STDERR_TAIL_LINES: usize = 8;
/// How long a stopped script gets to exit before it's killed
const KILL_TIMEOUT: Duration = Duration::from_secs(1);
/// Longer lines are cut in error messages
const MAX_LINE_IN_ERROR: usize = 200;

/// What and how to run
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    /// The program and its arguments, it's not run by a shell
    pub command: Vec<String>,
}

/// What a script needs from vonal, it's a trait so the tests can fake it
pub trait Host: Send + Sync + 'static {
    /// Saves the missing defaults to the config file, and returns the config of the plugin
    fn settings(
        &self,
        name: &str,
        prefix: &str,
        defaults: &Map<String, Value>,
    ) -> Map<String, Value>;
    /// Runs a command that doesn't change the state of the plugin, e.g. `copy`
    fn run_command(&self, name: &str, command: FromScript) -> Result<(), String>;
    /// The state has changed, it has to be drawn again
    fn repaint(&self);
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// Waiting for `hello`
    Starting,
    Ready,
    /// It has exited, failed to start or was stopped because of an error
    Dead {
        message: String,
        at: Instant,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub id: u64,
    pub rows: Arc<Vec<Row>>,
    pub claim: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub text: String,
    pub error: bool,
}

/// Shared between the UI and the threads of the process
#[derive(Debug)]
pub struct State {
    pub status: Status,
    /// The prefix from `hello`, the one in the config file wins over it
    pub prefix: Option<String>,
    /// The config last sent to the script
    pub config: Option<Map<String, Value>>,
    /// The id of the last query, it's 0 before the first one
    pub query_id: u64,
    pub query: String,
    pub full_query: String,
    pub query_sent_at: Instant,
    /// The last accepted rows, they may be for an older query until the new ones arrive
    pub answer: Option<Answer>,
    /// It's cleared when the query changes
    pub message: Option<Message>,
    /// The script changes the query, so the message is kept for the new one
    keep_message: bool,
    pub stderr_tail: VecDeque<String>,
}

impl State {
    fn new() -> Self {
        Self {
            status: Status::Starting,
            prefix: None,
            config: None,
            query_id: 0,
            query: String::new(),
            full_query: String::new(),
            query_sent_at: Instant::now(),
            answer: None,
            message: None,
            keep_message: false,
            stderr_tail: VecDeque::new(),
        }
    }

    /// Whether the script hasn't answered the current query yet
    pub fn is_waiting(&self) -> bool {
        self.query_id > 0 && self.answer.as_ref().map(|a| a.id) != Some(self.query_id)
    }

    fn set_error(&mut self, text: String) {
        self.message = Some(Message { text, error: true });
    }

    fn die(&mut self, message: String) {
        if !matches!(self.status, Status::Dead { .. }) {
            self.status = Status::Dead {
                message,
                at: Instant::now(),
            };
        }
    }
}

pub struct ScriptProcess {
    pub spec: Spec,
    pub state: Arc<Mutex<State>>,
    pub started_at: Instant,
    sender: Sender<String>,
    child: Arc<Mutex<Option<Child>>>,
    host: Arc<dyn Host>,
}

impl ScriptProcess {
    /// Starts the script. When it can't be started, the process is dead right away.
    pub fn spawn(spec: Spec, host: Arc<dyn Host>) -> Self {
        let state = Arc::new(Mutex::new(State::new()));
        let (sender, receiver) = mpsc::channel();
        let process = Self {
            spec,
            state,
            started_at: Instant::now(),
            sender,
            child: Arc::new(Mutex::new(None)),
            host,
        };

        if let Err(error) = process.start(receiver) {
            lock(&process.state).die(format!("Couldn't start it: {error}"));
        }
        process
    }

    fn start(&self, receiver: Receiver<String>) -> Result<(), String> {
        let (program, args) = self
            .spec
            .command
            .split_first()
            .ok_or("The command is empty")?;
        let mut child = Command::new(program)
            .args(args)
            .env("VONAL_PLUGIN_NAME", &self.spec.name)
            .env("VONAL_PROTOCOL", PROTOCOL_VERSION.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // its own group, so the programs it starts are stopped with it
            .process_group(0)
            .spawn()
            .map_err(|error| format!("{program}: {error}"))?;

        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        *lock(&self.child) = Some(child);

        thread::spawn(move || write_lines(stdin, receiver));

        let (stderr_done, stderr_done_receiver) = mpsc::channel();
        let name = self.spec.name.clone();
        let state = self.state.clone();
        thread::spawn(move || {
            read_stderr(&name, stderr, &state);
            let _ = stderr_done.send(());
        });

        let reader = Reader {
            name: self.spec.name.clone(),
            state: self.state.clone(),
            sender: self.sender.clone(),
            host: self.host.clone(),
        };
        let child = self.child.clone();
        thread::spawn(move || {
            reader.read(stdout);
            // the last lines of stderr explain the exit
            let _ = stderr_done_receiver.recv_timeout(Duration::from_millis(500));
            let message = exit_message(&child);
            lock(&reader.state).die(message);
            reader.host.repaint();
        });

        Ok(())
    }

    /// Sends the query, unless it's the same as the last one.
    /// Before `hello` it's only stored, it's sent when the script is ready.
    pub fn send_query(&self, query: &str, full_query: &str) {
        let mut state = lock(&self.state);
        if state.query_id > 0 && state.full_query == full_query {
            return;
        }
        state.query_id += 1;
        state.query = query.to_owned();
        state.full_query = full_query.to_owned();
        state.query_sent_at = Instant::now();
        if !std::mem::take(&mut state.keep_message) {
            state.message = None;
        }
        if state.status == Status::Ready {
            self.send(&query_message(&state));
        }
    }

    /// Sends the config, unless the script already has it
    pub fn send_config(&self, config: Map<String, Value>) {
        let mut state = lock(&self.state);
        if state.status != Status::Ready || state.config.as_ref() == Some(&config) {
            return;
        }
        self.send(&ToScript::Config {
            config: config.clone(),
        });
        state.config = Some(config);
    }

    /// Runs what an action of a row does
    pub fn activate(&self, row_id: Option<String>, action: &super::protocol::Action) {
        let reader = Reader {
            name: self.spec.name.clone(),
            state: self.state.clone(),
            sender: self.sender.clone(),
            host: self.host.clone(),
        };
        for command in &action.commands {
            match command {
                FromScript::Hello { .. } | FromScript::Rows { .. } => {
                    lock(&self.state)
                        .set_error("Only commands can be in the \"do\" of an action".into());
                }
                command => reader.handle(command.clone()),
            }
        }

        if let Some(action) = &action.id {
            let state = lock(&self.state);
            self.send(&ToScript::Action {
                action: action.clone(),
                row: row_id,
                query_id: state.query_id,
                query: state.query.clone(),
                full_query: state.full_query.clone(),
            });
        }
        self.host.repaint();
    }

    #[cfg(test)]
    pub fn is_dead(&self) -> bool {
        matches!(lock(&self.state).status, Status::Dead { .. })
    }

    /// Stops the script and the programs it started, without waiting for it
    pub fn stop(&self) {
        let Some(mut child) = lock(&self.child).take() else {
            return;
        };
        lock(&self.state).die("It was stopped".into());
        let group = -(child.id() as i32);
        // SAFETY: kill only sends a signal, the group is the script's own
        unsafe { libc::kill(group, libc::SIGTERM) };
        thread::spawn(move || {
            let deadline = Instant::now() + KILL_TIMEOUT;
            while Instant::now() < deadline {
                if let Ok(Some(_)) = child.try_wait() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            // SAFETY: as above
            unsafe { libc::kill(group, libc::SIGKILL) };
            let _ = child.wait();
        });
    }

    fn send(&self, message: &ToScript) {
        // it fails only when the writer has stopped, then the reader reports why
        let _ = self.sender.send(message.to_line());
    }
}

impl Drop for ScriptProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

fn query_message(state: &State) -> ToScript {
    ToScript::Query {
        id: state.query_id,
        query: state.query.clone(),
        full_query: state.full_query.clone(),
    }
}

/// Handles the messages of the script
struct Reader {
    name: String,
    state: Arc<Mutex<State>>,
    sender: Sender<String>,
    host: Arc<dyn Host>,
}

impl Reader {
    fn read(&self, stdout: impl Read) {
        let mut stdout = BufReader::new(stdout);
        let mut line = Vec::new();
        loop {
            line.clear();
            match stdout.read_until(b'\n', &mut line) {
                Ok(0) => return,
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line);
                    let text = text.trim();
                    if !text.is_empty() {
                        self.handle_line(text);
                    }
                }
                Err(error) => {
                    eprintln!("plugin {}: failed to read its output: {error}", self.name);
                    return;
                }
            }
        }
    }

    fn handle_line(&self, line: &str) {
        match FromScript::parse(line) {
            Ok(message) => self.handle(message),
            Err(error) => {
                let message = format!("Invalid message: {error}: {}", shorten(line));
                eprintln!("plugin {}: {message}", self.name);
                lock(&self.state).set_error(message);
            }
        }
        self.host.repaint();
    }

    fn handle(&self, message: FromScript) {
        match message {
            FromScript::Hello {
                protocol,
                prefix,
                config,
            } => self.handle_hello(protocol, prefix, config),
            FromScript::Rows { id, rows, claim } => {
                let mut state = lock(&self.state);
                let id = id.unwrap_or(state.query_id);
                // an answer to an old query is late, the newer one is coming
                if id == state.query_id && state.query_id > 0 {
                    state.answer = Some(Answer {
                        id,
                        rows: Arc::new(rows),
                        claim,
                    });
                }
            }
            FromScript::Message { text, error } => {
                lock(&self.state).message = Some(Message { text, error });
            }
            command => {
                if let FromScript::SetQuery { query } = &command {
                    let mut state = lock(&self.state);
                    state.keep_message = *query != state.full_query;
                }
                if let Err(error) = self.host.run_command(&self.name, command) {
                    eprintln!("plugin {}: {error}", self.name);
                    lock(&self.state).set_error(error);
                }
            }
        }
    }

    fn handle_hello(&self, protocol: u32, prefix: Option<String>, defaults: Map<String, Value>) {
        if lock(&self.state).status != Status::Starting {
            eprintln!("plugin {}: hello is sent twice, it's ignored", self.name);
            return;
        }
        if protocol > PROTOCOL_VERSION {
            lock(&self.state).die(format!(
                "It needs protocol version {protocol}, but this vonal supports {PROTOCOL_VERSION}. \
                 Please update vonal."
            ));
            return;
        }

        // the config file is written without holding the state
        let config =
            self.host
                .settings(&self.name, prefix.as_deref().unwrap_or_default(), &defaults);

        let mut state = lock(&self.state);
        if state.status != Status::Starting {
            return;
        }
        state.prefix = Some(match config.get("prefix") {
            Some(Value::String(prefix)) => prefix.clone(),
            _ => prefix.unwrap_or_default(),
        });
        let _ = self.sender.send(
            ToScript::Init {
                protocol: PROTOCOL_VERSION,
                name: self.name.clone(),
                config: config.clone(),
            }
            .to_line(),
        );
        state.config = Some(config);
        state.status = Status::Ready;
        if state.query_id > 0 {
            let _ = self.sender.send(query_message(&state).to_line());
        }
    }
}

fn write_lines(mut stdin: ChildStdin, receiver: Receiver<String>) {
    for line in receiver {
        if stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .is_err()
        {
            // the script has closed its input, the reader reports when it exits
            return;
        }
    }
}

fn read_stderr(name: &str, stderr: impl Read, state: &Mutex<State>) {
    let mut stderr = BufReader::new(stderr);
    let mut line = Vec::new();
    while let Ok(length) = stderr.read_until(b'\n', &mut line) {
        if length == 0 {
            return;
        }
        let text = String::from_utf8_lossy(&line).trim_end().to_string();
        eprintln!("plugin {name}: {text}");
        let mut state = lock(state);
        state.stderr_tail.push_back(text);
        if state.stderr_tail.len() > STDERR_TAIL_LINES {
            state.stderr_tail.pop_front();
        }
        line.clear();
    }
}

/// Why the script has stopped, it waits a bit for it to exit
fn exit_message(child: &Mutex<Option<Child>>) -> String {
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        let status = match lock(child).as_mut() {
            Some(child) => child.try_wait(),
            // it's stopped by vonal
            None => return "It was stopped".into(),
        };
        match status {
            Ok(Some(status)) => return format!("It exited ({status})"),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            Ok(None) => return "It closed its output".into(),
            Err(error) => return format!("It has stopped: {error}"),
        }
    }
}

fn shorten(line: &str) -> String {
    match line.char_indices().nth(MAX_LINE_IN_ERROR) {
        Some((index, _)) => format!("{}...", &line[..index]),
        None => line.to_owned(),
    }
}

/// A panicked thread must not take the plugin with it
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Default)]
    struct FakeHost {
        commands: Mutex<Vec<FromScript>>,
        saved_defaults: Mutex<Vec<(String, String, Map<String, Value>)>>,
    }

    impl Host for FakeHost {
        fn settings(
            &self,
            name: &str,
            prefix: &str,
            defaults: &Map<String, Value>,
        ) -> Map<String, Value> {
            lock(&self.saved_defaults).push((name.into(), prefix.into(), defaults.clone()));
            let mut config = defaults.clone();
            config.insert("prefix".into(), json!(prefix));
            config
        }
        fn run_command(&self, _name: &str, command: FromScript) -> Result<(), String> {
            if let FromScript::Run { command } = &command {
                if command.is_empty() {
                    return Err("empty".into());
                }
            }
            lock(&self.commands).push(command);
            Ok(())
        }
        fn repaint(&self) {}
    }

    fn spawn(script: &str) -> (ScriptProcess, Arc<FakeHost>) {
        let host = Arc::new(FakeHost::default());
        let spec = Spec {
            name: "test".into(),
            command: vec!["bash".into(), "-c".into(), script.into()],
        };
        (ScriptProcess::spawn(spec, host.clone()), host)
    }

    fn wait_for(process: &ScriptProcess, what: &str, check: impl Fn(&State) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if check(&lock(&process.state)) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out waiting for {what}: {:?}", lock(&process.state));
    }

    /// Echoes the query back as a row, and the init message as another one
    const ECHO: &str = r#"
        echo '{"type":"hello","protocol":1,"prefix":"e ","config":{"greeting":"hi"}}'
        read -r init
        while read -r line; do
            id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
            printf '{"type":"rows","id":%s,"rows":[{"label":%s},{"label":%s}]}\n' \
                "$id" "$(printf '%s' "$line" | sed 's/"/\\"/g; s/^/"/; s/$/"/')" \
                "$(printf '%s' "$init" | sed 's/"/\\"/g; s/^/"/; s/$/"/')"
        done
    "#;

    #[test]
    fn handshake_query_and_answer() {
        let (process, host) = spawn(ECHO);
        // sent before the script is ready, so it's sent after hello
        process.send_query("x", "e x");
        wait_for(&process, "the answer", |state| !state.is_waiting());

        let state = lock(&process.state);
        assert_eq!(state.status, Status::Ready);
        assert_eq!(state.prefix.as_deref(), Some("e "));
        let rows = &state.answer.as_ref().unwrap().rows;
        let query: Value = serde_json::from_str(&rows[0].label).unwrap();
        assert_eq!(
            query,
            json!({"type":"query","id":1,"query":"x","full_query":"e x"})
        );
        let init: Value = serde_json::from_str(&rows[1].label).unwrap();
        assert_eq!(
            init,
            json!({"type":"init","protocol":1,"name":"test",
                   "config":{"greeting":"hi","prefix":"e "}})
        );
        let saved = lock(&host.saved_defaults);
        assert_eq!(saved[0].1, "e ");
        assert_eq!(saved[0].2.get("greeting"), Some(&json!("hi")));
    }

    #[test]
    fn the_same_query_is_sent_once() {
        let (process, _host) = spawn(ECHO);
        process.send_query("x", "e x");
        process.send_query("x", "e x");
        wait_for(&process, "the answer", |state| !state.is_waiting());
        process.send_query("y", "e y");
        wait_for(&process, "the second answer", |state| {
            state.answer.as_ref().is_some_and(|answer| answer.id == 2)
        });
    }

    #[test]
    fn late_answers_are_ignored() {
        // it answers every query with id 1, even the later ones
        let (process, _host) = spawn(
            r#"echo '{"type":"hello","protocol":1}'
               read -r init
               read -r q; echo '{"type":"rows","id":1,"rows":[{"label":"first"}]}'
               read -r q; echo '{"type":"rows","id":1,"rows":[{"label":"late"}]}'
               echo '{"type":"message","text":"done"}'
               sleep 5"#,
        );
        process.send_query("a", "a");
        wait_for(&process, "the first answer", |state| !state.is_waiting());
        process.send_query("b", "b");
        wait_for(&process, "the message", |state| state.message.is_some());
        let state = lock(&process.state);
        assert_eq!(state.answer.as_ref().unwrap().rows[0].label, "first");
        assert!(state.is_waiting());
    }

    #[test]
    fn rows_without_id_are_for_the_current_query() {
        let (process, _host) = spawn(
            r#"echo '{"type":"hello","protocol":1}'
               read -r init; read -r q
               echo '{"type":"rows","rows":[{"label":"pushed"}],"break":false}'
               sleep 5"#,
        );
        process.send_query("a", "a");
        wait_for(&process, "the answer", |state| !state.is_waiting());
        let answer = lock(&process.state).answer.clone().unwrap();
        assert_eq!(answer.id, 1);
        assert!(!answer.claim);
    }

    #[test]
    fn invalid_json_is_an_error_and_the_script_keeps_working() {
        let (process, _host) = spawn(
            r#"echo '{"type":"hello","protocol":1}'
               echo 'this is not json'
               read -r init; read -r q
               echo '{"type":"rows","rows":[{"label":"ok"}]}'
               sleep 5"#,
        );
        process.send_query("a", "a");
        wait_for(&process, "the answer", |state| !state.is_waiting());
        let state = lock(&process.state);
        assert_eq!(state.status, Status::Ready);
        let message = state.message.as_ref().unwrap();
        assert!(message.error);
        assert!(
            message.text.contains("this is not json"),
            "{}",
            message.text
        );
    }

    #[test]
    fn commands_go_to_the_host() {
        let (process, host) = spawn(
            r#"echo '{"type":"hello","protocol":1}'
               echo '{"type":"copy","text":"secret"}'
               echo '{"type":"run","command":[]}'
               sleep 5"#,
        );
        wait_for(&process, "the error", |state| state.message.is_some());
        assert_eq!(
            *lock(&host.commands),
            vec![FromScript::Copy {
                text: "secret".into()
            }]
        );
        assert_eq!(lock(&process.state).message.as_ref().unwrap().text, "empty");
    }

    #[test]
    fn a_crash_is_reported_with_stderr() {
        let (process, _host) =
            spawn(r#"echo '{"type":"hello","protocol":1}'; echo 'something broke' >&2; exit 3"#);
        wait_for(&process, "the crash", |state| {
            matches!(state.status, Status::Dead { .. })
        });
        let state = lock(&process.state);
        let Status::Dead { message, .. } = &state.status else {
            unreachable!()
        };
        assert!(message.contains("exit status: 3"), "{message}");
        assert_eq!(state.stderr_tail.back().unwrap(), "something broke");
    }

    #[test]
    fn a_missing_program_is_dead_right_away() {
        let host = Arc::new(FakeHost::default());
        let spec = Spec {
            name: "missing".into(),
            command: vec!["/nonexistent/vonal-plugin".into()],
        };
        let process = ScriptProcess::spawn(spec, host);
        assert!(process.is_dead());
    }

    #[test]
    fn a_newer_protocol_is_refused() {
        let (process, _host) = spawn(r#"echo '{"type":"hello","protocol":99}'; sleep 5"#);
        wait_for(
            &process,
            "the refusal",
            |state| matches!(&state.status, Status::Dead { message, .. } if message.contains("99")),
        );
    }

    #[test]
    fn stop_kills_the_script_and_its_children() {
        let marker = std::env::temp_dir().join(format!("vonal-test-{}", std::process::id()));
        let script = format!(
            r#"echo '{{"type":"hello","protocol":1}}'
               (sleep 2; touch '{}') &
               sleep 30"#,
            marker.display()
        );
        let (process, _host) = spawn(&script);
        wait_for(&process, "hello", |state| state.status == Status::Ready);
        let started = Instant::now();
        drop(process);
        thread::sleep(Duration::from_secs(3));
        assert!(!marker.exists(), "a child of the script survived");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_slow_script_does_not_block() {
        // it never reads its input, so the pipe fills up
        let (process, _host) = spawn(r#"echo '{"type":"hello","protocol":1}'; sleep 30"#);
        wait_for(&process, "hello", |state| state.status == Status::Ready);
        let started = Instant::now();
        let long = "x".repeat(100_000);
        for i in 0..20 {
            process.send_query(&format!("{long}{i}"), &format!("{long}{i}"));
        }
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn actions_run_commands_and_tell_the_script() {
        let (process, host) = spawn(
            r#"echo '{"type":"hello","protocol":1}'
               read -r init; read -r q
               read -r action
               printf '{"type":"message","text":%s}\n' \
                   "$(printf '%s' "$action" | sed 's/"/\\"/g; s/^/"/; s/$/"/')"
               sleep 5"#,
        );
        process.send_query("q", "p q");
        wait_for(&process, "ready", |state| state.status == Status::Ready);
        let action: super::super::protocol::Action = serde_json::from_value(json!(
            {"id": "done", "do": [{"type": "copy", "text": "x"}]}
        ))
        .unwrap();
        process.activate(Some("r1".into()), &action);
        wait_for(&process, "the action", |state| state.message.is_some());
        let text = lock(&process.state).message.clone().unwrap().text;
        let sent: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            sent,
            json!({"type":"action","action":"done","row":"r1","query_id":1,
                   "query":"q","full_query":"p q"})
        );
        assert_eq!(
            *lock(&host.commands),
            vec![FromScript::Copy { text: "x".into() }]
        );
    }
}
