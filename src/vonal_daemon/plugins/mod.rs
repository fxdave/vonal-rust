use std::{collections::HashMap, error::Error};

use egui::{Context, Ui};

use crate::{
    common::PluginOutput,
    config::{ConfigBuilder, ConfigError},
    theme::list::ListState,
    GlutinWindowContext,
};

mod command;
pub use command::{CommandContext, PluginClient};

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
    /// The candidates for the last of the command's arguments, which is being
    /// typed in a shell, each with a description, which may be empty
    fn complete(&mut self, _args: &[String]) -> Vec<(String, String)> {
        Vec::new()
    }
    /// While it's true, only this plugin runs, e.g. while it waits for the user
    fn is_modal(&self) -> bool {
        false
    }
    /// The window was hidden, e.g. by Escape
    fn window_hidden(&mut self, _ctx: &mut CommandContext<'_>) {}
}

type NewPlugin = fn() -> Box<dyn Plugin>;

/// Every plugin vonal is compiled with, in the default order
fn compiled_plugins() -> Vec<(&'static str, NewPlugin)> {
    vec![
        #[cfg(feature = "menu_plugin")]
        ("menu_plugin", || -> Box<dyn Plugin> { Box::new(menu::Menu::new()) }),
        #[cfg(feature = "math_plugin")]
        ("math_plugin", || -> Box<dyn Plugin> { Box::new(math::Math::new()) }),
        #[cfg(feature = "pass_plugin")]
        ("pass_plugin", || -> Box<dyn Plugin> { Box::new(pass::Pass::new()) }),
        #[cfg(feature = "launcher_plugin")]
        ("launcher_plugin", || -> Box<dyn Plugin> { Box::new(launcher::Launcher::new()) }),
    ]
}

/// The plugin named `name` in `plugins` of the config, `None` if there's none
fn new_plugin(compiled: &[(&'static str, NewPlugin)], name: &str) -> Option<Box<dyn Plugin>> {
    if let Some((_, new)) = compiled.iter().find(|(compiled, _)| *compiled == name) {
        return Some(new());
    }
    // a WebAssembly plugin in a config directory
    #[cfg(feature = "plugin_host")]
    if plugin_host::exists(name) {
        return Some(Box::new(plugin_host::WasmPlugin::new(name)));
    }
    None
}

/// Whether there's a plugin named `name`
fn is_known(compiled: &[(&'static str, NewPlugin)], name: &str) -> bool {
    #[cfg(feature = "plugin_host")]
    if plugin_host::exists(name) {
        return true;
    }
    compiled.iter().any(|(compiled, _)| *compiled == name)
}

fn unknown_plugin(name: &str, compiled: &[(&'static str, NewPlugin)]) -> ConfigError {
    let names: Vec<&str> = compiled.iter().map(|(name, _)| *name).collect();
    let message = format!(
        "The plugin \"{name}\" in plugins is unknown. vonal is compiled with: {}.",
        names.join(", ")
    );
    #[cfg(feature = "plugin_host")]
    let message = format!("{message} {}", plugin_host::describe_available());
    ConfigError::BadEntryError {
        name: "plugins",
        message: Some(message),
    }
}

#[derive(Default)]
pub struct PluginManager {
    plugins: Vec<Box<dyn Plugin>>,
    /// Plugins with a command which aren't in the `plugins` of the config,
    /// e.g. it was written before they existed. They only get their commands.
    command_plugins: Vec<Box<dyn Plugin>>,
    /// the names of `command_plugins`
    command_plugin_names: Vec<String>,
    /// `None` until it's configured
    config_plugins: Option<Vec<String>>,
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
        let compiled = compiled_plugins();
        let mut plugins = builder.get_or_create(
            "plugins",
            compiled
                .iter()
                .map(|(name, _)| name.to_string())
                .collect::<Vec<_>>(),
        )?;

        // when vonal starts, nothing runs yet: the known ones start, so e.g.
        // `vonalc menu` works while the config is wrong
        let mut startup_error = None;
        if self.config_plugins.is_none() {
            if let Some(name) = plugins.iter().find(|name| !is_known(&compiled, name)) {
                startup_error = Some(unknown_plugin(name, &compiled));
                plugins.retain(|name| is_known(&compiled, name));
            }
        }

        if self.config_plugins.as_ref() != Some(&plugins) {
            // the new ones first: with an unknown one, nothing changes, the
            // running plugins keep running, with their state, until it's fixed
            let mut running: Vec<&String> = self
                .config_plugins
                .iter()
                .flatten()
                .chain(&self.command_plugin_names)
                .collect();
            let mut new: HashMap<usize, Box<dyn Plugin>> = HashMap::new();
            for (i, name) in plugins.iter().enumerate() {
                if let Some(at) = running.iter().position(|running| *running == name) {
                    running.swap_remove(at);
                    continue;
                }
                match new_plugin(&compiled, name) {
                    Some(plugin) => new.insert(i, plugin),
                    None => return Err(unknown_plugin(name, &compiled)),
                };
            }

            // the plugins which stay are kept as they are, e.g. an open menu
            // isn't cancelled and its typed text doesn't go to the others, and
            // a WebAssembly plugin isn't loaded again
            let mut old: Vec<(String, Box<dyn Plugin>)> = Vec::new();
            let old_names = self.config_plugins.take().unwrap_or_default();
            old.extend(old_names.into_iter().zip(self.plugins.drain(..)));
            old.extend(
                self.command_plugin_names
                    .drain(..)
                    .zip(self.command_plugins.drain(..)),
            );
            let mut take_old = |name: &str| {
                let at = old.iter().position(|(old, _)| old == name)?;
                Some(old.swap_remove(at).1)
            };

            for (i, name) in plugins.iter().enumerate() {
                let plugin = match new.remove(&i) {
                    Some(plugin) => plugin,
                    None => take_old(name).expect("a running plugin, it was found above"),
                };
                self.plugins.push(plugin);
            }

            for (name, new) in &compiled {
                if plugins.iter().any(|plugin| plugin == name) {
                    continue;
                }
                let plugin = take_old(name).unwrap_or_else(*new);
                if plugin.command_name().is_some() {
                    self.command_plugins.push(plugin);
                    self.command_plugin_names.push(name.to_string());
                }
            }
            self.config_plugins = Some(plugins);
        }

        for i in self.all_plugins() {
            builder = i.configure(builder)?
        }

        match startup_error {
            Some(error) => Err(error),
            None => Ok(builder),
        }
    }

    /// A plugin runs alone now, e.g. an open menu
    pub fn is_modal(&self) -> bool {
        self.plugins
            .iter()
            .chain(self.command_plugins.iter())
            .any(|plugin| plugin.is_modal())
    }

    fn all_plugins(&mut self) -> impl Iterator<Item = &mut Box<dyn Plugin>> {
        self.plugins.iter_mut().chain(self.command_plugins.iter_mut())
    }

    fn modal_plugin(&mut self) -> Option<&mut Box<dyn Plugin>> {
        self.all_plugins().find(|plugin| plugin.is_modal())
    }

    /// The list of a modal plugin isn't left behind for the others, and the other way around
    fn update_modal(&mut self, egui_ctx: &Context) {
        let is_modal = self.modal_plugin().is_some();
        if is_modal != self.was_modal {
            self.was_modal = is_modal;
            ListState::clear(egui_ctx);
        }
    }

    /// The plugin of `vonalc <name>`
    fn command_plugin(&mut self, name: &str) -> Option<&mut Box<dyn Plugin>> {
        // vonal's own plugins first: a WebAssembly plugin can't take their commands
        let compiled: Vec<&str> = compiled_plugins().iter().map(|(name, _)| *name).collect();
        let listed = self.config_plugins.iter().flatten();
        let names = self.plugins.iter().zip(listed).map(|(_, name)| name);
        let is_compiled: Vec<bool> = names
            .chain(&self.command_plugin_names)
            .map(|name| compiled.contains(&name.as_str()))
            .collect();
        self.all_plugins()
            .enumerate()
            .filter(|(_, plugin)| plugin.command_name() == Some(name))
            .min_by_key(|(i, _)| !is_compiled.get(*i).copied().unwrap_or(true))
            .map(|(_, plugin)| plugin)
    }

    /// The candidates for the last of the words of `vonalc`: the commands of
    /// the plugins, or the arguments of one
    pub fn complete(&mut self, words: &[String]) -> Vec<(String, String)> {
        match words {
            [] | [_] => self
                .all_plugins()
                .filter_map(|plugin| plugin.command_name())
                .map(|name| (name.to_string(), "plugin command".to_string()))
                .collect(),
            [name, args @ ..] => self.command_plugin(name).map_or(Vec::new(), |plugin| plugin.complete(args)),
        }
    }

    /// Runs `vonalc <name> [args…]`
    pub fn run_command(
        &mut self,
        name: &str,
        args: Vec<String>,
        stdin: Option<String>,
        client: PluginClient,
        ctx: &mut CommandContext<'_>,
    ) {
        match self.command_plugin(name) {
            Some(plugin) => plugin.run_command(args, stdin, client, ctx),
            None => client.reply(PluginOutput::error(format!(
                "vonalc: unknown command \"{name}\". It's not a command of vonal, \
                 nor of a plugin in plugins of the config or vonal is compiled with."
            ))),
        }
    }

    pub fn window_hidden(&mut self, ctx: &mut CommandContext<'_>) {
        for plugin in self.all_plugins() {
            plugin.window_hidden(ctx);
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
            ctx.break_flow();
            self.update_modal(ctx.egui_ctx);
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

#[cfg(test)]
mod tests {
    use std::{io::Read, os::unix::net::UnixStream};

    use super::*;
    use crate::common::{PluginReply, EXIT_ERROR};

    /// Answers `vonalc echo [args…]` with the arguments
    struct Echo;
    impl Plugin for Echo {
        fn search(&mut self, _ui: &mut Ui, _ctx: &mut PluginContext<'_>) {}
        fn command_name(&self) -> Option<&str> {
            Some("echo")
        }
        fn run_command(
            &mut self,
            args: Vec<String>,
            _stdin: Option<String>,
            client: PluginClient,
            ctx: &mut CommandContext<'_>,
        ) {
            *ctx.query = "echoed".into();
            ctx.show_window();
            client.reply(PluginOutput::stdout(args.join(" ")));
        }
    }

    /// Runs the command, and returns the reply and whether the window was asked for
    fn run(manager: &mut PluginManager, name: &str, args: &[&str]) -> (PluginReply, bool) {
        let (mut stream, daemon) = UnixStream::pair().unwrap();
        let mut query = String::new();
        let mut ctx = CommandContext::new(&mut query);
        let args = args.iter().map(|arg| arg.to_string()).collect();
        manager.run_command(name, args, None, PluginClient::new(daemon), &mut ctx);
        let wants_window = ctx.wants_window();
        (bincode::deserialize_from(&mut stream).unwrap(), wants_window)
    }

    #[test]
    fn routes_commands_by_name() {
        let mut manager = PluginManager::new();
        manager.plugins.push(Box::new(Echo));
        let (reply, wants_window) = run(&mut manager, "echo", &["a", "b"]);
        assert_eq!(reply, PluginReply::Output(PluginOutput::stdout("a b".into())));
        assert!(wants_window);
    }

    #[cfg(feature = "menu_plugin")]
    #[test]
    fn completes_the_commands_and_their_arguments() {
        let mut manager = PluginManager::new();
        manager.plugins.push(Box::new(Echo));
        manager.plugins.push(Box::new(menu::Menu::new()));
        let words = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        let names: Vec<String> = manager.complete(&words(&[""])).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["echo", "menu"]);
        let options = manager.complete(&words(&["menu", "--"]));
        assert!(options.contains(&("--multi".into(), "pick several items".into())), "{options:?}");
        assert!(manager.complete(&words(&["echo", ""])).is_empty());
        assert!(manager.complete(&words(&["nope", ""])).is_empty());
    }

    #[test]
    fn unknown_command() {
        let mut manager = PluginManager::new();
        manager.plugins.push(Box::new(Echo));
        let (reply, wants_window) = run(&mut manager, "nope", &[]);
        let PluginReply::Output(output) = reply else {
            panic!("expected an output");
        };
        assert_eq!(output.exit_code, EXIT_ERROR);
        assert!(output.stderr.contains("\"nope\""));
        assert!(!wants_window);
    }

    #[cfg(feature = "menu_plugin")]
    #[test]
    fn commands_work_without_the_plugin_in_the_config() {
        // a config written before the menu existed
        let mut builder = ConfigBuilder::default();
        builder.set("plugins", Vec::<String>::new());
        let mut manager = PluginManager::new();
        manager.configure(builder).unwrap();
        assert!(manager.plugins.is_empty());

        let (reply, _) = run(&mut manager, "menu", &["--help"]);
        let PluginReply::Output(output) = reply else {
            panic!("expected an output");
        };
        assert_eq!(output.exit_code, 0);
        assert!(output.stdout.starts_with("Usage: vonalc menu"));
        // the items are read from the client as they come
        assert_eq!(run(&mut manager, "menu", &[]).0, PluginReply::StreamStdin);
    }

    #[cfg(feature = "menu_plugin")]
    #[test]
    fn an_open_menu_stays_when_the_plugins_change() {
        let configure = |manager: &mut PluginManager, plugins: &[&str]| {
            let mut builder = ConfigBuilder::default();
            let plugins: Vec<String> = plugins.iter().map(|p| p.to_string()).collect();
            builder.set("plugins", plugins);
            manager.configure(builder).unwrap();
        };
        let mut manager = PluginManager::new();
        configure(&mut manager, &[]);
        let (stream, daemon) = UnixStream::pair().unwrap();
        let mut query = String::new();
        let mut ctx = CommandContext::new(&mut query);
        let args = vec!["--".to_string(), "a".to_string(), "b".to_string()];
        manager.run_command("menu", args, None, PluginClient::new(daemon), &mut ctx);
        assert!(manager.is_modal());

        // listed now, then not again: the same menu all along
        configure(&mut manager, &["menu_plugin"]);
        assert!(manager.is_modal());
        configure(&mut manager, &[]);
        assert!(manager.is_modal());
        // and the script still waits for its answer
        stream.set_nonblocking(true).unwrap();
        let mut buffer = [0; 1];
        let error = (&stream).read(&mut buffer).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
    }

    #[cfg(feature = "menu_plugin")]
    #[test]
    fn an_unknown_plugin_changes_nothing() {
        let configure = |manager: &mut PluginManager, plugins: &[&str]| {
            let mut builder = ConfigBuilder::default();
            let plugins: Vec<String> = plugins.iter().map(|p| p.to_string()).collect();
            builder.set("plugins", plugins);
            manager.configure(builder).map(|_| ())
        };
        let mut manager = PluginManager::new();
        configure(&mut manager, &["menu_plugin", "menu_plugin"]).unwrap();
        assert_eq!(manager.plugins.len(), 2);
        let (_stream, daemon) = UnixStream::pair().unwrap();
        let mut query = String::new();
        let mut ctx = CommandContext::new(&mut query);
        let args = vec!["--".to_string(), "a".to_string()];
        manager.run_command("menu", args, None, PluginClient::new(daemon), &mut ctx);
        assert!(manager.is_modal());

        let Err(ConfigError::BadEntryError { message: Some(message), .. }) =
            configure(&mut manager, &["no_such_plugin", "menu_plugin"])
        else {
            panic!("expected an error about the unknown plugin");
        };
        assert!(message.contains("\"no_such_plugin\""), "{message}");
        // the menu is still open, and the list is the old one
        assert!(manager.is_modal());
        assert_eq!(manager.plugins.len(), 2);
        assert_eq!(
            manager.config_plugins,
            Some(vec!["menu_plugin".to_string(), "menu_plugin".to_string()])
        );
        // fixed: the open menu is kept
        configure(&mut manager, &["menu_plugin"]).unwrap();
        assert!(manager.is_modal());
        assert_eq!(manager.plugins.len(), 1);
    }

    #[cfg(feature = "menu_plugin")]
    #[test]
    fn the_known_plugins_start_with_a_wrong_list() {
        let mut builder = ConfigBuilder::default();
        builder.set("plugins", vec!["no_such_plugin".to_string(), "menu_plugin".to_string()]);
        let mut manager = PluginManager::new();
        assert!(manager.configure(builder.clone()).is_err());
        assert_eq!(manager.config_plugins, Some(vec!["menu_plugin".to_string()]));
        let (reply, _) = run(&mut manager, "menu", &["--help"]);
        let PluginReply::Output(output) = reply else {
            panic!("expected an output");
        };
        assert_eq!(output.exit_code, 0);
        // saved again, still wrong: still an error, nothing changes
        assert!(manager.configure(builder).is_err());
        assert_eq!(manager.plugins.len(), 1);
    }
}
