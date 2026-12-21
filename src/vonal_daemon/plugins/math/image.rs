//! "Copy image": a live preview of the image next to its settings.
//!
//! The preview is made the same way as the copied image (see
//! utils/screenshot.rs), only smaller, so it shows exactly what is copied.
//! Dragging, scrolling and zooming it moves the image's own view, the camera.
//! Dragging its corner gives the image a custom shape.

use egui::{
    plot::{Corner, Legend, Plot, PlotBounds},
    pos2, vec2, Color32, CursorIcon, Id, Rect, RichText, Sense, Stroke, TextureHandle,
    TextureOptions, Ui, Vec2, Visuals,
};
use std::sync::Arc;

use super::{add_lines, Graph, GraphView, VIEW_LIMIT};
use crate::{
    theme::list::{List, RowUi},
    utils::screenshot::{self, ImageRequest, ImageTarget},
};

/// Images are laid out in this many square points, whatever their shape,
/// like 960×540 for 16:9. A scale gives the pixels for each point, so text
/// and lines look the same at every scale and shape.
const LAYOUT_AREA: f32 = 960.0 * 540.0;

/// The size of an image in points, before it's scaled
fn layout_size(aspect: f32) -> Vec2 {
    vec2((LAYOUT_AREA * aspect).sqrt(), (LAYOUT_AREA / aspect).sqrt())
}

/// The space around the graph in an image, see utils/screenshot.rs
const IMAGE_MARGIN: f32 = 12.0;

/// What an image shows: the middle, and how much one point is on each axis.
/// The plot's own size gives the rest, so a shape never stretches the graph.
/// Images start with the same scale on both axes, 1:1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub center: [f64; 2],
    pub units_per_point: [f64; 2],
}

impl Camera {
    /// The bounds of a plot of `size` points
    pub fn bounds(&self, size: Vec2) -> PlotBounds {
        let [cx, cy] = self.center;
        let [ux, uy] = self.units_per_point;
        let [hw, hh] = [size.x as f64 / 2.0 * ux, size.y as f64 / 2.0 * uy];
        PlotBounds::from_min_max([cx - hw, cy - hh], [cx + hw, cy + hh])
    }

    /// The 1:1 camera which shows all of the window's view in a plot of
    /// `size` points
    pub fn containing(view: &GraphView, size: Vec2) -> Self {
        let bounds = view.bounds;
        let size = size.max(vec2(1.0, 1.0));
        // the bigger of the two, so both fit
        let unit = (bounds.width() / size.x as f64).max(bounds.height() / size.y as f64);
        let [x0, y0] = bounds.min();
        let [x1, y1] = bounds.max();
        Self {
            center: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
            units_per_point: [unit, unit],
        }
        .clamped()
    }

    /// Moved by `delta` points, like dragging a map
    fn dragged(self, delta: Vec2) -> Self {
        let [ux, uy] = self.units_per_point;
        let [cx, cy] = self.center;
        Self {
            center: [cx - delta.x as f64 * ux, cy + delta.y as f64 * uy],
            ..self
        }
        .clamped()
    }

    /// Zoomed in by `factor`, keeping the point `offset` points from the middle
    /// where it is
    fn zoomed(self, factor: f32, offset: Vec2) -> Self {
        let factor = factor as f64;
        let [ux, uy] = self.units_per_point;
        let [cx, cy] = self.center;
        let [ox, oy] = [offset.x as f64 * ux, -offset.y as f64 * uy];
        Self {
            center: [cx + ox - ox / factor, cy + oy - oy / factor],
            units_per_point: [ux / factor, uy / factor],
        }
        .clamped()
    }

    /// Within what egui can draw, see VIEW_LIMIT
    fn clamped(self) -> Self {
        let unit = |u: f64| if u.is_finite() { u.clamp(1e-12, VIEW_LIMIT / 1e4) } else { 1.0 };
        let center = |c: f64| if c.is_finite() { c.clamp(-VIEW_LIMIT / 2.0, VIEW_LIMIT / 2.0) } else { 0.0 };
        Self {
            center: self.center.map(center),
            units_per_point: self.units_per_point.map(unit),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Ratio(u32, u32),
    /// width / height, set by dragging the preview's corner
    Custom(f32),
}

/// The narrowest and the widest a custom shape can be, width / height
const CUSTOM_ASPECTS: (f32, f32) = (0.25, 6.0);

const SHAPES: [(&str, Shape); 4] = [
    ("16:9", Shape::Ratio(16, 9)),
    ("4:3", Shape::Ratio(4, 3)),
    ("3:2", Shape::Ratio(3, 2)),
    ("1:1", Shape::Ratio(1, 1)),
];
/// Pixels for each point of an image, like the DPI of a screen
const SCALES: [u32; 4] = [1, 2, 3, 4];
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
    /// pixels for each point, see `SCALES`
    pub scale: u32,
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
            scale: 2,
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
    /// Width / height
    fn aspect(&self) -> f32 {
        match self.shape {
            Shape::Ratio(w, h) => w as f32 / h as f32,
            Shape::Custom(aspect) => aspect,
        }
    }

    /// In pixels
    pub fn size(&self) -> [u32; 2] {
        let size = layout_size(self.aspect()) * self.scale as f32;
        [size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32]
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
    /// The area the graphs were sampled in
    region: [f64; 4],
    /// The window's graph when the mode started
    view: GraphView,
    /// None until the preview is moved: then it follows the window's view
    camera: Option<Camera>,
    title: String,
    preview: Option<TextureHandle>,
    /// what the last preview was asked for, to ask again when it changes
    requested: Option<(ImageSettings, [u32; 2], Camera, [f64; 4])>,
    /// The preview is dragged, it isn't sampled again meanwhile
    pub is_dragged: bool,
    /// Where the preview was last shown
    pub preview_rect: Rect,
    /// The size the preview's corner was dragged to, in points
    custom_size: Option<Vec2>,
    /// How wide the settings were last time, in points
    settings_width: f32,
}

impl ImageMode {
    pub fn new(
        graphs: Vec<Graph>,
        region: [f64; 4],
        view: GraphView,
        title: String,
        settings: ImageSettings,
    ) -> Self {
        Self {
            settings,
            graphs: Arc::new(graphs),
            region,
            view,
            camera: None,
            title,
            preview: None,
            requested: None,
            is_dragged: false,
            preview_rect: Rect::NOTHING,
            custom_size: None,
            settings_width: 320.0,
        }
    }

    /// Takes graphs sampled again for the camera
    pub fn set_graphs(&mut self, graphs: &[Graph], region: [f64; 4]) {
        if self.region != region {
            self.graphs = Arc::new(graphs.to_vec());
            self.region = region;
        }
    }

    /// About the size of the plot in an image, in points. The title takes a
    /// little of it, which doesn't matter for sampling.
    fn plot_size(&self) -> Vec2 {
        layout_size(self.settings.aspect()) - Vec2::splat(2.0 * IMAGE_MARGIN)
    }

    pub fn camera(&self) -> Camera {
        self.camera
            .unwrap_or_else(|| Camera::containing(&self.view, self.plot_size()))
    }

    /// The area the image shows, as `[x_min, x_max, y_min, y_max]`
    pub fn visible_region(&self) -> [f64; 4] {
        let bounds = self.camera().bounds(self.plot_size());
        let [x0, y0] = bounds.min();
        let [x1, y1] = bounds.max();
        [x0, x1, y0, y1]
    }

    pub fn size(&self) -> [u32; 2] {
        self.settings.size()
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
                pixels_per_point: size[0] as f32 / layout_size(settings.aspect()).x,
                visuals,
                background,
                target,
                draw: draw(self.graphs.clone(), self.camera(), settings, self.title.clone()),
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

        // the preview has the shape of the image, as big as the window lets it
        let max_size = vec2(ui.available_width().max(100.0), height);
        let size = match (self.settings.shape, self.custom_size) {
            // as dragged, while it fits
            (Shape::Custom(aspect), Some(custom)) => fit(aspect, custom.min(max_size)),
            _ => fit(self.settings.aspect(), max_size),
        };
        let pixels_per_point = ui.ctx().pixels_per_point();
        let preview_px = [
            (size.x * pixels_per_point).round().max(1.0) as u32,
            (size.y * pixels_per_point).round().max(1.0) as u32,
        ];
        let key = (self.settings, preview_px, self.camera(), self.region);
        if self.requested != Some(key) {
            self.request(ui, ImageTarget::Preview, preview_px);
            self.requested = Some(key);
        }

        let mut action = None;
        // the settings go next to the preview while they fit, else below it.
        // The preview stays where it is either way, under the dragged corner.
        let beside = ui.available_width() - size.x - SETTINGS_GAP >= self.settings_width;
        let mut settings = |mode: &mut Self, ui: &mut Ui| {
            let response = ui.vertical(|ui| action = mode.show_settings(ui)).response;
            mode.settings_width = response.rect.width();
        };
        if beside {
            ui.horizontal_top(|ui| {
                self.show_preview(ui, size, max_size);
                ui.add_space(SETTINGS_GAP);
                settings(self, ui);
            });
        } else {
            self.show_preview(ui, size, max_size);
            ui.add_space(8.0);
            settings(self, ui);
        }
        action
    }

    /// The preview with its corner, and how to use them
    fn show_preview(&mut self, ui: &mut Ui, size: Vec2, max_size: Vec2) {
        ui.vertical(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            self.preview_rect = rect;
            let response = ui.interact(rect, Id::new("math_image_preview"), Sense::click_and_drag());
            // after the preview: the last one on top gets the drag
            let corner = Rect::from_center_size(rect.max, Vec2::splat(HANDLE_SIZE * 2.0));
            let handle = ui
                .interact(corner, Id::new("math_image_resize"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeNwSe);
            if self.settings.transparent {
                checkerboard(ui, rect);
            }
            if let Some(texture) = &self.preview {
                // at the size it was made for: while the corner is dragged
                // the new one is a frame late, and the old one isn't stretched
                let [w, h] = texture.size();
                let texture_size = vec2(w as f32, h as f32) / ui.ctx().pixels_per_point();
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter_at(rect).image(
                    texture.id(),
                    Rect::from_min_size(rect.min, texture_size),
                    uv,
                    Color32::WHITE,
                );
            }
            paint_handle(ui, rect, handle.hovered() || handle.dragged());
            if handle.dragged() {
                if let Some(pointer) = handle.interact_pointer_pos() {
                    self.resize(rect, custom_size(pointer - rect.min, max_size));
                }
            }
            self.is_dragged = handle.dragged();
            self.handle_input(ui, rect, &response);
            ui.colored_label(
                Color32::from_gray(120),
                "Drag or scroll to move, ctrl+scroll to zoom, double click to reset.\nDrag the corner to change the shape.",
            );
        });
    }

    /// Gives the preview `size`, showing more or less of the graph at the
    /// same scale on the screen, from the same top left corner
    fn resize(&mut self, rect: Rect, size: Vec2) {
        let camera = self.camera();
        let plot = self.plot_size();
        let left = camera.center[0] - plot.x as f64 / 2.0 * camera.units_per_point[0];
        let top = camera.center[1] + plot.y as f64 / 2.0 * camera.units_per_point[1];
        // image points for each point of the preview, before and after
        let before = layout_size(self.settings.aspect()).x / rect.width().max(1.0);
        self.settings.shape = Shape::Custom(size.x / size.y);
        self.custom_size = Some(size);
        let after = layout_size(self.settings.aspect()).x / size.x.max(1.0);
        // graph units for each point of the preview stay the same
        let units = camera.units_per_point.map(|unit| unit * (before / after) as f64);
        let plot = self.plot_size();
        let camera = Camera {
            center: [
                left + plot.x as f64 / 2.0 * units[0],
                top - plot.y as f64 / 2.0 * units[1],
            ],
            units_per_point: units,
        };
        self.camera = Some(camera.clamped());
    }

    /// Moves the camera like the window's graph: drag and scroll move,
    /// ctrl+scroll zooms, double click goes back
    fn handle_input(&mut self, ui: &Ui, rect: Rect, response: &egui::Response) {
        // points of the image for each point of the preview
        let scale = layout_size(self.settings.aspect()).x / rect.width();
        let mut camera = self.camera();
        self.is_dragged |= response.dragged();
        if response.dragged() {
            camera = camera.dragged(response.drag_delta() * scale);
        }
        if response.hovered() {
            let (scroll, zoom, pointer) = ui.input(|i| (i.scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            if zoom != 1.0 {
                let offset = pointer.map_or(Vec2::ZERO, |p| (p - rect.center()) * scale);
                camera = camera.zoomed(zoom, offset);
            } else if scroll != Vec2::ZERO {
                camera = camera.dragged(scroll * scale);
            }
        }
        if response.double_clicked() {
            self.camera = None;
        } else if camera != self.camera() {
            self.camera = Some(camera);
        }
    }

    fn show_settings(&mut self, ui: &mut Ui) -> Option<ImageAction> {
        let mut settings = self.settings;
        let has_legend = self.graphs.len() > 1;
        let window = self.view.rect.width() / self.view.rect.height().max(1.0);
        let [width, height] = self.size();
        let mut action = None;
        let caption = |ui: &mut RowUi, text: &str| {
            ui.ui.add_space(10.0);
            ui.ui.colored_label(Color32::from_gray(125), text);
        };
        ui.add(
            List::new()
                .with_initally_selected_row(-1)
                .with_builder(|ui| {
                    ui.row(|ui| {
                        setting_title(ui, "Shape");
                        let custom = matches!(settings.shape, Shape::Custom(_));
                        let mut names: Vec<&str> = SHAPES.iter().map(|(name, _)| *name).collect();
                        names.push("Custom");
                        let mut selected: Vec<bool> = SHAPES.iter().map(|(_, shape)| settings.shape == *shape).collect();
                        selected.push(custom);
                        match ui.segmented(&names, &selected) {
                            Some(i) if i < SHAPES.len() => settings.shape = SHAPES[i].1,
                            // starts like the window, then the corner changes it
                            Some(_) if !custom => {
                                settings.shape = Shape::Custom(window.clamp(CUSTOM_ASPECTS.0, CUSTOM_ASPECTS.1))
                            }
                            _ => {}
                        }
                    });
                    ui.row(|ui| {
                        setting_title(ui, "Scale");
                        let names: Vec<String> = SCALES.iter().map(|scale| format!("{scale}×")).collect();
                        let names: Vec<&str> = names.iter().map(String::as_str).collect();
                        let selected: Vec<bool> = SCALES.iter().map(|scale| settings.scale == *scale).collect();
                        if let Some(i) = ui.segmented(&names, &selected) {
                            settings.scale = SCALES[i];
                        }
                        caption(ui, &format!("{width} × {height} px"));
                    });
                    ui.row(|ui| {
                        setting_title(ui, "Theme");
                        if let Some(i) = ui.segmented(&["Dark", "Light"], &[!settings.light, settings.light]) {
                            settings.light = i == 1;
                        }
                    });
                    ui.row(|ui| {
                        setting_title(ui, "Background");
                        let transparent = settings.transparent;
                        if let Some(i) = ui.segmented(&["Solid", "Transparent"], &[!transparent, transparent]) {
                            settings.transparent = i == 1;
                        }
                    });
                    ui.row(|ui| {
                        setting_title(ui, "Lines");
                        let names: Vec<&str> = LINE_WIDTHS.iter().map(|(name, _)| *name).collect();
                        let selected: Vec<bool> = LINE_WIDTHS.iter().map(|(_, w)| settings.line_width == *w).collect();
                        if let Some(i) = ui.segmented(&names, &selected) {
                            settings.line_width = LINE_WIDTHS[i].1;
                        }
                    });
                    ui.row(|ui| {
                        setting_title(ui, "Show");
                        // each can be on or off
                        let mut names = vec!["Title", "Grid"];
                        let mut selected = vec![settings.title, settings.grid];
                        if has_legend {
                            names.push("Legend");
                            selected.push(settings.legend);
                        }
                        match ui.segmented(&names, &selected) {
                            Some(0) => settings.title = !settings.title,
                            Some(1) => settings.grid = !settings.grid,
                            Some(_) => settings.legend = !settings.legend,
                            None => {}
                        }
                    });
                    ui.passive_row(|ui| ui.add_space(10.0));
                    ui.row(|ui| {
                        setting_title(ui, "");
                        if ui.filled_action("Copy image").activated {
                            action = Some(ImageAction::Copy);
                        }
                        ui.ui.add_space(4.0);
                        if ui.primary_action("Back").activated {
                            action = Some(ImageAction::Back);
                        }
                    });
                }),
        );
        if settings.shape != self.settings.shape {
            // a chosen shape is as big as it can be
            self.custom_size = None;
        }
        self.settings = settings;
        action
    }
}

/// The name of a setting, in the middle of its control's height
fn setting_title(row: &mut RowUi, title: &str) {
    let (rect, _) = row.ui.allocate_exact_size(vec2(90.0, 24.0), Sense::hover());
    row.ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        title,
        egui::TextStyle::Body.resolve(row.ui.style()),
        Color32::from_gray(150),
    );
}

/// Between the preview and the settings next to it, in points
const SETTINGS_GAP: f32 = 16.0;

/// The size of the corner that changes the shape, in points
const HANDLE_SIZE: f32 = 10.0;

/// The biggest size with `aspect` in `max_size`
fn fit(aspect: f32, max_size: Vec2) -> Vec2 {
    let size = vec2(max_size.y * aspect, max_size.y);
    if size.x > max_size.x {
        vec2(max_size.x, max_size.x / aspect)
    } else {
        size
    }
}

/// The size of a preview dragged to `size`: it can't grow past `max_size`,
/// so dragging past it changes only the other side, and the shape stays
/// in `CUSTOM_ASPECTS`
fn custom_size(size: Vec2, max_size: Vec2) -> Vec2 {
    let size = size.clamp(Vec2::splat(40.0), max_size.max(Vec2::splat(40.0)));
    let (narrowest, widest) = CUSTOM_ASPECTS;
    if size.x / size.y > widest {
        vec2(size.x, size.x / widest)
    } else if size.x / size.y < narrowest {
        vec2(size.y * narrowest, size.y)
    } else {
        size
    }
}

/// Lines in the corner of the preview, like a window's resize grip
fn paint_handle(ui: &Ui, rect: Rect, active: bool) {
    let color = if active {
        Color32::from_gray(240)
    } else {
        Color32::from_gray(150)
    };
    let painter = ui.painter();
    let corner = rect.max - Vec2::splat(3.0);
    for step in [4.0, 8.0, 12.0] {
        // a dark edge, so it shows on light images too
        painter.line_segment(
            [corner - vec2(step, -1.0), corner - vec2(-1.0, step)],
            Stroke::new(3.0, Color32::from_black_alpha(140)),
        );
        painter.line_segment(
            [corner - vec2(step, 0.0), corner - vec2(0.0, step)],
            Stroke::new(1.5, color),
        );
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

/// Draws the graph for an image, with what the camera shows
fn draw(
    graphs: Arc<Vec<Graph>>,
    camera: Camera,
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
        let named = settings.legend && graphs.len() > 1;
        if named {
            plot = plot.legend(Legend::default().position(Corner::LeftTop));
        }
        // the plot takes all the space, so this is its size
        let bounds = camera.bounds(ui.available_size());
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
        assert_eq!(settings.size(), [1920, 1080]);
        settings.shape = Shape::Ratio(1, 1);
        settings.scale = 1;
        assert_eq!(settings.size(), [720, 720]);
        settings.shape = Shape::Custom(4.0);
        settings.scale = 3;
        assert_eq!(settings.size(), [4320, 1080]);
    }

    #[test]
    fn dragging_the_corner_gives_the_shape() {
        let max = vec2(600.0, 300.0);
        // where the corner is
        assert_eq!(custom_size(vec2(400.0, 200.0), max), vec2(400.0, 200.0));
        // past the bottom: only the width changes
        assert_eq!(custom_size(vec2(450.0, 900.0), max), vec2(450.0, 300.0));
        // never a line
        assert_eq!(custom_size(vec2(600.0, -50.0), max), vec2(600.0, 100.0));
        assert_eq!(fit(2.0, max), vec2(600.0, 300.0));
        assert_eq!(fit(1.0, max), vec2(300.0, 300.0));
    }

    fn wide_window() -> GraphView {
        GraphView {
            rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 200.0)),
            bounds: PlotBounds::from_min_max([-10.0, -1.0], [10.0, 1.0]),
            keep_aspect: false,
        }
    }

    #[test]
    fn the_camera_contains_the_window_at_1_to_1() {
        let size = vec2(400.0, 300.0);
        // wide: all of x fits, y gets more room
        let bounds = Camera::containing(&wide_window(), size).bounds(size);
        assert!((bounds.min()[0] + 10.0).abs() < 1e-9 && (bounds.max()[0] - 10.0).abs() < 1e-9);
        assert!(bounds.height() > 2.0);
        // the same units per point on each axis
        assert!((bounds.width() / 400.0 - bounds.height() / 300.0).abs() < 1e-12);
        // tall: all of y fits
        let tall = GraphView {
            bounds: PlotBounds::from_min_max([-1.0, -50.0], [1.0, 50.0]),
            ..wide_window()
        };
        let bounds = Camera::containing(&tall, size).bounds(size);
        assert!((bounds.height() - 100.0).abs() < 1e-9 && bounds.width() > 100.0);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let camera = Camera { center: [0.0, 0.0], units_per_point: [0.1, 0.1] };
        let offset = vec2(100.0, -50.0);
        let point = |c: Camera| [c.center[0] + 100.0 * c.units_per_point[0], c.center[1] + 50.0 * c.units_per_point[1]];
        let zoomed = camera.zoomed(2.0, offset);
        assert_eq!(zoomed.units_per_point, [0.05, 0.05]);
        let [a, b] = [point(camera), point(zoomed)];
        assert!((a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
    }

    #[test]
    fn the_camera_stays_drawable() {
        let camera = Camera { center: [0.0, 0.0], units_per_point: [1.0, 1.0] };
        let far = (0..200).fold(camera, |c, _| c.zoomed(0.1, Vec2::ZERO).dragged(vec2(1e6, 1e6)));
        let bounds = far.bounds(vec2(960.0, 540.0));
        assert!(bounds.is_valid() && bounds.width() < VIEW_LIMIT && bounds.max()[1].abs() < VIEW_LIMIT);
    }
}
