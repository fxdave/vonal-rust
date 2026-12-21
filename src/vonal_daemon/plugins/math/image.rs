//! "Copy image": a live preview of the image next to its settings.
//!
//! The preview is made the same way as the copied image (see
//! utils/screenshot.rs), only smaller, so it shows exactly what is copied.

use egui::{
    plot::{Corner, Legend, Plot},
    pos2, vec2, Color32, Rect, RichText, Sense, TextureHandle, TextureOptions, Ui, Visuals,
};
use std::sync::Arc;

use super::{add_lines, fit_height, row_title, Graph, GraphView};
use crate::{
    theme::list::List,
    utils::screenshot::{self, ImageRequest, ImageTarget},
};

/// Images are laid out this wide in points, whatever their size in pixels,
/// so text and lines look the same in every size
const LAYOUT_WIDTH: f32 = 960.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    /// like the graph in the window
    Window,
    Ratio(u32, u32),
}

const SHAPES: [(&str, Shape); 5] = [
    ("As window", Shape::Window),
    ("16:9", Shape::Ratio(16, 9)),
    ("4:3", Shape::Ratio(4, 3)),
    ("3:2", Shape::Ratio(3, 2)),
    ("1:1", Shape::Ratio(1, 1)),
];
const WIDTHS: [u32; 4] = [1280, 1920, 2560, 3840];
const LINE_WIDTHS: [(&str, f32); 3] = [("Thin", 1.25), ("Normal", 2.0), ("Thick", 3.5)];

/// Colors of the equations on a light background, darker than the dark theme's
const LIGHT_COLORS: [Color32; 8] = [
    Color32::from_rgb(31, 119, 180),
    Color32::from_rgb(230, 100, 10),
    Color32::from_rgb(44, 160, 44),
    Color32::from_rgb(214, 39, 40),
    Color32::from_rgb(148, 103, 189),
    Color32::from_rgb(140, 86, 75),
    Color32::from_rgb(200, 80, 170),
    Color32::from_rgb(90, 90, 90),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ImageSettings {
    pub shape: Shape,
    /// in pixels
    pub width: u32,
    pub light: bool,
    pub transparent: bool,
    pub line_width: f32,
    pub legend: bool,
    pub grid: bool,
    pub title: bool,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            shape: Shape::Ratio(16, 9),
            width: 1920,
            light: false,
            transparent: false,
            line_width: 2.0,
            legend: true,
            grid: true,
            title: false,
        }
    }
}

impl ImageSettings {
    /// Width / height, `window` is the aspect of the graph in the window
    fn aspect(&self, window: f32) -> f32 {
        match self.shape {
            Shape::Window => window,
            Shape::Ratio(w, h) => w as f32 / h as f32,
        }
    }

    /// In pixels
    pub fn size(&self, window: f32) -> [u32; 2] {
        let height = (self.width as f32 / self.aspect(window)).round().max(1.0);
        [self.width, height as u32]
    }
}

pub enum ImageAction {
    Copy,
    Back,
}

/// The copy mode of a graph. The graph is kept as it was when it started.
pub struct ImageMode {
    pub settings: ImageSettings,
    graphs: Arc<Vec<Graph>>,
    view: GraphView,
    title: String,
    preview: Option<TextureHandle>,
    /// what the last preview was asked for, to ask again when it changes
    requested: Option<(ImageSettings, [u32; 2])>,
}

impl ImageMode {
    pub fn new(
        graphs: Vec<Graph>,
        view: GraphView,
        title: String,
        settings: ImageSettings,
    ) -> Self {
        Self {
            settings,
            graphs: Arc::new(graphs),
            view,
            title,
            preview: None,
            requested: None,
        }
    }

    fn window_aspect(&self) -> f32 {
        self.view.rect.width() / self.view.rect.height().max(1.0)
    }

    pub fn size(&self) -> [u32; 2] {
        self.settings.size(self.window_aspect())
    }

    /// Asks for the image in `size` pixels
    pub fn request(&self, ui: &Ui, target: ImageTarget, size: [u32; 2]) {
        let settings = self.settings;
        let visuals = if settings.light {
            Visuals::light()
        } else {
            Visuals::dark()
        };
        let background = if settings.transparent {
            Color32::TRANSPARENT
        } else {
            visuals.extreme_bg_color
        };
        screenshot::request_image(
            ui.ctx(),
            ImageRequest {
                size,
                pixels_per_point: size[0] as f32 / LAYOUT_WIDTH,
                visuals,
                background,
                target,
                draw: draw(self.graphs.clone(), self.view, settings, self.title.clone()),
            },
        );
    }

    /// The preview and the settings. `height` is the most the preview can have.
    pub fn show(&mut self, ui: &mut Ui, height: f32) -> Option<ImageAction> {
        if let Some(image) = screenshot::take_preview(ui.ctx()) {
            match &mut self.preview {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    let texture =
                        ui.ctx()
                            .load_texture("math_image_preview", image, TextureOptions::LINEAR);
                    self.preview = Some(texture);
                }
            }
        }

        // the preview has the shape of the image, at most this big
        let [width_px, height_px] = self.size();
        let aspect = width_px as f32 / height_px as f32;
        let max_width = (ui.available_width() * 0.6).max(100.0);
        let mut size = vec2(height * aspect, height);
        if size.x > max_width {
            size = vec2(max_width, max_width / aspect);
        }
        let pixels_per_point = ui.ctx().pixels_per_point();
        let preview_px = [
            (size.x * pixels_per_point).round().max(1.0) as u32,
            (size.y * pixels_per_point).round().max(1.0) as u32,
        ];
        if self.requested != Some((self.settings, preview_px)) {
            self.request(ui, ImageTarget::Preview, preview_px);
            self.requested = Some((self.settings, preview_px));
        }

        let mut action = None;
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            if self.settings.transparent {
                checkerboard(ui, rect);
            }
            if let Some(texture) = &self.preview {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
            }
            ui.add_space(16.0);
            ui.vertical(|ui| action = self.show_settings(ui));
        });
        action
    }

    fn show_settings(&mut self, ui: &mut Ui) -> Option<ImageAction> {
        let mut settings = self.settings;
        let has_legend = self.graphs.len() > 1;
        let [width, height] = self.size();
        let mut action = None;
        ui.add(
            List::new()
                .with_initally_selected_row(-1)
                .with_builder(|ui| {
                    ui.row(|ui| {
                        row_title(ui, "Shape");
                        for (name, shape) in SHAPES {
                            if ui.choice(name, settings.shape == shape).activated {
                                settings.shape = shape;
                            }
                        }
                    });
                    ui.row(|ui| {
                        row_title(ui, "Width");
                        for width in WIDTHS {
                            if ui
                                .choice(&format!("{width}"), settings.width == width)
                                .activated
                            {
                                settings.width = width;
                            }
                        }
                    });
                    ui.row(|ui| {
                        row_title(ui, "Theme");
                        if ui.choice("Dark", !settings.light).activated {
                            settings.light = false;
                        }
                        if ui.choice("Light", settings.light).activated {
                            settings.light = true;
                        }
                    });
                    ui.row(|ui| {
                        row_title(ui, "Background");
                        if ui.choice("Solid", !settings.transparent).activated {
                            settings.transparent = false;
                        }
                        if ui.choice("Transparent", settings.transparent).activated {
                            settings.transparent = true;
                        }
                    });
                    ui.row(|ui| {
                        row_title(ui, "Lines");
                        for (name, line_width) in LINE_WIDTHS {
                            if ui.choice(name, settings.line_width == line_width).activated {
                                settings.line_width = line_width;
                            }
                        }
                    });
                    ui.row(|ui| {
                        row_title(ui, "Show");
                        if ui.choice("Title", settings.title).activated {
                            settings.title = !settings.title;
                        }
                        if ui.choice("Grid", settings.grid).activated {
                            settings.grid = !settings.grid;
                        }
                        if has_legend && ui.choice("Legend", settings.legend).activated {
                            settings.legend = !settings.legend;
                        }
                    });
                    ui.row(|ui| {
                        row_title(ui, "");
                        if ui
                            .secondary_action(&format!("Copy {width}×{height}"))
                            .activated
                        {
                            action = Some(ImageAction::Copy);
                        }
                        if ui.secondary_action("Back").activated {
                            action = Some(ImageAction::Back);
                        }
                    });
                }),
        );
        self.settings = settings;
        action
    }
}

/// Gray squares behind a see-through preview
fn checkerboard(ui: &Ui, rect: Rect) {
    const SQUARE: f32 = 8.0;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::from_gray(60));
    let columns = (rect.width() / SQUARE).ceil() as i32;
    let rows = (rect.height() / SQUARE).ceil() as i32;
    for row in 0..rows {
        for column in (row % 2..columns).step_by(2) {
            let min = rect.min + vec2(column as f32, row as f32) * SQUARE;
            painter.rect_filled(
                Rect::from_min_size(min, vec2(SQUARE, SQUARE)),
                0.0,
                Color32::from_gray(90),
            );
        }
    }
}

/// Draws the graph for an image, with the view it had in the window
fn draw(
    graphs: Arc<Vec<Graph>>,
    view: GraphView,
    settings: ImageSettings,
    title: String,
) -> Arc<dyn Fn(&mut Ui) + Send + Sync> {
    Arc::new(move |ui: &mut Ui| {
        if settings.title {
            ui.vertical_centered(|ui| ui.label(RichText::new(&title).size(22.0).strong()));
            ui.add_space(6.0);
        }
        let mut plot = Plot::new("math_graph_image")
            .width(ui.available_width())
            .height(ui.available_height())
            .allow_drag(false)
            .allow_zoom(false)
            .allow_scroll(false)
            .allow_boxed_zoom(false)
            .allow_double_click_reset(false)
            // no coordinates under the mouse
            .show_x(false)
            .show_y(false)
            .show_axes([settings.grid; 2])
            .show_background(!settings.transparent);
        if view.keep_aspect {
            plot = plot.data_aspect(1.0);
        }
        let named = settings.legend && graphs.len() > 1;
        if named {
            plot = plot.legend(Legend::default().position(Corner::LeftTop));
        }
        let bounds = if view.keep_aspect {
            // the window is wide, so its view is too: the image keeps its height
            // and gets as wide as its own shape
            fit_height(view.bounds, ui.available_width() / ui.available_height())
        } else {
            view.bounds
        };
        let colors: &[Color32] = if settings.light {
            &LIGHT_COLORS
        } else {
            &super::COLORS
        };
        plot.show(ui, |plot_ui| {
            plot_ui.set_plot_bounds(bounds);
            add_lines(plot_ui, &graphs, colors, settings.line_width, named);
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_the_shape() {
        let mut settings = ImageSettings::default();
        assert_eq!(settings.size(5.0), [1920, 1080]);
        settings.shape = Shape::Ratio(1, 1);
        settings.width = 1280;
        assert_eq!(settings.size(5.0), [1280, 1280]);
        settings.shape = Shape::Window;
        assert_eq!(settings.size(4.0), [1280, 320]);
    }
}
