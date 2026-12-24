use egui::{Context, Ui};

use super::{registry, CommandContext, Plugin, PluginClient, PluginContext, PluginFlowControl};
use crate::{
    common::{Completion, PluginOutput},
    config::{ConfigBuilder, ConfigError},
    theme::list::ListState,
};

#[cfg(test)]
mod tests;

struct NamedPlugin {
    name: String,
    plugin: Box<dyn Plugin>,
}

#[derive(Default)]
pub struct PluginManager {
    listed_plugins: Vec<NamedPlugin>,
    /// Compiled in but not in `plugins` of the config, which may be older
    /// than them. They only get their commands.
    unlisted_command_plugins: Vec<NamedPlugin>,
    is_configured: bool,
    flow_broke_at: usize,
    was_modal: bool,
}

impl PluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// With an unknown plugin in the list, the running plugins stay as they
    /// are. When vonal starts nothing runs yet, so the known ones are started:
    /// e.g. `vonalc menu` works while the config is wrong.
    pub fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        let default_names: Vec<String> = registry::compiled_names().map(str::to_string).collect();
        let mut names = builder.get_or_create("plugins", default_names)?;
        let mut error = None;
        if !self.is_configured || self.listed_names() != names {
            let is_known = |name: &str| self.is_running(name) || registry::exists(name);
            if let Some(unknown) = names.iter().find(|name| !is_known(name)) {
                error = Some(registry::unknown_plugin_error(unknown));
                if self.is_configured {
                    return Err(registry::unknown_plugin_error(unknown));
                }
                names.retain(|name| is_known(name));
            }
            self.start_and_stop_plugins(&names);
            self.is_configured = true;
        }
        for plugin in self.all_plugins() {
            builder = plugin.configure(builder)?;
        }
        error.map_or(Ok(builder), Err)
    }

    /// The plugins which stay keep their state, e.g. an open menu isn't cancelled
    fn start_and_stop_plugins(&mut self, names: &[String]) {
        let mut running = std::mem::take(&mut self.listed_plugins);
        running.append(&mut self.unlisted_command_plugins);
        let mut keep_or_start = |name: &str| match running.iter().position(|plugin| plugin.name == name) {
            Some(at) => Some(running.remove(at)),
            None => Some(NamedPlugin {
                name: name.to_string(),
                plugin: registry::create(name)?,
            }),
        };
        self.listed_plugins = names.iter().filter_map(|name| keep_or_start(name)).collect();
        self.unlisted_command_plugins = registry::compiled_names()
            .filter(|compiled| !names.iter().any(|name| name == compiled))
            .filter_map(keep_or_start)
            .filter(|plugin| plugin.plugin.command_name().is_some())
            .collect();
    }

    fn listed_names(&self) -> Vec<&str> {
        self.listed_plugins.iter().map(|plugin| plugin.name.as_str()).collect()
    }

    fn named_plugins(&self) -> impl Iterator<Item = &NamedPlugin> {
        self.listed_plugins.iter().chain(&self.unlisted_command_plugins)
    }

    fn is_running(&self, name: &str) -> bool {
        self.named_plugins().any(|plugin| plugin.name == name)
    }

    pub fn is_modal(&self) -> bool {
        self.named_plugins().any(|plugin| plugin.plugin.is_modal())
    }

    fn all_plugins(&mut self) -> impl Iterator<Item = &mut Box<dyn Plugin>> {
        self.listed_plugins
            .iter_mut()
            .chain(&mut self.unlisted_command_plugins)
            .map(|plugin| &mut plugin.plugin)
    }

    fn modal_plugin(&mut self) -> Option<&mut Box<dyn Plugin>> {
        self.all_plugins().find(|plugin| plugin.is_modal())
    }

    fn clear_list_when_modality_changes(&mut self, egui_ctx: &Context) {
        let is_modal = self.is_modal();
        if is_modal != self.was_modal {
            self.was_modal = is_modal;
            ListState::clear(egui_ctx);
        }
    }

    /// A WebAssembly plugin can't take the command of a compiled one
    fn plugin_with_command(&mut self, command: &str) -> Option<&mut Box<dyn Plugin>> {
        self.listed_plugins
            .iter_mut()
            .chain(&mut self.unlisted_command_plugins)
            .filter(|plugin| plugin.plugin.command_name() == Some(command))
            .min_by_key(|plugin| !registry::is_compiled(&plugin.name))
            .map(|plugin| &mut plugin.plugin)
    }

    pub fn complete_last_word(&mut self, words: &[String], cwd: Option<&str>) -> Vec<Completion> {
        match words {
            [] | [_] => self
                .named_plugins()
                .filter_map(|plugin| plugin.plugin.command_name())
                .map(|command| Completion::new(command, "plugin command"))
                .collect(),
            [command, args @ ..] => match self.plugin_with_command(command) {
                Some(plugin) => plugin.complete_last_argument(args, cwd),
                None => Vec::new(),
            },
        }
    }

    pub fn run_command(
        &mut self,
        name: &str,
        args: Vec<String>,
        stdin: Option<String>,
        client: PluginClient,
        ctx: &mut CommandContext<'_>,
    ) {
        match self.plugin_with_command(name) {
            Some(plugin) => plugin.run_command(args, stdin, client, ctx),
            None => client.reply(PluginOutput::error(format!(
                "vonalc: unknown command \"{name}\", neither vonal nor its running plugins have it"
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

                for (i, plugin) in self.listed_plugins.iter_mut().enumerate() {
                    plugin.plugin.search(ui, ctx);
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
        self.clear_list_when_modality_changes(ctx.egui_ctx);
        if let Some(plugin) = self.modal_plugin() {
            plugin.before_search(ctx);
            ctx.break_flow();
            self.clear_list_when_modality_changes(ctx.egui_ctx);
        } else {
            for plugin in &mut self.listed_plugins {
                plugin.plugin.before_search(ctx);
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
    pub placeholder: Option<String>,
    pub mask_query: bool,
    pub move_cursor_to_end: bool,
}

pub struct PostOperation {
    pub error: Option<String>,
}
