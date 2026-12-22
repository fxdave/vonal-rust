//! What vonal offers a plugin, besides its UI (see ui.rs).

use std::time::Duration;

use wasmtime::component::{Resource, ResourceTable};
use wasmtime::{StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use super::{
    bindings::vonal::plugin::{
        client,
        config::{self, Value},
        host::{self, ProcessOutput},
        query, types,
    },
    capabilities::Capabilities,
    process::{self, Process},
};
use crate::{common::PluginOutput, config::ConfigBuilder, plugins::PluginClient, utils::clipboard};

/// The most memory a plugin can have
const MEMORY_LIMIT: usize = 512 << 20;

/// What a call asked for, it's done after the call
#[derive(Default)]
pub struct Effects {
    pub query_changed: bool,
    pub break_flow: bool,
    pub placeholder: Option<String>,
    pub mask: bool,
    pub cursor_to_end: bool,
    pub error: Option<String>,
    pub hide_window: bool,
    pub show_window: bool,
}

pub struct HostState {
    wasi: WasiCtx,
    pub table: ResourceTable,
    pub limits: StoreLimits,
    pub name: String,
    capabilities: Capabilities,
    /// For repaints from other threads, known after the first frame
    pub egui: Option<egui::Context>,
    /// The plugin's section of the config, while it's configured
    pub config: Option<ConfigBuilder>,
    /// The search bar's text
    pub query: String,
    pub effects: Effects,
    pub modal: bool,
    /// The `vonalc` which waits for the plugin
    pub client: Option<PluginClient>,
    /// The pixels of its images, see ui::MAX_IMAGE_PIXELS
    pub image_pixels: usize,
}

impl HostState {
    pub fn new(name: &str, capabilities: Capabilities, wasi: WasiCtx) -> Self {
        Self {
            wasi,
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build(),
            name: name.to_string(),
            capabilities,
            egui: None,
            config: None,
            query: String::new(),
            effects: Effects::default(),
            modal: false,
            client: None,
            image_pixels: 0,
        }
    }
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl types::Host for HostState {}

impl config::Host for HostState {
    fn get_or_create(&mut self, key: String, default: Value) -> wasmtime::Result<Result<Value, String>> {
        let Some(builder) = self.config.as_mut() else {
            return Ok(Err("the config can only be read in configure".into()));
        };
        let Some(existing) = builder.get::<toml::Value>(&key) else {
            match to_toml(&default) {
                Ok(value) => builder.set(&key, value),
                Err(error) => return Ok(Err(error)),
            }
            return Ok(Ok(default));
        };
        Ok(typed_like(&existing, &default).ok_or_else(|| {
            format!(
                "Wrong config file entry at {}.{key}: it should be {}.",
                self.name,
                type_name(&default)
            )
        }))
    }

    fn get(&mut self, key: String) -> wasmtime::Result<Option<Value>> {
        let value = self.config.as_ref().and_then(|builder| builder.get::<toml::Value>(&key));
        Ok(value.map(|value| from_toml(&value)))
    }
}

impl query::Host for HostState {
    fn get(&mut self) -> wasmtime::Result<String> {
        Ok(self.query.clone())
    }

    fn set(&mut self, text: String) -> wasmtime::Result<()> {
        self.query = text;
        self.effects.query_changed = true;
        Ok(())
    }

    fn break_flow(&mut self) -> wasmtime::Result<()> {
        self.effects.break_flow = true;
        Ok(())
    }

    fn set_placeholder(&mut self, text: String) -> wasmtime::Result<()> {
        self.effects.placeholder = Some(text);
        Ok(())
    }

    fn mask(&mut self) -> wasmtime::Result<()> {
        self.effects.mask = true;
        Ok(())
    }

    fn move_cursor_to_end(&mut self) -> wasmtime::Result<()> {
        self.effects.cursor_to_end = true;
        Ok(())
    }

    fn set_error(&mut self, message: String) -> wasmtime::Result<()> {
        self.effects.error = Some(message);
        self.effects.break_flow = true;
        Ok(())
    }
}

impl host::Host for HostState {
    fn copy(&mut self, text: String) -> wasmtime::Result<()> {
        // in the background: the copying program takes a while to start,
        // which isn't the plugin's time for its frame
        std::thread::spawn(move || clipboard::copy_to_clipboard(&text));
        Ok(())
    }

    fn open_url(&mut self, url: String) -> wasmtime::Result<Result<(), String>> {
        // only web pages and mail: a file:// URL or another scheme could
        // run a program, which plugins can't without the user
        let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
        if !matches!(scheme.as_deref(), Some("http" | "https" | "mailto")) {
            return Ok(Err(format!("only http, https and mailto URLs can be opened: {url}")));
        }
        Ok(process::spawn("xdg-open", &[url])
            .map_err(|error| format!("couldn't run xdg-open: {error}")))
    }

    fn hide_window(&mut self) -> wasmtime::Result<()> {
        self.effects.hide_window = true;
        Ok(())
    }

    fn show_window(&mut self) -> wasmtime::Result<()> {
        self.effects.show_window = true;
        Ok(())
    }

    fn set_modal(&mut self, modal: bool) -> wasmtime::Result<()> {
        self.modal = modal;
        Ok(())
    }

    fn repaint_after(&mut self, milliseconds: u32) -> wasmtime::Result<()> {
        if let Some(egui) = &self.egui {
            egui.request_repaint_after(Duration::from_millis(milliseconds.into()));
        }
        Ok(())
    }

    fn spawn(&mut self, program: String, args: Vec<String>) -> wasmtime::Result<Result<(), String>> {
        if let Err(error) = self.capabilities.may_run(&self.name, &program) {
            return Ok(Err(error));
        }
        Ok(process::spawn(&program, &args).map_err(|error| format!("couldn't run {program}: {error}")))
    }

    fn run(
        &mut self,
        program: String,
        args: Vec<String>,
        stdin: Option<String>,
    ) -> wasmtime::Result<Result<Resource<Process>, String>> {
        if let Err(error) = self.capabilities.may_run(&self.name, &program) {
            return Ok(Err(error));
        }
        let egui = self.egui.clone();
        let done = move || {
            if let Some(egui) = egui {
                egui.request_repaint();
            }
        };
        match Process::start(&program, &args, stdin, done) {
            Ok(process) => Ok(Ok(self.table.push(process)?)),
            Err(error) => Ok(Err(format!("couldn't run {program}: {error}"))),
        }
    }
}

impl host::HostProcess for HostState {
    fn poll(&mut self, process: Resource<Process>) -> wasmtime::Result<Option<ProcessOutput>> {
        let finished = self.table.get(&process)?.poll();
        Ok(finished.map(|finished| ProcessOutput {
            status: finished.status,
            stdout: finished.stdout,
            stderr: finished.stderr,
        }))
    }

    fn kill(&mut self, process: Resource<Process>) -> wasmtime::Result<()> {
        self.table.get(&process)?.kill();
        Ok(())
    }

    fn drop(&mut self, process: Resource<Process>) -> wasmtime::Result<()> {
        // stopped by its Drop
        self.table.delete(process)?;
        Ok(())
    }
}

impl client::Host for HostState {
    fn waiting(&mut self) -> wasmtime::Result<bool> {
        Ok(self.client.as_ref().is_some_and(|client| !client.is_gone()))
    }

    fn reply(&mut self, output: client::Output) -> wasmtime::Result<()> {
        if let Some(client) = self.client.take() {
            client.reply(PluginOutput {
                stdout: output.stdout,
                stderr: output.stderr,
                exit_code: output.exit_code,
            });
        }
        Ok(())
    }

    fn ask_for_stdin(&mut self) -> wasmtime::Result<()> {
        if let Some(client) = self.client.take() {
            client.ask_for_stdin();
        }
        Ok(())
    }
}

/// The default of a setting as it's written into the config file
fn to_toml(value: &Value) -> Result<toml::Value, String> {
    Ok(match value {
        Value::Boolean(value) => toml::Value::Boolean(*value),
        Value::Integer(value) => toml::Value::Integer(*value),
        Value::Float(value) => toml::Value::Float(*value),
        Value::Text(value) => toml::Value::String(value.clone()),
        Value::Texts(values) => {
            toml::Value::Array(values.iter().cloned().map(toml::Value::String).collect())
        }
        Value::Toml(text) => {
            let table: toml::Table = format!("value = {text}")
                .parse()
                .map_err(|error| format!("the default isn't a TOML value: {text}: {error}"))?;
            table
                .get("value")
                .cloned()
                .ok_or_else(|| format!("the default isn't a TOML value: {text}"))?
        }
    })
}

/// A setting as it is
fn from_toml(value: &toml::Value) -> Value {
    match value {
        toml::Value::Boolean(value) => Value::Boolean(*value),
        toml::Value::Integer(value) => Value::Integer(*value),
        toml::Value::Float(value) => Value::Float(*value),
        toml::Value::String(value) => Value::Text(value.clone()),
        toml::Value::Array(values) if values.iter().all(toml::Value::is_str) => Value::Texts(
            values
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect(),
        ),
        other => Value::Toml(other.to_string()),
    }
}

/// A setting with the type of its default, if it has that type
fn typed_like(value: &toml::Value, default: &Value) -> Option<Value> {
    let converted = from_toml(value);
    match (default, converted) {
        (Value::Boolean(_), value @ Value::Boolean(_)) => Some(value),
        (Value::Integer(_), value @ Value::Integer(_)) => Some(value),
        (Value::Float(_), value @ Value::Float(_)) => Some(value),
        (Value::Float(_), Value::Integer(value)) => Some(Value::Float(value as f64)),
        (Value::Text(_), value @ Value::Text(_)) => Some(value),
        (Value::Texts(_), value @ Value::Texts(_)) => Some(value),
        // an empty list is a list of texts too
        (Value::Toml(_), _) => Some(Value::Toml(value.to_string())),
        _ => None,
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Boolean(_) => "true or false",
        Value::Integer(_) => "an integer",
        Value::Float(_) => "a number",
        Value::Text(_) => "a string",
        Value::Texts(_) => "a list of strings",
        Value::Toml(_) => "a TOML value",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::plugin_host::bindings::vonal::plugin::config::Host as _;

    fn state_with_config(toml: &str) -> HostState {
        let mut state = HostState::new("todo", Capabilities::default(), WasiCtx::builder().build());
        let table: toml::Table = toml.parse().unwrap();
        let mut builder = ConfigBuilder::default();
        for (key, value) in table {
            builder.set(&key, value);
        }
        state.config = Some(builder);
        state
    }

    #[test]
    fn missing_settings_are_created() {
        let mut state = state_with_config("");
        let value = state.get_or_create("prefix".into(), Value::Text("todo ".into()));
        assert_eq!(value.unwrap(), Ok(Value::Text("todo ".into())));
        let value = state.get_or_create("sizes".into(), Value::Toml("[1, 2]".into()));
        assert_eq!(value.unwrap(), Ok(Value::Toml("[1, 2]".into())));
        let config = state.config.unwrap();
        assert_eq!(config.get::<String>("prefix"), Some("todo ".into()));
        assert_eq!(config.get::<Vec<i64>>("sizes"), Some(vec![1, 2]));
    }

    #[test]
    fn settings_are_read_with_their_type() {
        let mut state = state_with_config(
            "prefix = \"t \"\nlimit = 3\nscale = 2\nnames = []\nwrong = 1\nlist = [1]",
        );
        let mut get = |key: &str, default: Value| state.get_or_create(key.into(), default).unwrap();
        assert_eq!(get("prefix", Value::Text("todo".into())), Ok(Value::Text("t ".into())));
        assert_eq!(get("limit", Value::Integer(9)), Ok(Value::Integer(3)));
        // an integer is a number
        assert_eq!(get("scale", Value::Float(1.5)), Ok(Value::Float(2.0)));
        assert_eq!(get("names", Value::Texts(vec!["a".into()])), Ok(Value::Texts(vec![])));
        assert_eq!(
            get("wrong", Value::Text("x".into())),
            Err("Wrong config file entry at todo.wrong: it should be a string.".into())
        );
        assert_eq!(get("list", Value::Toml("[]".into())), Ok(Value::Toml("[1]".into())));
        assert_eq!(state.get("limit".into()).unwrap(), Some(Value::Integer(3)));
        assert_eq!(state.get("nothing".into()).unwrap(), None);
    }

    #[test]
    fn only_in_configure() {
        let mut state = state_with_config("");
        state.config = None;
        assert!(state
            .get_or_create("a".into(), Value::Boolean(true))
            .unwrap()
            .is_err());
    }

    #[test]
    fn only_web_urls_are_opened() {
        use super::host::Host as _;
        let mut state = state_with_config("");
        let error = state.open_url("file:///etc/passwd".into()).unwrap().unwrap_err();
        assert!(error.contains("only http"), "{error}");
        assert!(state.open_url("javascript:alert(1)".into()).unwrap().is_err());
        assert!(state.open_url("no scheme".into()).unwrap().is_err());
    }

    #[test]
    fn programs_need_the_users_permission() {
        use super::host::Host as _;
        let mut state = state_with_config("");
        let error = state.spawn("true".into(), vec![]).unwrap().unwrap_err();
        assert!(error.contains("[plugin_host.todo]"), "{error}");
        assert!(state.run("true".into(), vec![], None).unwrap().is_err());
    }
}
