//! Plugins as WebAssembly components: `<config dir>/vonal/plugins/<name>.wasm`
//! runs when `<name>` is in the `plugins` of the config. They implement
//! wit/vonal.wit, in any language which can be built into a component, and
//! run in a sandbox. See docs/plugins.md.

use std::{path::PathBuf, time::Duration};

use egui::{Color32, RichText, Ui};

use super::{CommandContext, Plugin, PluginClient, PluginContext};
use crate::{
    common::{find_built_in_command, Completion, PluginOutput},
    config::{ConfigBuilder, ConfigError},
};

mod capabilities;
mod engine;
mod host;
mod instance;
mod output;
mod plugin_files;
mod process;
mod settings;
#[cfg(test)]
mod tests;
mod ui;

#[cfg(test)]
pub use plugin_files::is_valid_name;
pub use plugin_files::{describe_available, exists};

use capabilities::Capabilities;
use host::HostState;
use instance::Instance;
use plugin_files::{data_home, find_plugin_in, plugin_dirs, FileVersion};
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

const CONFIGURE_LIMIT: Duration = Duration::from_secs(5);
const FRAME_LIMIT: Duration = Duration::from_millis(250);
const COMMAND_LIMIT: Duration = Duration::from_secs(1);

enum State {
    Unloaded,
    Ready(Box<Instance>),
    Failed { reason: String },
}

/// What a plugin asked for. The search bar is drawn before the plugins, so it
/// has it in the next frame.
#[derive(Default, Clone, PartialEq)]
struct SearchBarLook {
    placeholder: Option<String>,
    is_masked: bool,
    asked_in_frame: u64,
}

pub struct WasmPlugin {
    name: String,
    plugin_dirs: Vec<PathBuf>,
    data_home: PathBuf,
    loaded_file: Option<FileVersion>,
    capabilities: Option<Capabilities>,
    state: State,
    look: SearchBarLook,
    move_cursor_to_end: bool,
    command_name: Option<String>,
}

impl WasmPlugin {
    pub fn new(name: &str) -> Self {
        Self::with_dirs(name, plugin_dirs(), data_home())
    }

    fn with_dirs(name: &str, plugin_dirs: Vec<PathBuf>, data_home: PathBuf) -> Self {
        Self {
            name: name.to_string(),
            plugin_dirs,
            data_home,
            loaded_file: None,
            capabilities: None,
            state: State::Unloaded,
            look: SearchBarLook::default(),
            move_cursor_to_end: false,
            command_name: None,
        }
    }

    /// On an error, the instance is kept until `fail`, so what was given to
    /// it can be taken back.
    fn call<R>(
        &mut self,
        limit: Duration,
        call: impl FnOnce(&mut Instance) -> wasmtime::Result<R>,
    ) -> Result<R, String> {
        match &mut self.state {
            State::Ready(instance) => instance.call(&self.name, limit, call),
            _ => Err("it isn't running".into()),
        }
    }

    fn host_state(&mut self) -> Option<&mut HostState> {
        match &mut self.state {
            State::Ready(instance) => Some(instance.store.data_mut()),
            _ => None,
        }
    }

    /// It's loaded again when the config is saved
    fn stop(&mut self, reason: String) {
        eprintln!("Plugin {} stopped: {reason}", self.name);
        if let Some(client) = self.host_state().and_then(|state| state.client.take()) {
            client.reply(PluginOutput::error(format!(
                "vonal: the plugin \"{}\" stopped: {reason}",
                self.name
            )));
        }
        self.state = State::Failed { reason };
        self.command_name = None;
    }

    fn reload_if_needed(&mut self, capabilities: Capabilities) {
        let Some(path) = find_plugin_in(&self.plugin_dirs, &self.name) else {
            self.stop(format!("there's no {}.wasm anymore. {}", self.name, describe_available()));
            self.loaded_file = None;
            return;
        };
        let file = FileVersion::of(path);
        let is_up_to_date = matches!(self.state, State::Ready(_))
            && self.loaded_file.as_ref() == Some(&file)
            && self.capabilities.as_ref() == Some(&capabilities);
        if is_up_to_date {
            return;
        }
        self.state = State::Unloaded;
        self.command_name = None;
        let data_dir = self.data_home.join(&self.name);
        match Instance::load(&self.name, &file.path, &data_dir, &capabilities) {
            Ok(instance) => self.state = State::Ready(Box::new(instance)),
            Err(message) => self.stop(message),
        }
        self.loaded_file = Some(file);
        self.capabilities = Some(capabilities);
        self.load_command_name();
    }

    fn load_command_name(&mut self) {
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
                Err(message) => self.stop(message),
            }
        }
    }

    fn has_command(&self) -> bool {
        matches!(&self.state, State::Ready(instance) if instance.command.is_some())
    }

    /// What it asked for is in the `effects` of the host state
    fn build_ui(&mut self, ui: &mut Ui, query: &str) -> Result<ui::Built, String> {
        let name = self.name.clone();
        let Some(state) = self.host_state() else {
            return Err("it isn't running".into());
        };
        state.egui.get_or_insert_with(|| ui.ctx().clone());
        state.query = query.to_string();
        state.effects = Default::default();
        ui::begin_frame(Frame::new(ui, &name));

        let result = self.call(FRAME_LIMIT, |instance| {
            instance.plugin.call_search(&mut instance.store)
        });
        // finished after an error too, so what was built keeps its place
        let built = ui::end_frame().map(|frame| frame.finish(ui));
        match (result, built) {
            (Ok(()), Some(built)) => Ok(built),
            (Ok(()), None) => Err("it isn't running".into()),
            (Err(message), _) => Err(message),
        }
    }

    /// Returns whether the window is wanted
    fn call_command(&mut self, args: Vec<String>, stdin: Option<String>, client: PluginClient, query: &mut String) -> bool {
        let Some(state) = self.host_state() else {
            client.reply(PluginOutput::error("vonal: the plugin isn't running"));
            return false;
        };
        state.query = query.clone();
        state.effects = Default::default();
        // dropping the previous client cancels it
        state.client = Some(client);
        let result = self.call(COMMAND_LIMIT, |instance| match &instance.command {
            Some(command) => command.call_run(&mut instance.store, &args, stdin.as_deref()),
            None => Ok(()),
        });
        let is_window_wanted = self.apply_command_effects(query);
        if let Err(message) = result {
            self.stop(message);
        }
        is_window_wanted
    }

    /// Returns whether the window is wanted
    fn apply_command_effects(&mut self, query: &mut String) -> bool {
        let Some(state) = self.host_state() else {
            return false;
        };
        let effects = std::mem::take(&mut state.effects);
        if effects.query_changed {
            *query = state.query.clone();
        }
        self.move_cursor_to_end |= effects.cursor_to_end;
        effects.show_window
    }
}

/// `vonalc` would run its own command with the same name
fn is_valid_command(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(char::is_whitespace)
        && !name.starts_with('-')
        && find_built_in_command(name).is_none()
}

impl Plugin for WasmPlugin {
    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        let capabilities = Capabilities::configure(&mut builder, &self.name)?;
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
            if let Some(state) = self.host_state() {
                state.config = Some(section.clone());
            }
            result = self.call(CONFIGURE_LIMIT, |instance| {
                instance.plugin.call_configure(&mut instance.store)
            });
            if let Some(config_with_defaults) = self.host_state().and_then(|state| state.config.take()) {
                *section = config_with_defaults;
            }
            Ok(())
        })?;
        match result {
            Ok(Ok(())) => Ok(builder),
            Ok(Err(message)) => Err(ConfigError::BadEntryError {
                name: "plugin_host",
                message: Some(format!("The plugin \"{name}\": {message}")),
            }),
            // not the fault of the config, so the other plugins can work
            Err(message) => {
                self.stop(message);
                Ok(builder)
            }
        }
    }

    fn before_search(&mut self, ctx: &mut PluginContext<'_>) {
        let has_run_in_last_frame = self.look.asked_in_frame + 1 >= ctx.egui_ctx.frame_nr();
        if has_run_in_last_frame {
            if let Some(placeholder) = &self.look.placeholder {
                ctx.set_placeholder(placeholder.clone());
            }
            if self.look.is_masked {
                ctx.mask_query();
            }
        }
        if std::mem::take(&mut self.move_cursor_to_end) {
            ctx.move_cursor_to_end();
        }
    }

    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) {
        if let State::Failed { reason } = &self.state {
            show_error(ui, &format!("The plugin \"{}\" stopped: {reason}", self.name));
            ui.label(
                RichText::new("Save the config to start it again.").color(Color32::from_gray(140)),
            );
            return;
        }
        let built = match self.build_ui(ui, ctx.query) {
            Ok(built) => built,
            Err(message) => {
                self.stop(message);
                ctx.egui_ctx.request_repaint();
                return;
            }
        };
        let Some(state) = self.host_state() else {
            return;
        };
        let effects = std::mem::take(&mut state.effects);
        if effects.query_changed {
            *ctx.query = state.query.clone();
        }
        if let Some(error) = &effects.error {
            show_error(ui, error);
        }
        let has_list_of_the_frame = built.keyboard_rows > 0;
        if effects.break_flow || has_list_of_the_frame {
            ctx.break_flow();
        }
        if effects.hide_window {
            ctx.gl_window.set_visible(false);
        }
        let look = SearchBarLook {
            placeholder: effects.placeholder,
            is_masked: effects.mask,
            asked_in_frame: ctx.egui_ctx.frame_nr(),
        };
        let is_look_changed = look.placeholder != self.look.placeholder || look.is_masked != self.look.is_masked;
        if is_look_changed || effects.cursor_to_end {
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
        if self.call_command(args, stdin, client, ctx.query) {
            ctx.show_window();
        }
    }

    fn complete_last_argument(&mut self, args: &[String], _cwd: Option<&str>) -> Vec<Completion> {
        if !matches!(&self.state, State::Ready(instance) if instance.completion.is_some()) {
            return Vec::new();
        }
        let result = self.call(FRAME_LIMIT, |instance| match &instance.completion {
            Some(completion) => completion.call_complete(&mut instance.store, args),
            None => Ok(Vec::new()),
        });
        match result {
            Ok(candidates) => candidates
                .into_iter()
                .map(|(text, description)| Completion::new(text, description))
                .collect(),
            Err(message) => {
                self.stop(message);
                Vec::new()
            }
        }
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
        if let Some(state) = self.host_state() {
            state.query = ctx.query.clone();
            state.effects = Default::default();
        }
        let result = self.call(FRAME_LIMIT, |instance| match &instance.command {
            Some(command) => command.call_window_hidden(&mut instance.store),
            None => Ok(()),
        });
        self.apply_command_effects(ctx.query);
        if let Err(message) = result {
            self.stop(message);
        }
    }
}

fn show_error(ui: &mut Ui, message: &str) {
    ui.label(RichText::new(message).color(Color32::from_rgb(255, 120, 100)));
}
