use egui::{Align2, Color32, Stroke, Vec2};

use crate::{
    plugins::plugin_host::bindings::vonal::plugin::{
        types::{Color, Point},
        ui::{self, Anchor},
    },
    theme::list::Emphasis,
};

pub const MAX_COORDINATE: f32 = 1.0e6;

/// `min` when it isn't a number
pub fn clamp_finite(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

pub fn to_point(vec: Vec2) -> Point {
    Point { x: vec.x, y: vec.y }
}

pub fn to_color(color: Color) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a)
}

pub fn to_stroke(stroke: &ui::Stroke) -> Stroke {
    Stroke::new(clamp_finite(stroke.width, 0.0, 100.0), to_color(stroke.color))
}

pub fn to_emphasis(emphasis: ui::Emphasis) -> Emphasis {
    match emphasis {
        ui::Emphasis::Normal => Emphasis::Normal,
        ui::Emphasis::Active => Emphasis::Active,
        ui::Emphasis::Urgent => Emphasis::Urgent,
    }
}

pub fn to_align(anchor: Anchor) -> Align2 {
    match anchor {
        Anchor::TopLeft => Align2::LEFT_TOP,
        Anchor::Top => Align2::CENTER_TOP,
        Anchor::TopRight => Align2::RIGHT_TOP,
        Anchor::Left => Align2::LEFT_CENTER,
        Anchor::Center => Align2::CENTER_CENTER,
        Anchor::Right => Align2::RIGHT_CENTER,
        Anchor::BottomLeft => Align2::LEFT_BOTTOM,
        Anchor::Bottom => Align2::CENTER_BOTTOM,
        Anchor::BottomRight => Align2::RIGHT_BOTTOM,
    }
}
