use std::{
    error::Error,
    io::Write,
    net::Shutdown,
    os::{fd::AsRawFd, unix::net::UnixStream},
    time::Duration,
};

use egui::{Context, Ui};

use crate::{
    common::{MenuReply, MenuRequest},
    config::{ConfigBuilder, ConfigError},
    theme::list::ListState,
    GlutinWindowContext,
};

#[cfg(feature = "launcher_plugin")]
mod launcher;
#[cfg(feature = "math_plugin")]
mod math;
#[cfg(feature = "menu_plugin")]
mod menu;
#[cfg(feature = "pass_plugin")]
mod pass;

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
}

/// The connection of a `vonalc menu`, which waits for the answer.
/// When it's dropped without an answer, the menu is cancelled.
pub struct MenuClient {
    stream: Option<UnixStream>,
}

impl MenuClient {
    pub fn new(stream: UnixStream) -> Self {
        Self {
            stream: Some(stream),
        }
    }

    pub fn reply(mut self, reply: &MenuReply) {
        self.send(reply);
    }

    fn send(&mut self, reply: &MenuReply) {
        let Some(mut stream) = self.stream.take() else {
            return;
        };
        // the client may be gone, which must not block the daemon
        let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
        match bincode::serialize(reply) {
            Ok(bytes) => {
                if let Err(error) = stream.write_all(&bytes) {
                    eprintln!("Couldn't send the answer of a menu: {error}");
                }
            }
            Err(error) => eprintln!("Couldn't encode the answer of a menu: {error}"),
        }
        let _ = stream.shutdown(Shutdown::Both);
    }

    /// Closes the connection without an answer, when nobody waits for it
    #[allow(dead_code)]
    pub fn abandon(mut self) {
        self.stream = None;
    }

    /// Whether the client has closed the connection, e.g. its script was stopped
    #[allow(dead_code)]
    pub fn is_gone(&self) -> bool {
        let Some(stream) = &self.stream else {
            return true;
        };
        let mut poll = libc::pollfd {
            fd: stream.as_raw_fd(),
            events: 0,
            revents: 0,
        };
        // SAFETY: one valid pollfd is given, with a zero timeout
        let ready = unsafe { libc::poll(&mut poll, 1, 0) };
        ready > 0 && poll.revents & (libc::POLLHUP | libc::POLLERR) != 0
    }
}

impl Drop for MenuClient {
    fn drop(&mut self) {
        self.send(&MenuReply::Cancelled);
    }
}

#[derive(Default)]
pub struct PluginManager {
    plugins: Vec<Box<dyn Plugin>>,
    config_plugins: Vec<String>,
    /// the nth plugin returned PluginFlowControl::break during search
    flow_broke_at: usize,
    /// Always available, even if it's not in the `plugins` of an older config,
    /// and it goes before every other plugin while a menu is open.
    #[cfg(feature = "menu_plugin")]
    menu: menu::Menu,
}
impl PluginManager {
    pub fn new() -> Self {
        Self {
            #[cfg(feature = "menu_plugin")]
            menu: menu::Menu::new(),
            ..Default::default()
        }
    }

    pub fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        let plugins = builder.get_or_create(
            "plugins",
            vec![
                #[cfg(feature = "menu_plugin")]
                "menu_plugin".to_string(),
                #[cfg(feature = "math_plugin")]
                "math_plugin".to_string(),
                #[cfg(feature = "pass_plugin")]
                "pass_plugin".to_string(),
                #[cfg(feature = "launcher_plugin")]
                "launcher_plugin".to_string(),
            ],
        )?;

        if self.config_plugins != plugins {
            self.plugins = Vec::new();

            for plugin in &plugins {
                match plugin.as_str() {
                    // it's not in the list, it's always first
                    #[cfg(feature = "menu_plugin")]
                    "menu_plugin" => {}
                    #[cfg(feature = "math_plugin")]
                    "math_plugin" => self.plugins.push(Box::new(math::Math::new())),
                    #[cfg(feature = "pass_plugin")]
                    "pass_plugin" => self.plugins.push(Box::new(pass::Pass::new())),
                    #[cfg(feature = "launcher_plugin")]
                    "launcher_plugin" => self.plugins.push(Box::new(launcher::Launcher::new())),
                    plugin_name => return Err(ConfigError::BadEntryError {
                        name: "plugins",
                        message: Some(format!(
                            "The specified plugin named \"{plugin_name}\" is unknown or vonal is not compiled with it."
                        )),
                    })
                }
            }

            self.config_plugins = plugins;
        }

        #[cfg(feature = "menu_plugin")]
        {
            builder = self.menu.configure(builder)?;
        }
        for i in &mut self.plugins {
            builder = i.configure(builder)?
        }

        Ok(builder)
    }

    /// Asks a menu for `vonalc menu`, replacing the open one
    pub fn start_menu(&mut self, request: MenuRequest, client: MenuClient) {
        #[cfg(feature = "menu_plugin")]
        self.menu.start(request, client);
        #[cfg(not(feature = "menu_plugin"))]
        {
            drop(request);
            client.reply(&MenuReply::Error(
                "vonal is compiled without menu_plugin".into(),
            ));
        }
    }

    pub fn is_menu_active(&self) -> bool {
        #[cfg(feature = "menu_plugin")]
        return self.menu.is_active();
        #[cfg(not(feature = "menu_plugin"))]
        false
    }

    pub fn cancel_menu(&mut self) {
        #[cfg(feature = "menu_plugin")]
        self.menu.cancel();
    }

    pub fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) -> PostOperation {
        ui.horizontal_top(|ui| {
            ui.add_space(15.);
            ui.vertical(|ui| {
                #[cfg(feature = "menu_plugin")]
                if self.menu.is_active() {
                    self.menu.search(ui, ctx);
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
        #[cfg(feature = "menu_plugin")]
        {
            self.menu.before_search(ctx);
            if self.menu.is_active() {
                ctx.break_flow();
            }
        }

        if let PluginFlowControl::Continue = ctx.flow {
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
