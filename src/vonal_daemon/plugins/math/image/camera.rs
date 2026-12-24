use egui::{plot::PlotBounds, Vec2};

use crate::plugins::math::{area::Area, view_limits::VIEW_LIMIT};

/// What an image shows. The size of the plot gives the rest, so the shape of
/// an image never stretches the graph.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub center: [f64; 2],
    pub units_per_point: [f64; 2],
}

impl Camera {
    pub fn bounds(&self, plot_size: Vec2) -> PlotBounds {
        let [cx, cy] = self.center;
        let [ux, uy] = self.units_per_point;
        let half_width = plot_size.x as f64 / 2.0 * ux;
        let half_height = plot_size.y as f64 / 2.0 * uy;
        PlotBounds::from_min_max([cx - half_width, cy - half_height], [cx + half_width, cy + half_height])
    }

    /// All of `area` fits in the plot, with the same scale on both axes
    pub fn containing(area: &Area, plot_size: Vec2) -> Self {
        let Area { x: [x0, x1], y: [y0, y1] } = *area;
        let plot_size = plot_size.max(Vec2::splat(1.0));
        let units_per_point = ((x1 - x0) / plot_size.x as f64).max((y1 - y0) / plot_size.y as f64);
        Self {
            center: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
            units_per_point: [units_per_point; 2],
        }
        .clamped_to_drawable()
    }

    pub fn dragged(self, points: Vec2) -> Self {
        let [ux, uy] = self.units_per_point;
        let [cx, cy] = self.center;
        Self {
            center: [cx - points.x as f64 * ux, cy + points.y as f64 * uy],
            ..self
        }
        .clamped_to_drawable()
    }

    pub fn zoomed_around(self, factor: f32, points_from_center: Vec2) -> Self {
        let factor = factor as f64;
        let [ux, uy] = self.units_per_point;
        let [cx, cy] = self.center;
        let [offset_x, offset_y] = [points_from_center.x as f64 * ux, -points_from_center.y as f64 * uy];
        Self {
            center: [cx + offset_x - offset_x / factor, cy + offset_y - offset_y / factor],
            units_per_point: [ux / factor, uy / factor],
        }
        .clamped_to_drawable()
    }

    /// The top left corner stays where it is
    pub fn resized(self, old_plot_size: Vec2, new_plot_size: Vec2, new_units_per_point: [f64; 2]) -> Self {
        let left = self.center[0] - old_plot_size.x as f64 / 2.0 * self.units_per_point[0];
        let top = self.center[1] + old_plot_size.y as f64 / 2.0 * self.units_per_point[1];
        Self {
            center: [
                left + new_plot_size.x as f64 / 2.0 * new_units_per_point[0],
                top - new_plot_size.y as f64 / 2.0 * new_units_per_point[1],
            ],
            units_per_point: new_units_per_point,
        }
        .clamped_to_drawable()
    }

    fn clamped_to_drawable(self) -> Self {
        let clamp_unit = |unit: f64| if unit.is_finite() { unit.clamp(1e-12, VIEW_LIMIT / 1e4) } else { 1.0 };
        let clamp_center = |c: f64| if c.is_finite() { c.clamp(-VIEW_LIMIT / 2.0, VIEW_LIMIT / 2.0) } else { 0.0 };
        Self {
            center: self.center.map(clamp_center),
            units_per_point: self.units_per_point.map(clamp_unit),
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::vec2;

    use super::*;

    #[test]
    fn contains_an_area_at_1_to_1() {
        let size = vec2(400.0, 300.0);
        let wide = Area { x: [-10.0, 10.0], y: [-1.0, 1.0] };
        let bounds = Camera::containing(&wide, size).bounds(size);
        assert!((bounds.min()[0] + 10.0).abs() < 1e-9 && (bounds.max()[0] - 10.0).abs() < 1e-9);
        assert!(bounds.height() > 2.0);
        assert!((bounds.width() / 400.0 - bounds.height() / 300.0).abs() < 1e-12);

        let tall = Area { x: [-1.0, 1.0], y: [-50.0, 50.0] };
        let bounds = Camera::containing(&tall, size).bounds(size);
        assert!((bounds.height() - 100.0).abs() < 1e-9 && bounds.width() > 100.0);
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let camera = Camera { center: [0.0, 0.0], units_per_point: [0.1, 0.1] };
        let point_under_pointer =
            |c: Camera| [c.center[0] + 100.0 * c.units_per_point[0], c.center[1] + 50.0 * c.units_per_point[1]];
        let zoomed = camera.zoomed_around(2.0, vec2(100.0, -50.0));
        assert_eq!(zoomed.units_per_point, [0.05, 0.05]);
        let [a, b] = [point_under_pointer(camera), point_under_pointer(zoomed)];
        assert!((a[0] - b[0]).abs() < 1e-12 && (a[1] - b[1]).abs() < 1e-12);
    }

    #[test]
    fn stays_drawable() {
        let camera = Camera { center: [0.0, 0.0], units_per_point: [1.0, 1.0] };
        let far = (0..200).fold(camera, |c, _| c.zoomed_around(0.1, Vec2::ZERO).dragged(vec2(1e6, 1e6)));
        let bounds = far.bounds(vec2(960.0, 540.0));
        assert!(bounds.is_valid() && bounds.width() < VIEW_LIMIT && bounds.max()[1].abs() < VIEW_LIMIT);
    }
}
