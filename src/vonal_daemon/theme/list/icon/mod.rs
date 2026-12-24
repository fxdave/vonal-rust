//! Icons and pictures for list rows, for every plugin:
//!
//! ```ignore
//! list.row(|row| {
//!     row.icon(Some("firefox"));          // a name of the icon theme
//!     row.primary_action("Firefox");
//! });
//! list.passive_row(|ui| show_picture(ui, "~/cover.png", vec2(200.0, 200.0)));
//! ```
//!
//! An icon is a name of the icon theme, like `firefox` or `folder`, or the
//! path of an SVG or PNG file. A comma separated list gives fallbacks, like
//! `folder-music,folder`. Each is loaded once, then it's cached.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use egui::{pos2, vec2, Color32, Context, Id, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};

use super::RowUi;
use icon_theme::find_icon_file;
use image_file::load_image;

mod icon_theme;
mod image_file;

/// The side of a square, in points
pub const ICON_SIZE: f32 = 18.0;

impl<'a> RowUi<'a> {
    /// The space is left empty when it's not found, so the rows line up
    pub fn icon(&mut self, source: Option<&str>) {
        icon(self.ui, source, ICON_SIZE);
    }
}

pub fn icon(ui: &mut Ui, source: Option<&str>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let pixels = (size * ui.ctx().pixels_per_point()).round() as u32;
    let texture = source.and_then(|source| load_texture(ui.ctx(), source, pixels, pixels));
    if let Some(texture) = texture {
        let shown = shrink_to_fit(texture.size_vec2(), rect.size());
        let rect = Rect::from_center_size(rect.center(), shown);
        paint(ui, &texture, rect);
    }
}

/// Returns false when it can't be loaded
pub fn show_picture(ui: &mut Ui, source: &str, max_size: Vec2) -> bool {
    let pixels_per_point = ui.ctx().pixels_per_point();
    let pixels = |points: f32| (points * pixels_per_point).round().max(1.0) as u32;
    let Some(texture) = load_texture(ui.ctx(), source, pixels(max_size.x), pixels(max_size.y)) else {
        return false;
    };
    let size = shrink_to_fit(texture.size_vec2() / pixels_per_point, max_size);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    paint(ui, &texture, rect);
    true
}

fn paint(ui: &Ui, texture: &TextureHandle, rect: Rect) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
}

fn shrink_to_fit(size: Vec2, max_size: Vec2) -> Vec2 {
    let scale = (max_size.x / size.x).min(max_size.y / size.y).min(1.0);
    if scale.is_finite() && scale > 0.0 {
        size * scale
    } else {
        max_size
    }
}

type SourceAndSize = (String, u32, u32);

/// `None` is an icon which isn't found
#[derive(Clone, Default)]
struct Cache(Arc<Mutex<HashMap<SourceAndSize, Option<TextureHandle>>>>);

fn load_texture(ctx: &Context, source: &str, width: u32, height: u32) -> Option<TextureHandle> {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::new("#icons")).clone());
    let mut cache = cache.0.lock().ok()?;
    cache
        .entry((source.to_string(), width, height))
        .or_insert_with(|| {
            let path = source.split(',').map(str::trim).find_map(|source| find_icon_file(source, width))?;
            let image = load_image(&path, width, height)?;
            Some(ctx.load_texture(source, image, TextureOptions::LINEAR))
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_keeping_the_shape() {
        assert_eq!(shrink_to_fit(vec2(200.0, 100.0), vec2(50.0, 50.0)), vec2(50.0, 25.0));
        assert_eq!(shrink_to_fit(vec2(10.0, 20.0), vec2(50.0, 50.0)), vec2(10.0, 20.0));
    }
}
