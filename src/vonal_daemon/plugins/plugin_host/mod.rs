//! Plugins as WebAssembly components: `<config dir>/vonal/plugins/<name>.wasm`
//! runs when `<name>` is in the `plugins` of the config. They implement
//! wit/vonal.wit, in any language which can be built into a component, and
//! run in a sandbox. See docs/plugins.md.

use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use egui::{Color32, RichText, Ui};
use wasmtime::{component::Component, Store, Trap};

use super::{CommandContext, Plugin, PluginClient, PluginContext};
use crate::{
    common::{PluginOutput, BUILT_IN_COMMANDS},
    config::{ConfigBuilder, ConfigError},
};

mod capabilities;
mod engine;
mod host;
mod output;
mod process;
mod ui;

use capabilities::Capabilities;
use host::HostState;
use output::GuestOutput;
use ui::Frame;

pub(crate) mod bindings {
    wasmtime::component::bindgen!({
        path: "wit",
        world: "vonal-completing-plugin",
        imports: { default: trappable },
        additional_derives: [PartialEq],
        with: {
            "vonal:plugin/ui.image": super::ui::Image,
            "vonal:plugin/host.process": super::process::Process,
        },
    });
}
use bindings::exports::vonal::plugin::{command, completion, plugin};

/// How long a call can take before the plugin is stopped
const LOAD_LIMIT: Duration = Duration::from_secs(10);
const CONFIGURE_LIMIT: Duration = Duration::from_secs(5);
const FRAME_LIMIT: Duration = Duration::from_millis(250);
const COMMAND_LIMIT: Duration = Duration::from_secs(1);

/// The interface every plugin exports
const PLUGIN_INTERFACE: &str = "vonal:plugin/plugin@0.1.0";

/// Names which are settings of vonal, a plugin's section would be among them
const RESERVED_NAMES: [&str; 5] = [
    "plugins",
    "plugin_host",
    "window",
    "placeholder",
    "show_mode_indicator",
];

/// The directories with plugins, the first one with a plugin wins:
/// `$XDG_CONFIG_HOME` (or `~/.config`), then `$XDG_CONFIG_DIRS` (or `/etc/xdg`),
/// each with `vonal/plugins`
pub fn plugin_dirs() -> Vec<PathBuf> {
    plugin_dirs_from(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        std::env::var_os("XDG_CONFIG_DIRS"),
    )
}

fn plugin_dirs_from(
    config_home: Option<OsString>,
    home: Option<OsString>,
    config_dirs: Option<OsString>,
) -> Vec<PathBuf> {
    // relative paths are invalid, the spec says to ignore them
    let absolute = |path: PathBuf| path.is_absolute().then_some(path);
    let config_home = config_home
        .map(PathBuf::from)
        .and_then(absolute)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".config")));
    let config_dirs: Vec<PathBuf> = config_dirs
        .as_ref()
        .and_then(|dirs| dirs.to_str())
        .map(|dirs| {
            dirs.split(':')
                .map(PathBuf::from)
                .filter_map(absolute)
                .collect::<Vec<_>>()
        })
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| vec![PathBuf::from("/etc/xdg")]);
    config_home
        .into_iter()
        .chain(config_dirs)
        .map(|dir| dir.join("vonal").join("plugins"))
        .collect()
}

/// Where the plugins have their data directories: `$XDG_DATA_HOME/vonal/plugins`
fn data_home() -> PathBuf {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
            PathBuf::from(home).join(".local").join("share")
        });
    data_home.join("vonal").join("plugins")
}

/// Whether `name` can be a plugin's: it's its file name and its config
/// section's name
fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !RESERVED_NAMES.contains(&name)
}

/// The file of the plugin `name`
fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    if !is_valid_name(name) {
        return None;
    }
    dirs.iter()
        .map(|dir| dir.join(format!("{name}.wasm")))
        .find(|path| path.is_file())
}

/// The names of the plugins in `dirs`
fn names_in(dirs: &[PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = dirs
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "wasm" {
                return None;
            }
            Some(path.file_stem()?.to_str()?.to_string())
        })
        .filter(|name| is_valid_name(name))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Whether there's a plugin file named `name`
pub fn exists(name: &str) -> bool {
    find_in(&plugin_dirs(), name).is_some()
}

/// Says where plugins are looked up, and what's there, for a config error
pub fn describe_available() -> String {
    let dirs = plugin_dirs();
    let dir_list = dirs
        .iter()
        .map(|dir| dir.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let names = names_in(&dirs);
    if names.is_empty() {
        format!("There are no plugins (.wasm files) in {dir_list}.")
    } else {
        format!("Plugins in {dir_list}: {}.", names.join(", "))
    }
}

/// Which file was loaded: it's loaded again when it changed
#[derive(Clone, PartialEq, Debug)]
struct Source {
    path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

impl Source {
    fn of(path: PathBuf) -> Self {
        let metadata = fs::metadata(&path).ok();
        Self {
            modified: metadata.as_ref().and_then(|m| m.modified().ok()),
            len: metadata.map_or(0, |m| m.len()),
            path,
        }
    }
}

struct Instance {
    store: Store<HostState>,
    plugin: plugin::Guest,
    command: Option<command::Guest>,
    completion: Option<completion::Guest>,
    stderr: GuestOutput,
}

enum State {
    Unloaded,
    Ready(Box<Instance>),
    /// It stopped, why
    Failed(String),
}

/// How the search bar looks, which a plugin asked for in the last frame
#[derive(Default, Clone, PartialEq)]
struct Look {
    placeholder: Option<String>,
    mask: bool,
    frame: u64,
}

/// A plugin which is a WebAssembly component
pub struct WasmPlugin {
    name: String,
    /// Where its file is looked up
    dirs: Vec<PathBuf>,
    /// Its data directory is in it, `<data_home>/<name>`
    data_home: PathBuf,
    source: Option<Source>,
    capabilities: Option<Capabilities>,
    state: State,
    look: Look,
    move_cursor_to_end: bool,
    command_name: Option<String>,
}

impl WasmPlugin {
    pub fn new(name: &str) -> Self {
        Self::with_dirs(name, plugin_dirs(), data_home())
    }

    fn with_dirs(name: &str, dirs: Vec<PathBuf>, data_home: PathBuf) -> Self {
        Self {
            name: name.to_string(),
            dirs,
            data_home,
            source: None,
            capabilities: None,
            state: State::Unloaded,
            look: Look::default(),
            move_cursor_to_end: false,
            command_name: None,
        }
    }

    fn load(&self, path: &Path, capabilities: &Capabilities) -> Result<Box<Instance>, String> {
        let runtime = engine::runtime()?;
        let bytes = fs::read(path).map_err(|error| format!("couldn't read {}: {error}", path.display()))?;
        let started = std::time::Instant::now();
        let component = Component::new(&runtime.engine, &bytes).map_err(|error| {
            format!("{} isn't a WebAssembly component: {error:#}", path.display())
        })?;
        eprintln!("Plugin {}: compiled in {:.2?}", self.name, started.elapsed());

        let linker = runtime
            .linker(&component)
            .map_err(|error| format!("it can't be linked: {error:#}"))?;
        let pre = linker
            .instantiate_pre(&component)
            .map_err(|error| format!("it can't be linked: {error:#}"))?;
        let plugin_indices = plugin::GuestIndices::new(&pre).map_err(|_| {
            format!(
                "it doesn't export {PLUGIN_INTERFACE}. Is it built for a world of vonal's wit/vonal.wit?"
            )
        })?;
        let command_indices = command::GuestIndices::new(&pre).ok();
        let completion_indices = completion::GuestIndices::new(&pre).ok();

        let stdout = GuestOutput::new(&self.name, false);
        let stderr = GuestOutput::new(&self.name, true);
        let wasi = capabilities.wasi(
            &self.name,
            &self.data_home.join(&self.name),
            stdout,
            stderr.clone(),
        )?;
        let mut store = Store::new(
            &runtime.engine,
            HostState::new(&self.name, capabilities.clone(), wasi),
        );
        store.limiter(|state| &mut state.limits);
        let failed = |error: wasmtime::Error| describe(&error, LOAD_LIMIT, &stderr);
        let instance = {
            let _watch = runtime.watch(LOAD_LIMIT);
            store.set_epoch_deadline(1);
            pre.instantiate(&mut store).map_err(failed)?
        };
        let plugin = plugin_indices.load(&mut store, &instance).map_err(failed)?;
        let command = command_indices
            .map(|indices| indices.load(&mut store, &instance))
            .transpose()
            .map_err(failed)?;
        let completion = completion_indices
            .map(|indices| indices.load(&mut store, &instance))
            .transpose()
            .map_err(failed)?;
        Ok(Box::new(Instance {
            store,
            plugin,
            command,
            completion,
            stderr,
        }))
    }

    /// Calls the plugin with a time limit. On an error, the instance is
    /// kept until `fail`, so what was given to it can be taken back.
    fn call<R>(
        &mut self,
        limit: Duration,
        call: impl FnOnce(&mut Instance) -> wasmtime::Result<R>,
    ) -> Result<R, String> {
        let State::Ready(instance) = &mut self.state else {
            return Err("it isn't running".into());
        };
        let runtime = engine::runtime()?;
        instance.stderr.clear();
        let result = {
            let _watch = runtime.watch(limit);
            // relative to the epoch now, when no other call can move it
            instance.store.set_epoch_deadline(1);
            call(instance)
        };
        result.map_err(|error| {
            eprintln!("Plugin {} failed: {error:?}", self.name);
            describe(&error, limit, &instance.stderr)
        })
    }

    fn data(&mut self) -> Option<&mut HostState> {
        match &mut self.state {
            State::Ready(instance) => Some(instance.store.data_mut()),
            _ => None,
        }
    }

    /// Stops the plugin, it's loaded again when the config is saved
    fn fail(&mut self, message: String) {
        eprintln!("Plugin {} stopped: {message}", self.name);
        if let Some(client) = self.data().and_then(|data| data.client.take()) {
            client.reply(PluginOutput::error(format!(
                "vonal: the plugin \"{}\" stopped: {message}",
                self.name
            )));
        }
        self.state = State::Failed(message);
        self.command_name = None;
    }

    /// Loads the plugin, if it isn't running yet, or its file or what it's
    /// allowed changed
    fn reload_if_needed(&mut self, capabilities: Capabilities) {
        let Some(path) = find_in(&self.dirs, &self.name) else {
            self.fail(format!("there's no {}.wasm anymore. {}", self.name, describe_available()));
            self.source = None;
            return;
        };
        let source = Source::of(path);
        let unchanged = matches!(self.state, State::Ready(_))
            && self.source.as_ref() == Some(&source)
            && self.capabilities.as_ref() == Some(&capabilities);
        if unchanged {
            return;
        }
        self.state = State::Unloaded;
        self.command_name = None;
        match self.load(&source.path, &capabilities) {
            Ok(instance) => self.state = State::Ready(instance),
            Err(message) => self.fail(message),
        }
        self.source = Some(source);
        self.capabilities = Some(capabilities);

        if self.has_command() {
            let name = self.call(FRAME_LIMIT, |instance| match &instance.command {
                Some(command) => command.call_name(&mut instance.store),
                None => Ok(String::new()),
            });
            match name {
                Ok(name) if is_valid_command(&name) => self.command_name = Some(name),
                Ok(name) => eprintln!(
                    "Plugin {}: \"{name}\" can't be a command, it's empty, has spaces, or vonal has it",
                    self.name
                ),
                Err(message) => self.fail(message),
            }
        }
    }

    fn has_command(&self) -> bool {
        matches!(&self.state, State::Ready(instance) if instance.command.is_some())
    }

    /// Builds the plugin's part of the window. What it asked for is in its
    /// state's `effects`.
    fn build(&mut self, ui: &mut Ui, query: &str) -> Result<ui::Built, String> {
        let name = self.name.clone();
        let Some(data) = self.data() else {
            return Err("it isn't running".into());
        };
        data.egui.get_or_insert_with(|| ui.ctx().clone());
        data.query = query.to_string();
        data.effects = Default::default();
        ui::begin(Frame::new(ui, &name));

        let result = self.call(FRAME_LIMIT, |instance| {
            instance.plugin.call_search(&mut instance.store)
        });
        // what was built before an error is shown too, its place is kept
        let built = ui::end().map(|frame| frame.finish(ui));
        match (result, built) {
            (Ok(()), Some(built)) => Ok(built),
            (Ok(()), None) => Err("it isn't running".into()),
            (Err(message), _) => Err(message),
        }
    }

    /// Runs `vonalc <command> [args…]`
    fn command(&mut self, args: Vec<String>, stdin: Option<String>, client: PluginClient, query: &mut String) -> bool {
        let Some(data) = self.data() else {
            client.reply(PluginOutput::error("vonal: the plugin isn't running"));
            return false;
        };
        data.query = query.clone();
        data.effects = Default::default();
        // the one which still waits is cancelled
        data.client = Some(client);
        let result = self.call(COMMAND_LIMIT, |instance| match &instance.command {
            Some(command) => command.call_run(&mut instance.store, &args, stdin.as_deref()),
            None => Ok(()),
        });
        let show_window = self.apply_command_effects(query);
        if let Err(message) = result {
            self.fail(message);
        }
        show_window
    }

    /// Changes the query, gives whether the window is wanted
    fn apply_command_effects(&mut self, query: &mut String) -> bool {
        let Some(data) = self.data() else {
            return false;
        };
        let effects = std::mem::take(&mut data.effects);
        if effects.query_changed {
            *query = data.query.clone();
        }
        // in the next frame, like when it's asked in `search`
        self.move_cursor_to_end |= effects.cursor_to_end;
        effects.show_window
    }
}

/// A command can't be one of vonal's, `vonalc` would run that
fn is_valid_command(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(char::is_whitespace)
        && !name.starts_with('-')
        && !BUILT_IN_COMMANDS.contains(&name)
}

/// Why a call failed, for the user
fn describe(error: &wasmtime::Error, limit: Duration, stderr: &GuestOutput) -> String {
    if let Some(Trap::Interrupt) = error.downcast_ref::<Trap>() {
        return format!(
            "it took longer than {} ms, so it was stopped",
            limit.as_millis()
        );
    }
    let mut message = error.root_cause().to_string();
    // e.g. a Rust panic's message
    let printed = stderr.last_lines();
    if !printed.is_empty() {
        let start = printed.len().saturating_sub(3);
        message = format!("{message}\n{}", printed[start..].join("\n"));
    }
    message
}

impl Plugin for WasmPlugin {
    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        let capabilities = Capabilities::configure(&mut builder, &self.name)?;
        // a stopped plugin is started again when the config is saved
        if !matches!(self.state, State::Ready(_)) {
            self.state = State::Unloaded;
        }
        self.reload_if_needed(capabilities);
        if !matches!(self.state, State::Ready(_)) {
            return Ok(builder);
        }

        let name = self.name.clone();
        let mut result: Result<Result<(), String>, String> = Ok(Ok(()));
        builder.group(&name, |section| {
            if let Some(data) = self.data() {
                data.config = Some(section.clone());
            }
            result = self.call(CONFIGURE_LIMIT, |instance| {
                instance.plugin.call_configure(&mut instance.store)
            });
            // with the defaults it added
            if let Some(config) = self.data().and_then(|data| data.config.take()) {
                *section = config;
            }
            Ok(())
        })?;
        match result {
            Ok(Ok(())) => Ok(builder),
            // the plugin says the config is wrong
            Ok(Err(message)) => Err(ConfigError::BadEntryError {
                name: "plugin_host",
                message: Some(format!("The plugin \"{name}\": {message}")),
            }),
            // it broke, which isn't the config's fault: the others work on
            Err(message) => {
                self.fail(message);
                Ok(builder)
            }
        }
    }

    fn before_search(&mut self, ctx: &mut PluginContext<'_>) {
        // only what it asked for in the last frame, it may not run anymore
        if self.look.frame + 1 >= ctx.egui_ctx.frame_nr() {
            if let Some(placeholder) = &self.look.placeholder {
                ctx.set_placeholder(placeholder.clone());
            }
            if self.look.mask {
                ctx.mask_query();
            }
        }
        if std::mem::take(&mut self.move_cursor_to_end) {
            ctx.move_cursor_to_end();
        }
    }

    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) {
        if let State::Failed(message) = &self.state {
            // the others go on
            show_error(ui, &format!("The plugin \"{}\" stopped: {message}", self.name));
            ui.label(
                RichText::new("Save the config to start it again.").color(Color32::from_gray(140)),
            );
            return;
        }
        let built = match self.build(ui, ctx.query) {
            Ok(built) => built,
            Err(message) => {
                self.fail(message);
                ctx.egui_ctx.request_repaint();
                return;
            }
        };
        let Some(data) = self.data() else {
            return;
        };
        let effects = std::mem::take(&mut data.effects);
        if effects.query_changed {
            *ctx.query = data.query.clone();
        }
        if let Some(error) = &effects.error {
            show_error(ui, error);
        }
        // one list in a frame: the others don't add rows to it
        if effects.break_flow || built.keyboard_rows > 0 {
            ctx.break_flow();
        }
        if effects.hide_window {
            ctx.gl_window.set_visible(false);
        }
        let look = Look {
            placeholder: effects.placeholder,
            mask: effects.mask,
            frame: ctx.egui_ctx.frame_nr(),
        };
        // the search bar is drawn before the plugins, so it changes in the next frame
        let changed = look.placeholder != self.look.placeholder || look.mask != self.look.mask;
        if changed || effects.cursor_to_end {
            ctx.egui_ctx.request_repaint();
        }
        self.look = look;
        self.move_cursor_to_end |= effects.cursor_to_end;
    }

    fn command_name(&self) -> Option<&str> {
        self.command_name.as_deref()
    }

    fn run_command(
        &mut self,
        args: Vec<String>,
        stdin: Option<String>,
        client: PluginClient,
        ctx: &mut CommandContext<'_>,
    ) {
        if self.command(args, stdin, client, ctx.query) {
            ctx.show_window();
        }
    }

    fn complete(&mut self, args: &[String]) -> Vec<(String, String)> {
        if !matches!(&self.state, State::Ready(instance) if instance.completion.is_some()) {
            return Vec::new();
        }
        let result = self.call(FRAME_LIMIT, |instance| match &instance.completion {
            Some(completion) => completion.call_complete(&mut instance.store, args),
            None => Ok(Vec::new()),
        });
        result.unwrap_or_else(|message| {
            self.fail(message);
            Vec::new()
        })
    }

    fn is_modal(&self) -> bool {
        match &self.state {
            State::Ready(instance) => instance.store.data().modal,
            _ => false,
        }
    }

    fn window_hidden(&mut self, ctx: &mut CommandContext<'_>) {
        if !self.has_command() {
            return;
        }
        if let Some(data) = self.data() {
            data.query = ctx.query.clone();
            data.effects = Default::default();
        }
        let result = self.call(FRAME_LIMIT, |instance| match &instance.command {
            Some(command) => command.call_window_hidden(&mut instance.store),
            None => Ok(()),
        });
        self.apply_command_effects(ctx.query);
        if let Err(message) = result {
            self.fail(message);
        }
    }
}

fn show_error(ui: &mut Ui, message: &str) {
    ui.label(RichText::new(message).color(Color32::from_rgb(255, 120, 100)));
}

#[cfg(test)]
mod tests;
