//! "Copy image": a live preview of the image next to its settings. The preview
//! is drawn like the copied image, only smaller, so it shows what is copied.

use std::sync::Arc;

use egui::{vec2, Color32, Rect, TextureHandle, Ui, Vec2, Visuals};

use super::{area::Area, samples::Graph};
use crate::utils::screenshot::{self, ImageRequest, ImageTarget, IMAGE_MARGIN};
use camera::Camera;
use draw::Image;

mod camera;
mod draw;
mod preview;
mod settings;

pub use settings::{ImageSettings, Shape};

const SPACE_BEFORE_SETTINGS: f32 = 16.0;
const FIRST_GUESS_OF_SETTINGS_WIDTH: f32 = 320.0;

pub enum ImageAction {
    Copy,
    Back,
}

pub struct ImageMode {
    pub settings: ImageSettings,
    pub is_dragged: bool,
    pub preview_rect: Rect,
    graphs: Arc<Vec<Graph>>,
    sampled_area: Area,
    area_of_window: Area,
    aspect_of_window: f32,
    title: String,
    /// `None` until the preview is moved
    moved_camera: Option<Camera>,
    preview: Option<TextureHandle>,
    requested_preview: Option<(ImageSettings, [u32; 2], Camera, Area)>,
    dragged_preview_size: Option<Vec2>,
    settings_width: f32,
}

impl ImageMode {
    pub fn new(
        graphs: Vec<Graph>,
        sampled_area: Area,
        area_of_window: Area,
        aspect_of_window: f32,
        title: String,
        settings: ImageSettings,
    ) -> Self {
        Self {
            settings,
            is_dragged: false,
            preview_rect: Rect::NOTHING,
            graphs: Arc::new(graphs),
            sampled_area,
            area_of_window,
            aspect_of_window,
            title,
            moved_camera: None,
            preview: None,
            requested_preview: None,
            dragged_preview_size: None,
            settings_width: FIRST_GUESS_OF_SETTINGS_WIDTH,
        }
    }

    pub fn set_graphs(&mut self, graphs: &[Graph], sampled_area: Area) {
        if self.sampled_area != sampled_area {
            self.graphs = Arc::new(graphs.to_vec());
            self.sampled_area = sampled_area;
        }
    }

    pub fn camera(&self) -> Camera {
        self.moved_camera
            .unwrap_or_else(|| Camera::containing(&self.area_of_window, self.plot_size()))
    }

    pub fn visible_area(&self) -> Area {
        Area::of_bounds(&self.camera().bounds(self.plot_size()))
    }

    /// The title takes a little of it, which doesn't matter for sampling
    fn plot_size(&self) -> Vec2 {
        self.settings.size_in_points() - Vec2::splat(2.0 * IMAGE_MARGIN)
    }

    pub fn request_image(&self, ui: &Ui, target: ImageTarget, size_in_pixels: [u32; 2]) {
        let settings = self.settings;
        let visuals = if settings.is_light { Visuals::light() } else { Visuals::dark() };
        let image = Image {
            graphs: self.graphs.clone(),
            camera: self.camera(),
            settings,
            title: self.title.clone(),
        };
        screenshot::request_image(
            ui.ctx(),
            ImageRequest {
                size: size_in_pixels,
                pixels_per_point: size_in_pixels[0] as f32 / settings.size_in_points().x,
                background: match settings.is_transparent {
                    true => Color32::TRANSPARENT,
                    false => visuals.extreme_bg_color,
                },
                visuals,
                target,
                draw: Arc::new(move |ui| image.draw(ui)),
            },
        );
    }

    pub fn show(&mut self, ui: &mut Ui, max_height: f32) -> Option<ImageAction> {
        let max_size = vec2(ui.available_width().max(100.0), max_height);
        let size = self.preview_size(max_size);
        self.update_preview(ui, size);

        let width_beside_preview = ui.available_width() - size.x - SPACE_BEFORE_SETTINGS;
        if width_beside_preview >= self.settings_width {
            ui.horizontal_top(|ui| {
                self.show_preview(ui, size, max_size);
                ui.add_space(SPACE_BEFORE_SETTINGS);
                self.show_settings(ui)
            })
            .inner
        } else {
            self.show_preview(ui, size, max_size);
            ui.add_space(8.0);
            self.show_settings(ui)
        }
    }

    fn show_settings(&mut self, ui: &mut Ui) -> Option<ImageAction> {
        let shape_before = self.settings.shape;
        let can_have_legend = self.graphs.len() > 1;
        let shown = ui.vertical(|ui| self.settings.show(ui, self.aspect_of_window, can_have_legend));
        self.settings_width = shown.response.rect.width();
        if self.settings.shape != shape_before {
            self.dragged_preview_size = None;
        }
        shown.inner
    }
}
