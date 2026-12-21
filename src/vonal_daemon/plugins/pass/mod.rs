use crate::{
    config::{ConfigBuilder, ConfigError},
    theme::list::{self, ListState},
};
use std::{
    cmp::Ordering,
    error::Error,
    fmt::Display,
    io::{BufRead, BufReader, Write},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

use super::{Plugin, PluginContext};

const DEFAULT_PREFIX: &str = "pass";
const DEFAULT_LIST_LENGTH: usize = 10;
const DEFAULT_LIST_PASSWORDS_COMMAND: &str = r#"
shopt -s nullglob globstar
prefix=${PASSWORD_STORE_DIR-~/.password-store}
password_files=( "$prefix"/**/*.gpg )
password_files=( "${password_files[@]#"$prefix"/}" )
password_files=( "${password_files[@]%.gpg}" )
printf '%s\n' "${password_files[@]}"
"#;
const DEFAULT_COPY_PASSWORD_COMMAND: &str = r#"pass show -c "$PASSWORD_NAME""#;
const DEFAULT_SHOW_PASSWORD_COMMAND: &str = r#"pass show "$PASSWORD_NAME""#;
const DEFAULT_COPY_OTP_COMMAND: &str = r#"pass otp -c "$PASSWORD_NAME""#;
const DEFAULT_SHOW_OTP_COMMAND: &str = r#"pass otp "$PASSWORD_NAME""#;
const DEFAULT_GENERATE_PASSWORD_COMMAND: &str = r#"pass generate "$PASSWORD_NAME""#;
const DEFAULT_MANUAL_ADD_PASSWORD_COMMAND: &str = r#"pass insert -e "$PASSWORD_NAME""#;
const DEFAULT_DELETE_PASSWORD_COMMAND: &str = r#"pass delete -f "$PASSWORD_NAME""#;
const ADDED_MESSAGE: &str = "Password is added and copied to the clipboard!";
/// Gives time for the window to hide and for the focus to return to the previous window
const TYPE_PASSWORD_DELAY: Duration = Duration::from_millis(200);

#[derive(Clone, Copy)]
enum Secret {
    Password,
    Otp,
}

/// The default of the removed `command_type_password`, which an older version saved to every
/// config file. See `migrate_config`.
const LEGACY_DEFAULT_TYPE_PASSWORD_COMMAND: &str = r#"pass show {name} \
| { IFS= read -r pass; printf %s "$pass"; } \
| xdotool type --clearmodifiers --file -"#;

struct MessageState {
    message: String,
    query: String,
}

type Job = Box<dyn FnOnce() -> Result<(), Box<dyn Error>> + Send>;

#[derive(Default)]
pub struct Pass {
    /// Shared with the background jobs, which put their results here
    message: Arc<Mutex<Option<MessageState>>>,
    config_command_list_passwords: String,
    config_command_copy_password: String,
    config_command_show_password: String,
    config_command_copy_otp: String,
    config_command_show_otp: String,
    config_command_generate_password: String,
    config_command_manual_add_password: String,
    config_command_delete_password: String,
    config_prefix: String,
    config_list_length: usize,
}

impl Pass {
    pub fn new() -> Self {
        Default::default()
    }

    fn list_passwords(&self, keyword: &str) -> Result<Vec<String>, Box<dyn Error>> {
        let call = Command::new("bash")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .arg("-c")
            .arg(&self.config_command_list_passwords)
            .spawn()?
            .wait_with_output()?;

        let stderr = String::from_utf8_lossy(&call.stderr);
        if !stderr.is_empty() {
            return Err(Box::new(PassError(stderr.to_string())));
        }

        let stdout = String::from_utf8_lossy(&call.stdout);
        Ok(filter_and_sort(&stdout, keyword))
    }

    fn create_command(&self, command: &str, name: &str) -> Command {
        create_command(command, name)
    }

    fn copy_command(&self, secret: Secret) -> &str {
        match secret {
            Secret::Password => &self.config_command_copy_password,
            Secret::Otp => &self.config_command_copy_otp,
        }
    }

    fn show_command(&self, secret: Secret) -> &str {
        match secret {
            Secret::Password => &self.config_command_show_password,
            Secret::Otp => &self.config_command_show_otp,
        }
    }

    /// Runs in the background, because decrypting can wait on a passphrase prompt,
    /// and blocking the event loop would freeze the daemon until it's answered.
    fn copy_secret(&self, secret: Secret, name: &str) {
        let mut command = self.create_command(self.copy_command(secret), name);
        thread::spawn(move || match copy_first_line(&mut command) {
            Ok(Some(message)) => notify(&message),
            Ok(None) => {}
            Err(error) => notify(&error.to_string()),
        });
    }

    fn type_secret(&self, secret: Secret, name: &str, is_wayland: bool) {
        let mut command = self.create_command(self.show_command(secret), name);
        thread::spawn(move || {
            if let Err(error) = type_first_line(&mut command, is_wayland) {
                notify(&error.to_string());
            }
        });
    }

    /// Runs `job` in the background and shows its result as the message of `query`.
    /// `pass` can be slow, e.g. when it runs git hooks, and the event loop must not wait for it.
    fn run_job(&self, egui_ctx: &egui::Context, query: &str, success: &str, job: Job) {
        self.add_message(query.to_owned(), "Working...".into());
        let message = self.message.clone();
        let egui_ctx = egui_ctx.clone();
        let query = query.to_owned();
        let success = success.to_owned();
        thread::spawn(move || {
            let text = match job() {
                Ok(()) => success,
                Err(error) => error.to_string(),
            };
            *lock(&message) = Some(MessageState {
                message: text,
                query,
            });
            egui_ctx.request_repaint();
        });
    }

    fn render_copy_button(
        &self,
        rui: &mut crate::theme::list::RowUi,
        gl_window: &crate::windowing::GlutinWindowContext,
        secret: Secret,
        pw: &str,
        query: &mut String,
    ) {
        if rui.primary_action("Copy").activated {
            gl_window.set_visible(false);
            self.copy_secret(secret, pw);
            *query = "".into();
            ListState::reset(rui.ui.ctx(), 0);
        }
    }

    fn render_type_button(
        &self,
        rui: &mut crate::theme::list::RowUi,
        gl_window: &crate::windowing::GlutinWindowContext,
        secret: Secret,
        pw: &str,
        query: &mut String,
    ) {
        if rui.primary_action("Type").activated {
            gl_window.set_visible(false);
            self.type_secret(secret, pw, gl_window.is_wayland());
            *query = "".into();
            ListState::reset(rui.ui.ctx(), 0);
        }
    }

    fn is_existing_password(&self, password: &str) -> Result<bool, Box<dyn Error>> {
        Ok(self.list_passwords("")?.iter().any(|pw| pw == password))
    }

    fn render_generate_button(
        &mut self,
        rui: &mut crate::theme::list::RowUi,
        password_name: &str,
        query: &str,
    ) -> Result<(), Box<dyn Error>> {
        let button_title = &format!("Generate pass for \"{}\"", password_name);
        if rui.primary_action(button_title).activated {
            if self.is_existing_password(password_name)? {
                self.add_message(query.to_owned(), "Please remove the password first.".into());
                return Ok(());
            }
            let mut command =
                self.create_command(&self.config_command_generate_password, password_name);
            let mut copy = self.create_command(&self.config_command_copy_password, password_name);
            self.run_job(
                rui.ui.ctx(),
                query,
                ADDED_MESSAGE,
                Box::new(move || {
                    check_output(&command.output()?)?;
                    copy_first_line(&mut copy).map(drop)
                }),
            );
        }
        Ok(())
    }

    fn render_delete_button(
        &mut self,
        rui: &mut crate::theme::list::RowUi,
        password_name: &str,
        query: &str,
    ) -> Result<(), Box<dyn Error>> {
        if rui.primary_action("delete").activated {
            let mut command =
                self.create_command(&self.config_command_delete_password, password_name);
            self.run_job(
                rui.ui.ctx(),
                query,
                "Password is deleted successfully!",
                Box::new(move || check_output(&command.output()?)),
            );
        }
        Ok(())
    }

    fn render_manual_add_button(
        &mut self,
        rui: &mut crate::theme::list::RowUi,
        password_name: &str,
        password: &str,
        query: &str,
    ) -> Result<(), Box<dyn Error>> {
        let button_title = &format!(
            "Add entry named \"{}\" with password: \"{}\"",
            password_name, password
        );
        if rui.primary_action(button_title).activated {
            if self.is_existing_password(password_name)? {
                self.add_message(query.to_owned(), "Please remove the password first.".into());
                return Ok(());
            }
            let mut command =
                self.create_command(&self.config_command_manual_add_password, password_name);
            let mut copy = self.create_command(&self.config_command_copy_password, password_name);
            let password = password.to_owned();
            self.run_job(
                rui.ui.ctx(),
                query,
                ADDED_MESSAGE,
                Box::new(move || {
                    run_with_stdin(&mut command, &password)?;
                    copy_first_line(&mut copy).map(drop)
                }),
            );
        }
        Ok(())
    }

    fn add_message(&self, query: String, message: String) {
        *lock(&self.message) = Some(MessageState { message, query })
    }

    fn render_message(&mut self, ui: &mut egui::Ui, query: &str) {
        let mut message = lock(&self.message);
        if message.as_ref().is_some_and(|message| message.query != query) {
            *message = None;
        }

        if let Some(message) = message.as_ref() {
            ui.label(&message.message);
            ui.label("");
        }
    }
}

impl Plugin for Pass {
    fn search(&mut self, ui: &mut egui::Ui, ctx: &mut PluginContext<'_>) {
        if !ctx.query.starts_with(&self.config_prefix) {
            return;
        }

        self.render_message(ui, ctx.query);

        let keyword = ctx
            .query
            .strip_prefix(&self.config_prefix)
            .unwrap_or_default()
            .trim()
            .to_owned();

        if keyword == "add" || keyword.starts_with("add ") {
            let segments: Vec<&str> = keyword.split(' ').collect();
            ui.add(list::List::new().with_builder(|list_ui| {
                list_ui.passive_row(|ui| {
                    ui.label(" ");
                    ui.label("Examples:");
                    ui.label("add email");
                    ui.label("add email 1234");
                    ui.label(" ");
                });
                if segments.len() < 3 {
                    list_ui.row(|rui| {
                        ctx.verify_result(self.render_generate_button(
                            rui,
                            segments.get(1).unwrap_or(&""),
                            ctx.query,
                        ));
                    });
                }
                list_ui.row(|rui| {
                    ctx.verify_result(self.render_manual_add_button(
                        rui,
                        segments.get(1).unwrap_or(&""),
                        segments.get(2).unwrap_or(&""),
                        ctx.query,
                    ));
                });
            }));
            return ctx.break_flow();
        }

        let is_delete = keyword == "delete" || keyword.starts_with("delete ");
        let is_otp = keyword == "otp" || keyword.starts_with("otp ");
        let password_name = if is_delete {
            keyword
                .trim_start_matches("delete")
                .trim_start_matches(' ')
                .to_string()
        } else if is_otp {
            keyword
                .trim_start_matches("otp")
                .trim_start_matches(' ')
                .to_string()
        } else {
            keyword
        };

        match self.list_passwords(&password_name) {
            Ok(passwords) => {
                ui.add(
                    list::List::new()
                        .with_limit(self.config_list_length)
                        .with_builder(|list_ui| {
                            if is_delete {
                                list_ui.passive_row(|ui| {
                                    ui.label(" ");
                                    ui.label("Examples:");
                                    ui.label("delete email");
                                    ui.label(" ");
                                });
                            }
                            if is_otp {
                                list_ui.passive_row(|ui| {
                                    ui.label(" ");
                                    ui.label("Examples:");
                                    ui.label("otp github");
                                    ui.label(" ");
                                });
                            }
                            for pw in passwords {
                                list_ui.row(|rui| {
                                    rui.label(&pw);
                                    if is_delete {
                                        ctx.verify_result(
                                            self.render_delete_button(rui, &pw, ctx.query),
                                        );
                                    } else {
                                        let secret = if is_otp {
                                            Secret::Otp
                                        } else {
                                            Secret::Password
                                        };
                                        self.render_type_button(
                                            rui,
                                            ctx.gl_window,
                                            secret,
                                            &pw,
                                            ctx.query,
                                        );
                                        rui.label("/");
                                        self.render_copy_button(
                                            rui,
                                            ctx.gl_window,
                                            secret,
                                            &pw,
                                            ctx.query,
                                        );
                                    }
                                });
                            }
                        }),
                );
            }
            Err(err) => {
                ui.label(err.to_string());
            }
        }
        ctx.break_flow()
    }

    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        builder.group("pass_plugin", |builder| {
            migrate_config(builder);
            self.config_prefix = builder.get_or_create("prefix", DEFAULT_PREFIX.into())?;
            self.config_list_length =
                builder.get_or_create("config_list_length", DEFAULT_LIST_LENGTH)?;
            self.config_command_list_passwords = builder.get_or_create(
                "command_list_password",
                DEFAULT_LIST_PASSWORDS_COMMAND.trim_start().into(),
            )?;
            self.config_command_copy_password = builder.get_or_create(
                "command_copy_password",
                DEFAULT_COPY_PASSWORD_COMMAND.into(),
            )?;
            self.config_command_show_password = builder.get_or_create(
                "command_show_password",
                DEFAULT_SHOW_PASSWORD_COMMAND.into(),
            )?;
            self.config_command_copy_otp =
                builder.get_or_create("command_copy_otp", DEFAULT_COPY_OTP_COMMAND.into())?;
            self.config_command_show_otp =
                builder.get_or_create("command_show_otp", DEFAULT_SHOW_OTP_COMMAND.into())?;
            self.config_command_generate_password = builder.get_or_create(
                "command_generate_password",
                DEFAULT_GENERATE_PASSWORD_COMMAND.trim_start().into(),
            )?;
            self.config_command_manual_add_password = builder.get_or_create(
                "command_manual_add_password_from_stdin",
                DEFAULT_MANUAL_ADD_PASSWORD_COMMAND.trim_start().into(),
            )?;
            self.config_command_delete_password = builder.get_or_create(
                "command_delete_password",
                DEFAULT_DELETE_PASSWORD_COMMAND.trim_start().into(),
            )?;
            Ok(())
        })?;

        Ok(builder)
    }
}

/// Returns the first line printed by the copy command, which is its status message.
fn copy_first_line(copy: &mut Command) -> Result<Option<String>, Box<dyn Error>> {
    let mut child = copy
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let first_line = match child.stdout.take() {
        Some(stdout) => BufReader::new(stdout).lines().next().transpose()?,
        None => None,
    };
    let Some(message) = first_line else {
        // nothing was printed, so it's probably failed
        check_output(&child.wait_with_output()?)?;
        return Ok(None);
    };

    // Not `wait_with_output`: the clipboard tool stays in the background
    // holding stderr open, so reading it to the end would block until then.
    child.wait()?;
    Ok(Some(message))
}

/// A desktop without a notification service must not lose the message,
/// so it's also logged. Only status and error messages come here, never secrets.
fn notify(message: &str) {
    eprintln!("pass plugin: {message}");
    if let Err(error) = Command::new("notify-send")
        .arg(message)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        eprintln!("pass plugin: failed to run notify-send: {error}");
    }
}

/// Types the first line printed by `show`, like `pass show -c` copies only the first line.
/// The typing tool depends on the display server, so the config doesn't have to.
fn type_first_line(show: &mut Command, is_wayland: bool) -> Result<(), Box<dyn Error>> {
    let output = show.output()?;
    check_output(&output)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let secret = stdout.lines().next().unwrap_or_default();

    let (program, args): (&str, &[&str]) = if is_wayland {
        ("wtype", &["-"])
    } else {
        ("xdotool", &["type", "--clearmodifiers", "--file", "-"])
    };
    thread::sleep(TYPE_PASSWORD_DELAY);
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| PassError(format!("Failed to run {program}: {e}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(secret.as_bytes())?;
    }
    check_output(&child.wait_with_output()?)
}

/// The name is passed as an environment variable, so it can't inject shell code.
fn create_command(command: &str, name: &str) -> Command {
    let mut process = Command::new("bash");
    process.arg("-c").arg(command).env("PASSWORD_NAME", name);
    process
}

fn run_with_stdin(command: &mut Command, input: &str) -> Result<(), Box<dyn Error>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes())?;
    }
    check_output(&child.wait_with_output()?)
}

/// A panicked background job must not take the message, and the plugin, with it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Updates a config written by an older version, which is saved afterwards.
fn migrate_config(builder: &mut ConfigBuilder) {
    // The name used to be pasted into the commands as `{name}`, which could inject shell code
    for key in [
        "command_copy_password",
        "command_generate_password",
        "command_manual_add_password_from_stdin",
        "command_delete_password",
    ] {
        if let Some(command) = builder.get::<String>(key) {
            let migrated = migrate_name_placeholder(&command);
            if migrated != command {
                builder.set(key, migrated);
            }
        }
    }

    // Typing is built in now, and reads the secret with `command_show_password`
    if let Some(command) = builder.remove::<String>("command_type_password") {
        if !is_old_default_type_command(&command) {
            // a customized command is kept, so it isn't lost
            builder.set(
                "deprecated_command_type_password",
                migrate_name_placeholder(&command),
            );
            eprintln!(
                "pass plugin: command_type_password isn't used anymore, it's kept as \
                 deprecated_command_type_password. Typing uses command_show_password."
            );
        }
    }
}

fn migrate_name_placeholder(command: &str) -> String {
    command
        .replace("'{name}'", "{name}")
        .replace("\"{name}\"", "{name}")
        .replace("{name}", r#""$PASSWORD_NAME""#)
}

fn is_old_default_type_command(command: &str) -> bool {
    let normalize = |command: &str| command.split_whitespace().collect::<Vec<_>>().join(" ");
    normalize(command) == normalize(LEGACY_DEFAULT_TYPE_PASSWORD_COMMAND)
}

/// The names containing `keyword`, ignoring case, in natural order (`email9` before `email10`).
fn filter_and_sort(names: &str, keyword: &str) -> Vec<String> {
    let keyword = keyword.to_lowercase();
    let mut names: Vec<String> = names
        .lines()
        .filter(|name| name.to_lowercase().contains(&keyword))
        .map(ToString::to_string)
        .collect();
    names.sort_by(|a, b| natural_cmp(a, b));
    names
}

/// Compares numbers by value and the rest case-insensitively, falling back to plain order on ties.
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a_chars, mut b_chars) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a_chars.peek().copied(), b_chars.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let x = take_number(&mut a_chars);
                let y = take_number(&mut b_chars);
                // compare by length first, so numbers of any size work without parsing
                let ordering = x
                    .trim_start_matches('0')
                    .len()
                    .cmp(&y.trim_start_matches('0').len())
                    .then_with(|| x.trim_start_matches('0').cmp(y.trim_start_matches('0')));
                if ordering != Ordering::Equal {
                    return ordering;
                }
            }
            (Some(x), Some(y)) => {
                let ordering = x.to_lowercase().cmp(y.to_lowercase());
                if ordering != Ordering::Equal {
                    return ordering;
                }
                a_chars.next();
                b_chars.next();
            }
        }
    }
}

fn take_number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut number = String::new();
    while let Some(digit) = chars.next_if(char::is_ascii_digit) {
        number.push(digit);
    }
    number
}

fn check_output(output: &Output) -> Result<(), Box<dyn Error>> {
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = if stderr.trim().is_empty() {
        format!("Command failed with {}", output.status)
    } else {
        stderr.trim().to_string()
    };
    Err(Box::new(PassError(message)))
}

#[derive(Debug)]
struct PassError(String);

impl Display for PassError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for PassError {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn bash(script: &str) -> Command {
        let mut command = Command::new("bash");
        command.arg("-c").arg(script);
        command
    }

    #[test]
    fn copy_returns_the_status_message() {
        let message = copy_first_line(&mut bash("echo Copied; echo ignored")).unwrap();
        assert_eq!(message.as_deref(), Some("Copied"));
    }

    #[test]
    fn copy_reports_stderr_when_it_fails() {
        let error = copy_first_line(&mut bash("echo 'decryption failed' >&2; exit 2")).unwrap_err();
        assert_eq!(error.to_string(), "decryption failed");
    }

    #[test]
    fn copy_succeeds_silently_without_output() {
        assert!(copy_first_line(&mut bash("exit 0")).unwrap().is_none());
    }

    #[test]
    fn copy_does_not_wait_for_a_background_process_holding_stderr() {
        let started = Instant::now();
        let message = copy_first_line(&mut bash("sleep 5 & echo Copied")).unwrap();
        assert_eq!(message.as_deref(), Some("Copied"));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    fn run_name_command(command: &str, name: &str) -> String {
        let output = create_command(&format!("printf '%s\\n' {command}"), name)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn name_cannot_inject_shell_code() {
        let name = "x;echo injected";
        assert_eq!(run_name_command(r#""$PASSWORD_NAME""#, name), "x;echo injected\n");
        let migrated = migrate_name_placeholder("{name}");
        assert_eq!(run_name_command(&migrated, name), "x;echo injected\n");
    }

    #[test]
    fn quoted_name_placeholders_are_migrated() {
        let name = "my mail";
        for old in ["{name}", "'{name}'", "\"{name}\""] {
            let migrated = migrate_name_placeholder(old);
            assert_eq!(migrated, r#""$PASSWORD_NAME""#);
            assert_eq!(run_name_command(&migrated, name), "my mail\n");
        }
    }

    #[test]
    fn old_config_is_migrated() {
        let mut builder = ConfigBuilder::default();
        builder.set("command_copy_password", "pass show -c {name}".to_string());
        builder.set("command_list_password", "ls {name}".to_string());
        // as an old version saved it to the config file
        builder.set(
            "command_type_password",
            "pass show {name} \\\n| { IFS= read -r pass; printf %s \"$pass\"; } \\\n| xdotool type --clearmodifiers --file -\n".to_string(),
        );

        migrate_config(&mut builder);

        assert_eq!(
            builder.get::<String>("command_copy_password").as_deref(),
            Some(r#"pass show -c "$PASSWORD_NAME""#)
        );
        // it doesn't get a name, so it's left alone
        assert_eq!(builder.get::<String>("command_list_password").as_deref(), Some("ls {name}"));
        assert_eq!(builder.get::<String>("command_type_password"), None);
        assert_eq!(builder.get::<String>("deprecated_command_type_password"), None);
    }

    #[test]
    fn a_customized_type_command_is_kept() {
        let mut builder = ConfigBuilder::default();
        builder.set("command_type_password", "pass show {name} | ydotool type --file -".to_string());

        migrate_config(&mut builder);

        assert_eq!(builder.get::<String>("command_type_password"), None);
        assert_eq!(
            builder.get::<String>("deprecated_command_type_password").as_deref(),
            Some(r#"pass show "$PASSWORD_NAME" | ydotool type --file -"#)
        );
    }

    #[test]
    fn names_are_in_natural_order() {
        let names = "email11\nemail10\nemail9\nEmail2\nbank\nemail1";
        assert_eq!(
            filter_and_sort(names, ""),
            ["bank", "email1", "Email2", "email9", "email10", "email11"]
        );
    }

    #[test]
    fn search_ignores_case() {
        let names = "GitHub\nwork/github-token\ngitlab";
        assert_eq!(filter_and_sort(names, "GITHUB"), ["GitHub", "work/github-token"]);
    }

    #[test]
    fn long_numbers_are_compared_without_overflow() {
        let names = "x99999999999999999999999\nx100000000000000000000000\nx007";
        assert_eq!(
            filter_and_sort(names, "x"),
            ["x007", "x99999999999999999999999", "x100000000000000000000000"]
        );
    }
}
