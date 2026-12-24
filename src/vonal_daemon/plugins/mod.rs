use std::error::Error;

use egui::{Context, Ui};

use crate::{
    common::{Completion, PluginOutput},
    config::{ConfigBuilder, ConfigError},
    GlutinWindowContext,
};

mod command;
mod manager;
mod registry;
pub use command::{CommandContext, PluginClient};
pub use manager::{PluginManager, Preparation};

#[cfg(feature = "launcher_plugin")]
mod launcher;
#[cfg(feature = "math_plugin")]
mod math;
#[cfg(feature = "menu_plugin")]
mod menu;
#[cfg(feature = "pass_plugin")]
mod pass;
#[cfg(feature = "plugin_host")]
mod plugin_host;
#[cfg(all(test, feature = "plugin_host"))]
pub use {plugin_host::is_valid_name as is_valid_plugin_name, registry::is_compiled as is_compiled_plugin};

pub enum PluginFlowControl {
    /// check other plugins as well
    Continue,

    /// don't check other plugins
    Break,
}

pub struct PluginContext<'a> {
    pub query: &'a mut String,
    pub gl_window: &'a GlutinWindowContext,
    flow: PluginFlowControl,
    pub egui_ctx: &'a Context,
    disable_cursor: bool,
    placeholder: Option<String>,
    mask_query: bool,
    move_cursor_to_end: bool,
    error: Option<String>,
}

impl<'a> PluginContext<'a> {
    pub fn new(
        query: &'a mut String,
        gl_window: &'a GlutinWindowContext,
        egui_ctx: &'a Context,
    ) -> Self {
        Self {
            flow: PluginFlowControl::Continue,
            gl_window,
            query,
            egui_ctx,
            disable_cursor: false,
            placeholder: None,
            mask_query: false,
            move_cursor_to_end: false,
            error: Default::default(),
        }
    }
    pub fn break_flow(&mut self) {
        self.flow = PluginFlowControl::Break
    }
    #[allow(dead_code)]
    pub fn disable_cursor(&mut self) {
        self.disable_cursor = true;
    }
    /// Shown in the empty search bar instead of the configured placeholder
    #[allow(dead_code)]
    pub fn set_placeholder(&mut self, placeholder: String) {
        self.placeholder = Some(placeholder);
    }
    #[allow(dead_code)]
    pub fn mask_query(&mut self) {
        self.mask_query = true;
    }
    #[allow(dead_code)]
    pub fn move_cursor_to_end(&mut self) {
        self.move_cursor_to_end = true;
    }
    pub fn set_error(&mut self, message: String) {
        self.error = Some(message);
        self.break_flow();
    }
    pub fn verify_result<T>(&mut self, t: Result<T, Box<dyn Error>>) {
        if let Err(error) = t {
            self.set_error(error.to_string())
        }
    }
}

pub trait Plugin {
    /// Example:
    /// ```
    /// fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
    ///     // primitive types
    ///     self.some_boolean = builder.get_or_create("some_boolean", false)?;
    ///     self.some_integer = builder.get_or_create("some_integer", 12)?;
    ///     self.some_float = builder.get_or_create("some_float", 0.3)?;
    ///     // objects
    ///     self.some_color = builder.get_or_create("some_color", Color32::from_rgb(12, 12, 12))?;
    ///     self.some_string = builder.get_or_create("some_string", String::from("something"))?;
    ///     self.some_array = builder.get_or_create("some_array", vec![1, 2, 3])?;
    ///     // table
    ///     let mut map = toml::map::Map::new();
    ///     map.insert(String::from("some_color_in_map"), Color32::from_rgb(12, 12, 12).to_config());
    ///     map.insert(String::from("some_number_in_map"), 42.to_config());
    ///     self.some_map = builder.get_or_create("some_map", map)?;
    ///     Ok(builder)
    /// }
    /// ```
    fn configure(&mut self, builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        Ok(builder)
    }
    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>);
    fn before_search(&mut self, _ctx: &mut PluginContext<'_>) {}

    /// The plugin gets `vonalc <name> [args…]`
    fn command_name(&self) -> Option<&str> {
        None
    }
    /// `vonalc` waits until the client is answered, or dropped (cancelled).
    /// `stdin` is `None` until the plugin asks for it with `PluginClient::ask_for_stdin`.
    fn run_command(
        &mut self,
        _args: Vec<String>,
        _stdin: Option<String>,
        client: PluginClient,
        _ctx: &mut CommandContext<'_>,
    ) {
        client.reply(PluginOutput::error("vonal: this plugin has no command"));
    }
    /// `cwd` is the directory of the shell
    fn complete_last_argument(&mut self, _args: &[String], _cwd: Option<&str>) -> Vec<Completion> {
        Vec::new()
    }
    /// While it's true, only this plugin runs, e.g. while it waits for the user
    fn is_modal(&self) -> bool {
        false
    }
    fn window_hidden(&mut self, _ctx: &mut CommandContext<'_>) {}
}
