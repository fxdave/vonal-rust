use egui::{
    epaint::Shadow,
    text::CCursor,
    text_edit::{CCursorRange, TextEditOutput},
    vec2, Color32, FontId, FontSelection, Id, Image, Margin, RichText, Rounding, Stroke, TextEdit,
};
use egui_extras::RetainedImage;
use winit::dpi::{PhysicalPosition, PhysicalSize};

use crate::{
    common::{Caller, Completion},
    config::{ConfigBuilder, ConfigError, Dimension},
    plugins::{CommandContext, PluginClient, PluginContext, PluginManager, Preparation},
    theme::list::ListState,
    windowing::MonitorError,
    GlutinWindowContext,
};

/// The width of the window when it only shows that the monitor wasn't found
const MONITOR_ERROR_WINDOW_WIDTH: u32 = 800;

#[derive(Default)]
pub struct AppConfig {
    pub background: Color32,
    pub scale_factor: f32,
    pub show_mode_indicator: bool,
    pub placeholder: String,
    pub window_width: Dimension,
    pub window_height: Dimension,
    pub auto_set_window_height: bool,
    pub center_window_horizontally: bool,
    pub center_window_vertically: bool,
    pub border_color: Color32,
    pub border_width: f32,
    pub border_radius: f32,
    pub shadow_color: Color32,
    pub shadow_size: f32,
    pub margin: f32,
}

pub struct App {
    pub config: AppConfig,
    pub query: String,
    pub reset_search_input_cursor: bool,
    prompt_icon: RetainedImage,
    plugin_manager: PluginManager,
    config_error: Option<String>,
    plugin_error: Option<String>,
    window_visible: bool,
}

impl App {
    pub fn new() -> Self {
        Self {
            config: AppConfig::default(),
            query: Default::default(),
            prompt_icon: egui_extras::RetainedImage::from_svg_bytes(
                "./assets/right.svg",
                include_bytes!("./assets/right.svg"),
            )
            .unwrap(),
            plugin_manager: PluginManager::new(),
            config_error: None,
            plugin_error: None,
            reset_search_input_cursor: false,
            window_visible: false,
        }
    }
}

pub const SEARCH_INPUT_ID: &str = "#search_input";

impl App {
    #[allow(clippy::cast_possible_truncation)]
    #[allow(clippy::cast_sign_loss)]
    pub fn update(&mut self, ctx: &egui::Context, gl_window: &GlutinWindowContext) {
        gl_window.reset_size();

        let focused_monitor = match gl_window.get_focused_monitor() {
            Ok(monitor) => Ok(monitor),
            Err(MonitorError::NotKnownYet) => {
                // check again soon, the size is set once the monitor is known
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                Err(None)
            }
            Err(MonitorError::Failed(message)) => Err(Some(format!(
                "Couldn't find the current monitor. {message}"
            ))),
        };
        let monitor_error = focused_monitor.as_ref().err().cloned().flatten();
        let focused_monitor = focused_monitor.ok();

        // Set wallpaper
        let error = self.shown_error();
        let frame = egui::containers::Frame {
            fill: if error.is_some() || monitor_error.is_some() {
                Color32::RED
            } else {
                self.config.background
            },
            rounding: Rounding {
                nw: self.config.border_radius,
                ne: self.config.border_radius,
                sw: self.config.border_radius,
                se: self.config.border_radius,
            },
            stroke: Stroke {
                color: self.config.border_color,
                width: self.config.border_width,
            },
            outer_margin: Margin {
                left: (self.config.border_width / 2.).max(self.config.shadow_size)
                    + self.config.margin,
                right: (self.config.border_width / 2.).max(self.config.shadow_size)
                    + self.config.margin,
                top: (self.config.border_width / 2.).max(self.config.shadow_size)
                    + self.config.margin,
                bottom: (self.config.border_width / 2.).max(self.config.shadow_size)
                    + self.config.margin,
            },
            inner_margin: Margin {
                left: self.config.border_width / 2.,
                right: self.config.border_width / 2.,
                top: self.config.border_width / 2.,
                bottom: self.config.border_width / 2.,
            },
            shadow: Shadow {
                color: self.config.shadow_color,
                extrusion: self.config.shadow_size,
            },
        };

        // Empty search bar / exit on escape
        self.handle_escape(ctx, gl_window);

        // Notify plugins before render
        let preparation = self.plugin_manager.before_search(&mut PluginContext::new(
            &mut self.query,
            gl_window,
            ctx,
        ));

        // render window
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            if let Some(monitor) = focused_monitor.as_ref() {
                let monitor_height = monitor.size().height;
                let monitor_width = monitor.size().width;
                let width = self.config.window_width.get_points(monitor_width as f64) as u32;
                let height = self.config.window_height.get_points(monitor_height as f64) as u32;
                ui.set_max_size(vec2(
                    width as f32 / ctx.pixels_per_point()
                        - self.config.border_width.max(self.config.shadow_size)
                            * ctx.pixels_per_point()
                            * 4.
                        - self.config.margin * ctx.pixels_per_point() * 2.0,
                    height as f32 / ctx.pixels_per_point(),
                ));
            }

            if let Some(error) = monitor_error.as_ref() {
                self.render_error_screen(ui, error);
            } else if let Some(error) = error.as_ref() {
                self.render_error_screen(ui, error);
            } else {
                self.render_search_screen(ctx, ui, gl_window, &preparation);
            }

            if let Some(monitor) = focused_monitor.as_ref() {
                let real_height = ui.cursor().min.y * ctx.pixels_per_point();
                let monitor_height = monitor.size().height;
                let monitor_width = monitor.size().width;
                let width = self.config.window_width.get_points(monitor_width as f64) as u32;
                let height = self.config.window_height.get_points(monitor_height as f64) as u32;
                let old_position = gl_window.window().outer_position().unwrap_or_default();
                let new_position = PhysicalPosition::new(
                    if self.config.center_window_horizontally {
                        monitor.position().x as u32 + monitor_width / 2 - width / 2
                    } else {
                        monitor.position().x as u32
                    } as i32,
                    if self.config.center_window_vertically {
                        monitor.position().y as u32 + monitor_height / 2 - height / 2
                    } else {
                        monitor.position().y as u32
                    } as i32,
                );

                if old_position != new_position {
                    gl_window.window().set_outer_position(new_position);
                }

                let height = if self.config.auto_set_window_height {
                    real_height as u32
                } else {
                    height
                } + ((self.config.border_width).max(self.config.shadow_size)
                    * ctx.pixels_per_point()) as u32;
                gl_window.set_size(PhysicalSize { width, height });
            } else if monitor_error.is_some() {
                // there's no monitor to size the window to, but the error has to be readable
                let height = ui.cursor().min.y * ctx.pixels_per_point()
                    + (self.config.border_width).max(self.config.shadow_size)
                        * ctx.pixels_per_point();
                gl_window.set_size(PhysicalSize {
                    width: MONITOR_ERROR_WINDOW_WIDTH,
                    height: height as u32,
                });
            }
        });
    }

    #[must_use = "the plugin may want the window to be shown"]
    pub fn run_plugin_command(
        &mut self,
        name: &str,
        args: Vec<String>,
        stdin: Option<String>,
        client: PluginClient,
        caller: Caller,
    ) -> bool {
        let mut ctx = CommandContext::new(&mut self.query);
        ctx.caller = caller;
        self.plugin_manager.run_command(name, args, stdin, client, &mut ctx);
        ctx.wants_window()
    }

    pub fn complete_last_word(&mut self, words: &[String], cwd: Option<&str>) -> Vec<Completion> {
        self.plugin_manager.complete_last_word(words, cwd)
    }

    pub fn set_window_visible(&mut self, visible: bool) {
        if self.window_visible && !visible {
            self.plugin_manager.window_hidden(&mut CommandContext::new(&mut self.query));
        }
        self.window_visible = visible;
    }

    pub fn set_config_error(&mut self, error: Option<String>) {
        self.config_error = error;
    }

    /// A plugin which waits for the user, e.g. a menu, can still be answered:
    /// the error is shown after it.
    fn shown_error(&self) -> Option<String> {
        if self.plugin_manager.is_modal() {
            return None;
        }
        self.config_error.clone().or_else(|| self.plugin_error.clone())
    }

    pub fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        self.config.show_mode_indicator = builder.get_or_create("show_mode_indicator", true)?;
        self.config.placeholder =
            builder.get_or_create("placeholder", "Search something ...".to_string())?;

        builder.group("window", |builder| {
            self.config.scale_factor = builder.get_or_create("scale_factor", 1.0)?;

            builder.group("geometry", |builder| {
                self.config.window_width =
                    builder.get_or_create("width", Dimension::Percentage(1.0))?;
                self.config.window_height =
                    builder.get_or_create("height", Dimension::Point(300.0))?;
                self.config.auto_set_window_height =
                    builder.get_or_create("auto_set_height", true)?;
                self.config.center_window_horizontally =
                    builder.get_or_create("center_horizontally", false)?;
                self.config.center_window_vertically =
                    builder.get_or_create("center_vertically", false)?;
                self.config.margin = builder.get_or_create("margin", 0.)?;

                Ok(())
            })?;

            builder.group("decoration", |builder| {
                self.config.background =
                    builder.get_or_create("background", Color32::from_rgb(6, 9, 12))?;

                // border
                self.config.border_color =
                    builder.get_or_create("border_color", Color32::from_gray(60))?;
                self.config.border_width = builder.get_or_create("border_width", 1.)?;
                self.config.border_radius = builder.get_or_create("border_radius", 10.)?;

                //shadow
                self.config.shadow_size = builder.get_or_create("shadow_size", 13.)?;
                self.config.shadow_color =
                    builder.get_or_create("shadow_color", Color32::from_black_alpha(100))?;
                Ok(())
            })?;
            Ok(())
        })?;

        self.plugin_manager.configure(builder)
    }

    fn render_search_screen(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        gl_window: &GlutinWindowContext,
        preparation: &Preparation,
    ) {
        ui.horizontal_top(|ui| {
            self.render_mode_indicator_icon(ui);
            self.render_search_bar(ui, preparation);
        });
        // Let plugins render their results
        let post_operation = self
            .plugin_manager
            .search(ui, &mut PluginContext::new(&mut self.query, gl_window, ctx));

        self.plugin_error = post_operation.error;
    }

    fn render_error_screen(&self, ui: &mut egui::Ui, error: &String) {
        ui.add_space(15.);
        egui::Frame::none().inner_margin(egui::Margin::symmetric(15., 0.)).show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(error)
                        .color(Color32::WHITE)
                        .font(FontId::proportional(20.)),
                )
                .wrap(true),
            );
        });
        ui.add_space(15.);
    }

    fn render_search_bar(&mut self, ui: &mut egui::Ui, preparation: &Preparation) {
        let disable_cursor = preparation.disable_cursor || ListState::get_disable_cursor(ui.ctx());
        if preparation.move_cursor_to_end {
            self.reset_search_input_cursor = true;
        }
        let placeholder = preparation
            .placeholder
            .as_ref()
            .unwrap_or(&self.config.placeholder);
        let TextEditOutput {
            mut state,
            response,
            ..
        } = TextEdit::singleline(&mut self.query)
            .interactive(!disable_cursor)
            .id(Id::new(SEARCH_INPUT_ID))
            .frame(false)
            .hint_text(placeholder)
            .password(preparation.mask_query)
            .font(FontSelection::FontId(FontId::proportional(20.)))
            .margin(vec2(0., 15.))
            .desired_width(f32::INFINITY)
            .show(ui);

        if self.reset_search_input_cursor {
            // Create a new selection range
            let min = CCursor::new(self.query.len());
            let max = CCursor::new(self.query.len());
            let new_range = CCursorRange::two(min, max);
            state.set_ccursor_range(Some(new_range));
            state.store(ui.ctx(), response.id);
            self.reset_search_input_cursor = false;
        }

        if !crate::theme::is_focus_kept(ui.ctx()) {
            ui.memory_mut(|memory| {
                memory.request_focus(Id::new(SEARCH_INPUT_ID));
            })
        }
    }

    fn render_mode_indicator_icon(&mut self, ui: &mut egui::Ui) {
        if !self.config.show_mode_indicator {
            ui.add_space(15.);
            return;
        }

        let size = self.prompt_icon.size_vec2();
        ui.add_sized(
            [50., 50.],
            Image::new(
                self.prompt_icon.texture_id(ui.ctx()),
                vec2(size.x * 15. / size.y, 15.),
            ),
        );
    }

    fn handle_escape(&mut self, ctx: &egui::Context, window: &GlutinWindowContext) {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.query.is_empty() {
                window.set_visible(false);
            }
            self.query = String::new();
        }
    }
}

#[cfg(all(test, feature = "plugin_host"))]
mod tests {
    use super::*;
    use crate::plugins::{is_compiled_plugin, is_valid_plugin_name};

    #[test]
    fn plugins_cant_have_the_name_of_a_setting() {
        let mut builder = ConfigBuilder::default();
        builder.set("plugins", Vec::<String>::new());
        let configured = App::new().configure(builder).unwrap();
        assert!(configured.names().any(|name| name == "window"));
        for name in configured.names().filter(|name| !is_compiled_plugin(name)) {
            assert!(!is_valid_plugin_name(name), "{name} is missing from RESERVED_NAMES");
        }
    }
}
