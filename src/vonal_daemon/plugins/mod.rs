use std::{collections::HashMap, error::Error};

use egui::{Context, Ui};

use crate::{
    config::{ConfigBuilder, ConfigError},
    theme::list::ListState,
    GlutinWindowContext,
};

#[cfg(feature = "launcher_plugin")]
mod launcher;
#[cfg(feature = "math_plugin")]
mod math;
#[cfg(feature = "pass_plugin")]
mod pass;
#[cfg(feature = "plugin_host")]
mod plugin_host;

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
    /// Hides the typed text, e.g. for passwords
    #[allow(dead_code)]
    pub fn mask_query(&mut self) {
        self.mask_query = true;
    }
    /// After the query is changed by the plugin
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
    /// While it's true, only this plugin runs, also with an empty query
    fn is_modal(&self) -> bool {
        false
    }
}

/// The plugins vonal is compiled with, in the default order
const COMPILED_PLUGINS: &[&str] = &[
    #[cfg(feature = "math_plugin")]
    "math_plugin",
    #[cfg(feature = "pass_plugin")]
    "pass_plugin",
    #[cfg(feature = "launcher_plugin")]
    "launcher_plugin",
];

/// The plugin named `name` in `plugins` of the config
fn new_plugin(name: &str) -> Result<Box<dyn Plugin>, ConfigError> {
    Ok(match name {
        #[cfg(feature = "math_plugin")]
        "math_plugin" => Box::new(math::Math::new()),
        #[cfg(feature = "pass_plugin")]
        "pass_plugin" => Box::new(pass::Pass::new()),
        #[cfg(feature = "launcher_plugin")]
        "launcher_plugin" => Box::new(launcher::Launcher::new()),
        // a WebAssembly plugin in a config directory
        #[cfg(feature = "plugin_host")]
        name if plugin_host::exists(name) => Box::new(plugin_host::WasmPlugin::new(name)),
        name => {
            let message = format!(
                "The plugin \"{name}\" in plugins is unknown. vonal is compiled with: {}.",
                COMPILED_PLUGINS.join(", ")
            );
            #[cfg(feature = "plugin_host")]
            let message = format!("{message} {}", plugin_host::describe_available());
            return Err(ConfigError::BadEntryError {
                name: "plugins",
                message: Some(message),
            });
        }
    })
}

#[derive(Default)]
pub struct PluginManager {
    plugins: Vec<Box<dyn Plugin>>,
    config_plugins: Vec<String>,
    /// the nth plugin returned PluginFlowControl::break during search
    flow_broke_at: usize,
    /// a plugin was modal in the last frame
    was_modal: bool,
}
impl PluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        let plugins = builder.get_or_create(
            "plugins",
            COMPILED_PLUGINS
                .iter()
                .map(|name| name.to_string())
                .collect::<Vec<_>>(),
        )?;

        if self.config_plugins != plugins {
            // the new ones first: with an unknown one, nothing changes
            let mut new: HashMap<&str, Box<dyn Plugin>> = HashMap::new();
            for name in &plugins {
                if !self.config_plugins.contains(name) && !new.contains_key(name.as_str()) {
                    new.insert(name, new_plugin(name)?);
                }
            }
            // the plugins which stay are kept as they are, e.g. a WebAssembly
            // plugin isn't loaded again and keeps its state
            let mut old: HashMap<String, Box<dyn Plugin>> = self
                .config_plugins
                .drain(..)
                .zip(self.plugins.drain(..))
                .collect();
            for name in &plugins {
                let plugin = match old.remove(name).or_else(|| new.remove(name.as_str())) {
                    Some(plugin) => plugin,
                    // it's twice in the list
                    None => new_plugin(name)?,
                };
                self.plugins.push(plugin);
            }
            self.config_plugins = plugins;
        }

        for i in &mut self.plugins {
            builder = i.configure(builder)?
        }

        Ok(builder)
    }

    /// The plugin which runs alone now
    fn modal_plugin(&mut self) -> Option<&mut Box<dyn Plugin>> {
        self.plugins.iter_mut().find(|plugin| plugin.is_modal())
    }

    /// The list of a modal plugin isn't left behind for the others, and the other way around
    fn update_modal(&mut self, egui_ctx: &Context) {
        let is_modal = self.modal_plugin().is_some();
        if is_modal != self.was_modal {
            self.was_modal = is_modal;
            ListState::clear(egui_ctx);
        }
    }

    pub fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) -> PostOperation {
        ui.horizontal_top(|ui| {
            ui.add_space(15.);
            ui.vertical(|ui| {
                if let Some(plugin) = self.modal_plugin() {
                    plugin.search(ui, ctx);
                    ui.add_space(10.);
                    return;
                }

                // don't search when there's nothing to search
                if ctx.query.is_empty() {
                    return;
                }

                for (i, plugin) in &mut self.plugins.iter_mut().enumerate() {
                    plugin.search(ui, ctx);
                    if let PluginFlowControl::Break = ctx.flow {
                        // Clear the list on switching between plugins
                        if self.flow_broke_at != i {
                            ListState::clear(ui.ctx());
                            self.flow_broke_at = i;
                        }
                        break;
                    }
                }

                ui.add_space(10.);
            });
        });

        PostOperation {
            error: ctx.error.clone(),
        }
    }

    pub fn before_search(&mut self, ctx: &mut PluginContext<'_>) -> Preparation {
        self.update_modal(ctx.egui_ctx);
        if let Some(plugin) = self.modal_plugin() {
            plugin.before_search(ctx);
        } else {
            for plugin in &mut self.plugins {
                plugin.before_search(ctx);
                if let PluginFlowControl::Break = ctx.flow {
                    break;
                }
            }
        }

        Preparation {
            disable_cursor: ctx.disable_cursor,
            placeholder: ctx.placeholder.take(),
            mask_query: ctx.mask_query,
            move_cursor_to_end: ctx.move_cursor_to_end,
        }
    }
}

pub struct Preparation {
    /// if you move the focus by arrow keys, you have to hide the cursor.
    /// otherwise the cursor will be jumping
    pub disable_cursor: bool,
    /// shown in the empty search bar
    pub placeholder: Option<String>,
    /// hide the typed text
    pub mask_query: bool,
    /// the query was changed by a plugin
    pub move_cursor_to_end: bool,
}
pub struct PostOperation {
    pub error: Option<String>,
}
