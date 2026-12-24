use egui::{pos2, vec2, Color32, CursorIcon, Id, Rect, Response, Sense, Stroke, TextureOptions, Ui, Vec2};

use super::{
    settings::{MAX_CUSTOM_ASPECT, MIN_CUSTOM_ASPECT},
    ImageMode, Shape,
};
use crate::utils::screenshot::{self, ImageTarget};

const RESIZE_HANDLE_SIZE: f32 = 20.0;
const MIN_PREVIEW_SIDE: f32 = 40.0;

impl ImageMode {
    pub(super) fn preview_size(&self, max_size: Vec2) -> Vec2 {
        let max_size = match self.dragged_preview_size {
            Some(dragged_size) => dragged_size.min(max_size),
            None => max_size,
        };
        fit(self.settings.shape.aspect(), max_size)
    }

    pub(super) fn update_preview(&mut self, ui: &Ui, size: Vec2) {
        if let Some(image) = screenshot::take_preview(ui.ctx()) {
            match &mut self.preview {
                Some(texture) => texture.set(image, TextureOptions::LINEAR),
                None => {
                    let texture = ui.ctx().load_texture("math_image_preview", image, TextureOptions::LINEAR);
                    self.preview = Some(texture);
                }
            }
        }
        let pixels = (size * ui.ctx().pixels_per_point()).round().max(Vec2::splat(1.0));
        let pixels = [pixels.x as u32, pixels.y as u32];
        let needed = (self.settings, pixels, self.camera(), self.sampled_area);
        if self.requested_preview != Some(needed) {
            self.request_image(ui, ImageTarget::Preview, pixels);
            self.requested_preview = Some(needed);
        }
    }

    pub(super) fn show_preview(&mut self, ui: &mut Ui, size: Vec2, max_size: Vec2) {
        ui.vertical(|ui| {
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            self.preview_rect = rect;
            let response = ui.interact(rect, Id::new("math_image_preview"), Sense::click_and_drag());
            // the last one is on top, so it gets the drag at the corner
            let handle_rect = Rect::from_center_size(rect.max, Vec2::splat(RESIZE_HANDLE_SIZE));
            let handle = ui
                .interact(handle_rect, Id::new("math_image_resize"), Sense::drag())
                .on_hover_cursor(CursorIcon::ResizeNwSe);
            self.paint_preview(ui, rect);
            paint_resize_handle(ui, rect, handle.hovered() || handle.dragged());

            if let Some(pointer) = handle.interact_pointer_pos().filter(|_| handle.dragged()) {
                self.resize(rect.size(), clamp_dragged_size(pointer - rect.min, max_size));
            }
            self.move_camera(ui, rect, &response);
            self.is_dragged = handle.dragged() || response.dragged();
            ui.colored_label(
                Color32::from_gray(120),
                "Drag or scroll to move, ctrl+scroll to zoom, double click to reset.\nDrag the corner to change the shape.",
            );
        });
    }

    fn paint_preview(&self, ui: &Ui, rect: Rect) {
        if self.settings.is_transparent {
            paint_checkerboard(ui, rect);
        }
        if let Some(texture) = &self.preview {
            // while the corner is dragged, the texture is a frame late. It's
            // painted at its own size, so it isn't stretched meanwhile.
            let texture_size = texture.size_vec2() / ui.ctx().pixels_per_point();
            ui.painter_at(rect).image(
                texture.id(),
                Rect::from_min_size(rect.min, texture_size),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    /// Shows more or less of the graph, at the same scale on the screen
    fn resize(&mut self, old_size: Vec2, new_size: Vec2) {
        let camera = self.camera();
        let old_plot_size = self.plot_size();
        let old_image_points = self.settings.size_in_points().x / old_size.x.max(1.0);
        self.settings.shape = Shape::Custom { aspect: new_size.x / new_size.y };
        self.dragged_preview_size = Some(new_size);
        let new_image_points = self.settings.size_in_points().x / new_size.x.max(1.0);
        let rescale = (old_image_points / new_image_points) as f64;
        let units_per_point = camera.units_per_point.map(|units| units * rescale);
        self.moved_camera = Some(camera.resized(old_plot_size, self.plot_size(), units_per_point));
    }

    fn move_camera(&mut self, ui: &Ui, rect: Rect, response: &Response) {
        let image_points_per_preview_point = self.settings.size_in_points().x / rect.width();
        let mut camera = self.camera();
        if response.dragged() {
            camera = camera.dragged(response.drag_delta() * image_points_per_preview_point);
        }
        if response.hovered() {
            let (scroll, zoom, pointer) = ui.input(|i| (i.scroll_delta, i.zoom_delta(), i.pointer.hover_pos()));
            if zoom != 1.0 {
                let from_center = pointer.map_or(Vec2::ZERO, |pointer| pointer - rect.center());
                camera = camera.zoomed_around(zoom, from_center * image_points_per_preview_point);
            } else if scroll != Vec2::ZERO {
                camera = camera.dragged(scroll * image_points_per_preview_point);
            }
        }
        if response.double_clicked() {
            self.moved_camera = None;
        } else if camera != self.camera() {
            self.moved_camera = Some(camera);
        }
    }
}

fn fit(aspect: f32, max_size: Vec2) -> Vec2 {
    let width_at_max_height = max_size.y * aspect;
    if width_at_max_height > max_size.x {
        vec2(max_size.x, max_size.x / aspect)
    } else {
        vec2(width_at_max_height, max_size.y)
    }
}

fn clamp_dragged_size(size: Vec2, max_size: Vec2) -> Vec2 {
    let min_size = Vec2::splat(MIN_PREVIEW_SIDE);
    let size = size.clamp(min_size, max_size.max(min_size));
    let aspect = size.x / size.y;
    if aspect > MAX_CUSTOM_ASPECT {
        vec2(size.x, size.x / MAX_CUSTOM_ASPECT)
    } else if aspect < MIN_CUSTOM_ASPECT {
        vec2(size.y * MIN_CUSTOM_ASPECT, size.y)
    } else {
        size
    }
}

fn paint_resize_handle(ui: &Ui, rect: Rect, is_active: bool) {
    let color = Color32::from_gray(if is_active { 240 } else { 150 });
    let edge_for_light_images = Stroke::new(3.0_f32, Color32::from_black_alpha(140));
    let corner = rect.max - Vec2::splat(3.0);
    for length in [4.0, 8.0, 12.0] {
        ui.painter()
            .line_segment([corner - vec2(length, -1.0), corner - vec2(-1.0, length)], edge_for_light_images);
        ui.painter()
            .line_segment([corner - vec2(length, 0.0), corner - vec2(0.0, length)], Stroke::new(1.5_f32, color));
    }
}

fn paint_checkerboard(ui: &Ui, rect: Rect) {
    const SQUARE: f32 = 8.0;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, Color32::from_gray(60));
    let columns = (rect.width() / SQUARE).ceil() as i32;
    let rows = (rect.height() / SQUARE).ceil() as i32;
    for row in 0..rows {
        for column in (row % 2..columns).step_by(2) {
            let min = rect.min + vec2(column as f32, row as f32) * SQUARE;
            painter.rect_filled(Rect::from_min_size(min, Vec2::splat(SQUARE)), 0.0, Color32::from_gray(90));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_the_corner_gives_the_shape() {
        let max = vec2(600.0, 300.0);
        let below_the_bottom = vec2(450.0, 900.0);
        let above_the_top = vec2(600.0, -50.0);
        assert_eq!(clamp_dragged_size(vec2(400.0, 200.0), max), vec2(400.0, 200.0));
        assert_eq!(clamp_dragged_size(below_the_bottom, max), vec2(450.0, 300.0));
        assert_eq!(clamp_dragged_size(above_the_top, max), vec2(600.0, 100.0));
    }

    #[test]
    fn fits_in_both_directions() {
        let max = vec2(600.0, 300.0);
        assert_eq!(fit(2.0, max), vec2(600.0, 300.0));
        assert_eq!(fit(1.0, max), vec2(300.0, 300.0));
        assert_eq!(fit(4.0, max), vec2(600.0, 150.0));
    }
}
