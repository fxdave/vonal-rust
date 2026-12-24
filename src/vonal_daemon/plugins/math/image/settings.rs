use egui::{vec2, Color32, Ui, Vec2};

use super::ImageAction;
use crate::theme::list::{List, RowUi};

/// Images are laid out in this many square points, whatever their shape is,
/// so text and lines look the same in all of them
const LAYOUT_AREA: f32 = 960.0 * 540.0;

pub const MIN_CUSTOM_ASPECT: f32 = 0.25;
pub const MAX_CUSTOM_ASPECT: f32 = 6.0;

const SHAPES: [(&str, Shape); 4] = [
    ("16:9", Shape::Ratio(16, 9)),
    ("4:3", Shape::Ratio(4, 3)),
    ("3:2", Shape::Ratio(3, 2)),
    ("1:1", Shape::Ratio(1, 1)),
];
const PIXELS_PER_POINT: [(&str, u32); 4] = [("1×", 1), ("2×", 2), ("3×", 3), ("4×", 4)];
const TEXT_SCALES: [(&str, f32); 4] = [("Small", 0.8), ("Normal", 1.0), ("Large", 1.3), ("Huge", 1.7)];
const LINE_WIDTHS: [(&str, f32); 3] = [("Thin", 1.25), ("Normal", 2.0), ("Thick", 3.5)];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Ratio(u32, u32),
    Custom { aspect: f32 },
}

impl Shape {
    pub fn aspect(&self) -> f32 {
        match self {
            Shape::Ratio(width, height) => *width as f32 / *height as f32,
            Shape::Custom { aspect } => *aspect,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ImageSettings {
    pub shape: Shape,
    pub pixels_per_point: u32,
    pub is_light: bool,
    pub is_transparent: bool,
    pub line_width: f32,
    pub text_scale: f32,
    pub has_legend: bool,
    pub has_grid: bool,
    pub has_title: bool,
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            shape: Shape::Ratio(16, 9),
            pixels_per_point: 2,
            is_light: false,
            is_transparent: false,
            line_width: 2.0,
            text_scale: 1.0,
            has_legend: true,
            has_grid: true,
            has_title: false,
        }
    }
}

impl ImageSettings {
    pub fn size_in_points(&self) -> Vec2 {
        let aspect = self.shape.aspect();
        vec2((LAYOUT_AREA * aspect).sqrt(), (LAYOUT_AREA / aspect).sqrt())
    }

    pub fn size_in_pixels(&self) -> [u32; 2] {
        let size = self.size_in_points() * self.pixels_per_point as f32;
        [size.x.round().max(1.0) as u32, size.y.round().max(1.0) as u32]
    }

    pub fn show(&mut self, ui: &mut Ui, first_custom_aspect: f32, can_have_legend: bool) -> Option<ImageAction> {
        let mut action = None;
        ui.add(
            List::new()
                .with_initally_selected_row(-1)
                .with_builder(|list| {
                    list.row(|row| self.show_shapes(row, first_custom_aspect));
                    list.row(|row| {
                        let [width, height] = self.size_in_pixels();
                        row.setting_label("Scale");
                        row.select(&mut self.pixels_per_point, &PIXELS_PER_POINT);
                        row.ui.add_space(6.0);
                        row.ui.colored_label(Color32::from_gray(125), format!("{width} × {height} px"));
                    });
                    list.row(|row| {
                        row.setting_label("Text");
                        row.select(&mut self.text_scale, &TEXT_SCALES);
                    });
                    list.row(|row| {
                        row.setting_label("Lines");
                        row.select(&mut self.line_width, &LINE_WIDTHS);
                    });
                    list.row(|row| {
                        row.setting_label("Theme");
                        row.select(&mut self.is_light, &[("Dark", false), ("Light", true)]);
                    });
                    list.row(|row| {
                        row.setting_label("Background");
                        row.select(&mut self.is_transparent, &[("Solid", false), ("Transparent", true)]);
                    });
                    list.row(|row| {
                        row.setting_label("Show");
                        let mut options = vec![("Title", &mut self.has_title), ("Grid", &mut self.has_grid)];
                        if can_have_legend {
                            options.push(("Legend", &mut self.has_legend));
                        }
                        row.toggles(&mut options);
                    });
                    list.passive_row(|ui| ui.add_space(10.0));
                    list.row(|row| {
                        if row.filled_action("Copy image").activated {
                            action = Some(ImageAction::Copy);
                        }
                        if row.primary_action("Back").activated {
                            action = Some(ImageAction::Back);
                        }
                    });
                }),
        );
        action
    }

    fn show_shapes(&mut self, row: &mut RowUi, first_custom_aspect: f32) {
        let custom = match self.shape {
            Shape::Custom { .. } => self.shape,
            Shape::Ratio(..) => Shape::Custom {
                aspect: first_custom_aspect.clamp(MIN_CUSTOM_ASPECT, MAX_CUSTOM_ASPECT),
            },
        };
        let mut shapes = SHAPES.to_vec();
        shapes.push(("Custom", custom));
        row.setting_label("Shape");
        row.select(&mut self.shape, &shapes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_the_shape() {
        let mut settings = ImageSettings::default();
        assert_eq!(settings.size_in_pixels(), [1920, 1080]);
        settings.shape = Shape::Ratio(1, 1);
        settings.pixels_per_point = 1;
        assert_eq!(settings.size_in_pixels(), [720, 720]);
        settings.shape = Shape::Custom { aspect: 4.0 };
        settings.pixels_per_point = 3;
        assert_eq!(settings.size_in_pixels(), [4320, 1080]);
    }
}
