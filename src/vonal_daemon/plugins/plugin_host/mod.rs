//! Runs plugins written in any language as child processes.
//! They talk with vonal in JSON lines over stdin and stdout, see `docs/plugin-protocol.md`.

use std::{
    fs,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use egui::{Color32, RichText, Ui};
use serde_json::{Map as JsonMap, Value as JsonValue};
use toml::{map::Map as TomlMap, Value as TomlValue};

use self::{
    process::{lock, Host, ScriptProcess, Spec, Status},
    protocol::{Action, FromScript, Row, RowStyle},
};
use super::{Plugin, PluginContext};
use crate::{
    common,
    config::{get_config_file_path, ConfigBuilder, ConfigError},
    theme::list::{List, ListState},
    utils::{clipboard::copy_to_clipboard, daemon::send_commands},
};

mod process;
mod protocol;

const GROUP: &str = "plugin_host";
const DEFAULT_DIRECTORY: &str = "~/.config/vonal/plugins";
const DEFAULT_LIST_LENGTH: usize = 10;
/// "Loading..." is shown only when a script is slower than this, so it doesn't flicker
const LOADING_DELAY: Duration = Duration::from_millis(250);
/// A script that ran this long before it crashed is restarted without waiting
const STABLE_RUN: Duration = Duration::from_secs(30);
const MAX_RESTART_DELAY: Duration = Duration::from_secs(30);

const TEXT_COLOR: Color32 = Color32::from_gray(200);
const DIM_COLOR: Color32 = Color32::from_gray(120);
const ERROR_COLOR: Color32 = Color32::from_rgb(255, 110, 110);

/// Only one thread writes the config file at once
static CONFIG_LOCK: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub struct PluginHost {
    host: Arc<ScriptHost>,
    slots: Vec<Slot>,
    /// The script that showed its rows in the last frame
    claimed_by: Option<usize>,
    config_list_length: usize,
}

impl PluginHost {
    pub fn new() -> Self {
        Default::default()
    }

    /// Keeps the scripts that haven't changed running, and stops the removed ones
    fn update_slots(&mut self, specs: Vec<Spec>, settings: &TomlMap<String, TomlValue>) {
        let mut old_slots = std::mem::take(&mut self.slots);
        for spec in specs {
            let slot = match old_slots.iter().position(|slot| slot.spec == spec) {
                Some(index) => old_slots.remove(index),
                None => Slot::new(spec),
            };
            self.slots.push(slot);
        }
        self.claimed_by = None;

        for slot in &mut self.slots {
            let section = settings
                .get(&slot.spec.name)
                .and_then(TomlValue::as_table)
                .map(toml_to_json);
            slot.prefix = section
                .as_ref()
                .and_then(|section| section.get("prefix"))
                .and_then(JsonValue::as_str)
                .map(ToString::to_string);
            if let (Some(process), Some(section)) = (&slot.process, section) {
                process.send_config(section);
            }
        }
    }
}

impl Plugin for PluginHost {
    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        builder.group(GROUP, |builder| {
            let directory = builder.get_or_create("directory", DEFAULT_DIRECTORY.to_string())?;
            self.config_list_length = builder.get_or_create("list_length", DEFAULT_LIST_LENGTH)?;
            let plugins = builder.get_or_create("plugins", TomlValue::Array(Vec::new()))?;
            let disabled: Vec<String> = builder.get_or_create("disabled", Vec::new())?;
            let settings = builder
                .get::<TomlMap<String, TomlValue>>("settings")
                .unwrap_or_default();

            let specs = collect_specs(&plugins, &expand_home(&directory), &disabled).map_err(
                |message| ConfigError::BadEntryError {
                    name: GROUP,
                    message: Some(format!("plugin_host: {message}")),
                },
            )?;
            self.update_slots(specs, &settings);
            Ok(())
        })?;
        Ok(builder)
    }

    fn before_search(&mut self, ctx: &mut PluginContext<'_>) {
        self.host.set_egui_ctx(ctx.egui_ctx);
        // they are started on the first frame, so they know their prefix by the first query
        for slot in &mut self.slots {
            slot.ensure_started(&self.host);
        }
    }

    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) {
        self.host.set_egui_ctx(ui.ctx());
        let full_query = ctx.query.clone();

        for (index, slot) in self.slots.iter_mut().enumerate() {
            slot.ensure_started(&self.host);
            let Some(prefix) = slot.prefix() else {
                // it hasn't said hello yet
                continue;
            };
            let Some(query) = full_query.strip_prefix(prefix.as_str()) else {
                continue;
            };
            slot.restart_if_due(&full_query, &self.host);
            let Some(process) = &slot.process else {
                continue;
            };
            process.send_query(query, &full_query);
            if !slot.claims(!prefix.is_empty()) {
                continue;
            }

            if self.claimed_by != Some(index) {
                ListState::clear(ui.ctx());
                self.claimed_by = Some(index);
            }
            slot.render(ui, self.config_list_length);
            return ctx.break_flow();
        }
        self.claimed_by = None;
    }
}

/// A configured script, it's restarted when it crashes
struct Slot {
    spec: Spec,
    process: Option<ScriptProcess>,
    /// The prefix in the config file, it wins over the one in `hello`
    prefix: Option<String>,
    /// Crashes in a row, they make the restart wait longer
    failures: u32,
    is_failure_counted: bool,
}

impl Slot {
    fn new(spec: Spec) -> Self {
        Self {
            spec,
            process: None,
            prefix: None,
            failures: 0,
            is_failure_counted: false,
        }
    }

    fn ensure_started(&mut self, host: &Arc<ScriptHost>) {
        if self.process.is_none() {
            self.start(host);
        }
    }

    fn start(&mut self, host: &Arc<ScriptHost>) {
        let host: Arc<dyn Host> = host.clone();
        self.process = Some(ScriptProcess::spawn(self.spec.clone(), host));
        self.is_failure_counted = false;
    }

    fn prefix(&self) -> Option<String> {
        let process_prefix = || lock(&self.process.as_ref()?.state).prefix.clone();
        self.prefix.clone().or_else(process_prefix)
    }

    /// A crashed script is started again when the query changes, waiting longer after every crash
    fn restart_if_due(&mut self, full_query: &str, host: &Arc<ScriptHost>) {
        let Some(process) = &self.process else {
            return;
        };
        let (died_at, last_query) = {
            let state = lock(&process.state);
            let Status::Dead { at, .. } = state.status else {
                return;
            };
            (at, state.full_query.clone())
        };
        // e.g. it refused the protocol version, but it's still running
        process.stop();

        if !self.is_failure_counted {
            self.is_failure_counted = true;
            let ran_for = died_at.duration_since(process.started_at);
            self.failures = if ran_for >= STABLE_RUN {
                1
            } else {
                self.failures + 1
            };
        }
        if last_query != full_query && died_at.elapsed() >= restart_delay(self.failures) {
            eprintln!("plugin {}: restarting", self.spec.name);
            self.start(host);
        }
    }

    /// Whether the script takes the query, so the next plugins don't run
    fn claims(&self, has_prefix: bool) -> bool {
        let Some(process) = &self.process else {
            return false;
        };
        let state = lock(&process.state);
        if matches!(state.status, Status::Dead { .. }) {
            // a plugin without prefix would hide every other plugin with its error
            return has_prefix;
        }
        match &state.answer {
            // the answer to the current query decides
            Some(answer) if answer.id == state.query_id => answer.claim,
            // until the script answers, a prefix is enough, otherwise the last answer decides
            _ if has_prefix => true,
            Some(answer) => answer.claim,
            None => false,
        }
    }

    fn render(&self, ui: &mut Ui, list_length: usize) {
        let Some(process) = &self.process else {
            return;
        };
        let (status, message, answer, is_slow, stderr_tail) = {
            let state = lock(&process.state);
            let is_waiting = state.status == Status::Starting || state.is_waiting();
            let waited = state.query_sent_at.elapsed();
            if is_waiting && waited < LOADING_DELAY {
                ui.ctx().request_repaint_after(LOADING_DELAY - waited);
            }
            (
                state.status.clone(),
                state.message.clone(),
                state.answer.clone(),
                is_waiting && waited >= LOADING_DELAY,
                state.stderr_tail.clone(),
            )
        };

        if let Status::Dead { message, .. } = status {
            ui.colored_label(
                ERROR_COLOR,
                format!("The \"{}\" plugin has stopped. {message}", self.spec.name),
            );
            for line in stderr_tail {
                ui.colored_label(DIM_COLOR, line);
            }
            ui.colored_label(DIM_COLOR, "It's started again when the query changes.");
            return;
        }

        if let Some(message) = message {
            let color = if message.error {
                ERROR_COLOR
            } else {
                TEXT_COLOR
            };
            ui.colored_label(color, message.text);
        }
        if is_slow {
            ui.colored_label(DIM_COLOR, "Loading...");
        }

        let Some(answer) = answer else {
            return;
        };
        let mut activated: Option<(Option<String>, Action)> = None;
        ui.add(List::new().with_limit(list_length).with_builder(|list_ui| {
            for row in answer.rows.iter() {
                let Some((primary, secondary)) = row.actions.split_first() else {
                    list_ui.passive_row(|ui| render_text_row(ui, row));
                    continue;
                };
                list_ui.row(|row_ui| {
                    if row_ui.primary_action(&row.label).activated {
                        activated = Some((row.id.clone(), primary.clone()));
                    }
                    if let Some(description) = &row.description {
                        row_ui.ui.colored_label(DIM_COLOR, description);
                    }
                    for action in secondary {
                        if row_ui.secondary_action(&action.label).activated {
                            activated = Some((row.id.clone(), action.clone()));
                        }
                    }
                });
            }
        }));

        if let Some((row, action)) = activated {
            process.activate(row, &action);
        }
    }
}

fn render_text_row(ui: &mut Ui, row: &Row) {
    let text = RichText::new(&row.label);
    let text = match row.style {
        RowStyle::Normal => text.color(TEXT_COLOR),
        RowStyle::Header => text.color(Color32::WHITE).strong().size(16.),
        RowStyle::Dim => text.color(DIM_COLOR),
        RowStyle::Error => text.color(ERROR_COLOR),
    };
    if let Some(description) = &row.description {
        ui.horizontal(|ui| {
            ui.label(text);
            ui.colored_label(DIM_COLOR, description);
        });
    } else {
        ui.label(text);
    }
}

/// 1s, 2s, 4s ... up to `MAX_RESTART_DELAY`
fn restart_delay(failures: u32) -> Duration {
    let exponent = failures.saturating_sub(1).min(10);
    Duration::from_secs(1 << exponent).min(MAX_RESTART_DELAY)
}

/// What the scripts can ask from vonal
#[derive(Default)]
struct ScriptHost {
    egui_ctx: Mutex<Option<egui::Context>>,
}

impl ScriptHost {
    fn set_egui_ctx(&self, ctx: &egui::Context) {
        let mut egui_ctx = lock(&self.egui_ctx);
        if egui_ctx.is_none() {
            *egui_ctx = Some(ctx.clone());
        }
    }
}

impl Host for ScriptHost {
    fn settings(
        &self,
        name: &str,
        prefix: &str,
        defaults: &JsonMap<String, JsonValue>,
    ) -> JsonMap<String, JsonValue> {
        save_defaults(name, prefix, defaults)
    }

    fn run_command(&self, name: &str, command: FromScript) -> Result<(), String> {
        match command {
            FromScript::SetQuery { query } => {
                send_commands(vec![common::Command::SetQuery { query }])
            }
            FromScript::Show => send_commands(vec![common::Command::Show]),
            FromScript::Hide => send_commands(vec![common::Command::Hide]),
            FromScript::Toggle => send_commands(vec![common::Command::Toggle]),
            FromScript::Copy { text } => copy_to_clipboard(&text),
            FromScript::Run { command } => run_detached(&command)?,
            FromScript::Notify { summary, body } => {
                let mut arguments = vec!["notify-send".to_string(), "--".into(), summary];
                arguments.extend(body);
                run_detached(&arguments)?
            }
            command => {
                return Err(format!(
                    "plugin {name}: {command:?} isn't a command, it's ignored"
                ))
            }
        }
        Ok(())
    }

    fn repaint(&self) {
        if let Some(ctx) = lock(&self.egui_ctx).as_ref() {
            ctx.request_repaint();
        }
    }
}

/// Starts a program without a shell, so nothing in the arguments is run as code
fn run_detached(command: &[String]) -> Result<(), String> {
    let (program, args) = command.split_first().ok_or("The command to run is empty")?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        // it's not stopped with vonal or the plugin
        .process_group(0)
        .spawn()
        .map_err(|error| format!("Couldn't run {program}: {error}"))?;
    // waits for it, so it doesn't stay a zombie
    thread::spawn(move || child.wait());
    Ok(())
}

/// Writes the defaults the script declared to its section in the config file,
/// where they are missing, and returns the whole section.
fn save_defaults(
    name: &str,
    prefix: &str,
    defaults: &JsonMap<String, JsonValue>,
) -> JsonMap<String, JsonValue> {
    let mut fallback = defaults.clone();
    fallback.insert("prefix".into(), prefix.into());

    let _guard = lock(&CONFIG_LOCK);
    let Ok(mut builder) = ConfigBuilder::new() else {
        // it's being edited, the defaults are written next time
        return fallback;
    };
    let mut is_changed = false;
    let mut section = fallback.clone();
    let result = builder.group(GROUP, |builder| {
        builder.group("settings", |builder| {
            builder.group(name, |builder| {
                is_changed = add_missing_entries(builder, &fallback);
                section = toml_to_json(builder.entries());
                Ok(())
            })
        })
    });

    // an empty config file would lose the other defaults, they are written by vonal on start
    if result.is_ok() && is_changed && get_config_file_path().exists() {
        if let Err(error) = builder.save() {
            eprintln!("plugin {name}: couldn't save its defaults to the config: {error}");
        }
    }
    section
}

/// Returns whether anything was added
fn add_missing_entries(builder: &mut ConfigBuilder, entries: &JsonMap<String, JsonValue>) -> bool {
    let mut is_changed = false;
    for (key, value) in entries {
        if builder.get::<TomlValue>(key).is_some() {
            continue;
        }
        match TomlValue::try_from(value) {
            Ok(value) => {
                builder.set(key, value);
                is_changed = true;
            }
            Err(error) => eprintln!("The default of {key} can't be in the config: {error}"),
        }
    }
    is_changed
}

fn toml_to_json(table: &TomlMap<String, TomlValue>) -> JsonMap<String, JsonValue> {
    table
        .iter()
        .filter_map(|(key, value)| Some((key.clone(), serde_json::to_value(value).ok()?)))
        .collect()
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

/// The scripts in the config first, then the executables of the directory by name
fn collect_specs(
    plugins: &TomlValue,
    directory: &Path,
    disabled: &[String],
) -> Result<Vec<Spec>, String> {
    let mut specs = parse_plugins(plugins)?;
    for spec in discover(directory) {
        if specs.iter().any(|known| known.name == spec.name) {
            eprintln!(
                "plugin_host: {} is skipped, a plugin named \"{}\" is already configured",
                spec.command[0], spec.name
            );
            continue;
        }
        specs.push(spec);
    }
    specs.retain(|spec| !disabled.contains(&spec.name));
    Ok(specs)
}

/// e.g. `plugins = [{ name = "todo", command = ["python3", "/path/todo.py"] }]`
fn parse_plugins(plugins: &TomlValue) -> Result<Vec<Spec>, String> {
    let entries = plugins.as_array().ok_or("plugins has to be a list")?;
    let mut specs: Vec<Spec> = Vec::new();
    for entry in entries {
        let name = entry
            .get("name")
            .and_then(TomlValue::as_str)
            .filter(|name| !name.is_empty())
            .ok_or("every entry of plugins needs a name")?;
        let command = match entry.get("command") {
            Some(TomlValue::String(program)) => vec![program.clone()],
            Some(TomlValue::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(ToString::to_string))
                .collect::<Option<Vec<_>>>()
                .filter(|command| !command.is_empty())
                .ok_or(format!("the command of {name} has to be a list of strings"))?,
            _ => return Err(format!("{name} needs a command")),
        };
        if specs.iter().any(|spec| spec.name == name) {
            return Err(format!("{name} is in the plugins twice"));
        }
        specs.push(Spec {
            name: name.to_string(),
            command: vec![expand_home(&command[0]).to_string_lossy().into_owned()]
                .into_iter()
                .chain(command[1..].iter().cloned())
                .collect(),
        });
    }
    Ok(specs)
}

/// Every executable in the directory is a plugin, named after the file without its extension
fn discover(directory: &Path) -> Vec<Spec> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            let file_name = path.file_name().unwrap_or_default().to_string_lossy();
            !file_name.starts_with('.') && !file_name.ends_with('~')
        })
        // the metadata of a link is of its target
        .filter(|path| {
            fs::metadata(path)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
        .collect();
    paths.sort();

    let mut specs: Vec<Spec> = Vec::new();
    for path in paths {
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if specs.iter().any(|spec| spec.name == name) {
            eprintln!(
                "plugin_host: {} is skipped, another file is named \"{name}\" too",
                path.display()
            );
            continue;
        }
        specs.push(Spec {
            name,
            command: vec![path.to_string_lossy().into_owned()],
        });
    }
    specs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn toml(source: &str) -> TomlValue {
        source.parse::<TomlMap<String, TomlValue>>().unwrap()["plugins"].clone()
    }

    #[test]
    fn plugins_are_parsed() {
        let plugins = toml(
            r#"plugins = [
                { name = "a", command = ["python3", "/x/a.py", "--flag"] },
                { name = "b", command = "/x/b" },
            ]"#,
        );
        assert_eq!(
            parse_plugins(&plugins).unwrap(),
            vec![
                Spec {
                    name: "a".into(),
                    command: vec!["python3".into(), "/x/a.py".into(), "--flag".into()]
                },
                Spec {
                    name: "b".into(),
                    command: vec!["/x/b".into()]
                },
            ]
        );
    }

    #[test]
    fn bad_plugins_are_errors() {
        for source in [
            r#"plugins = [{ command = "x" }]"#,
            r#"plugins = [{ name = "a" }]"#,
            r#"plugins = [{ name = "a", command = [] }]"#,
            r#"plugins = [{ name = "a", command = [1] }]"#,
            r#"plugins = [{ name = "a", command = "x" }, { name = "a", command = "y" }]"#,
            r#"plugins = "x""#,
        ] {
            assert!(parse_plugins(&toml(source)).is_err(), "{source}");
        }
    }

    #[test]
    fn executables_are_discovered() {
        let directory = std::env::temp_dir().join(format!("vonal-discover-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let file = |name: &str, mode: u32| {
            let path = directory.join(name);
            fs::write(&path, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            path
        };
        file("b.py", 0o755);
        file("a.sh", 0o700);
        file("notes.txt", 0o644);
        file(".hidden", 0o755);
        file("a.sh~", 0o755);
        file("b.sh", 0o755);
        let target = file("explicit", 0o755);
        symlink(&target, directory.join("linked")).unwrap();

        let plugins = toml(r#"plugins = [{ name = "explicit", command = ["sh", "x"] }]"#);
        let specs = collect_specs(&plugins, &directory, &["linked".into()]).unwrap();
        let names: Vec<_> = specs.iter().map(|spec| spec.name.as_str()).collect();
        // explicit first, b.sh has the same name as b.py, explicit is configured already
        assert_eq!(names, ["explicit", "a", "b"]);
        assert_eq!(specs[0].command, ["sh", "x"]);
        assert_eq!(specs[1].command, [directory.join("a.sh").to_string_lossy()]);

        fs::remove_dir_all(&directory).unwrap();
        assert!(collect_specs(&plugins, &directory, &[]).is_ok());
    }

    #[test]
    fn restarts_wait_longer_after_every_crash() {
        assert_eq!(restart_delay(1), Duration::from_secs(1));
        assert_eq!(restart_delay(2), Duration::from_secs(2));
        assert_eq!(restart_delay(4), Duration::from_secs(8));
        assert_eq!(restart_delay(100), MAX_RESTART_DELAY);
    }

    #[test]
    fn missing_defaults_are_added() {
        let mut builder = ConfigBuilder::default();
        builder.set("kept", 5);
        let mut defaults = JsonMap::new();
        defaults.insert("kept".into(), 1.into());
        defaults.insert("new".into(), "x".into());
        defaults.insert("list".into(), serde_json::json!([1, 2]));
        defaults.insert("nothing".into(), JsonValue::Null);

        assert!(add_missing_entries(&mut builder, &defaults));
        assert_eq!(builder.get::<i64>("kept"), Some(5));
        assert_eq!(builder.get::<String>("new").as_deref(), Some("x"));
        assert_eq!(builder.get::<Vec<i64>>("list"), Some(vec![1, 2]));
        assert!(builder.get::<TomlValue>("nothing").is_none());
        assert!(!add_missing_entries(&mut builder, &defaults));

        let json = toml_to_json(builder.entries());
        assert_eq!(json.get("kept"), Some(&JsonValue::from(5)));
    }

    #[test]
    fn home_is_expanded() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(expand_home("~/x"), PathBuf::from(home).join("x"));
        assert_eq!(expand_home("/x"), PathBuf::from("/x"));
    }
}
