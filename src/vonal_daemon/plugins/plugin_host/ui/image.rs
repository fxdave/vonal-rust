use egui::{Color32, ColorImage, TextureHandle, TextureOptions};

use crate::utils::png_image::decode_png;

pub const MAX_IMAGE_SIDE: u32 = 8192;

pub struct Image {
    /// `None` once they are in the texture
    pub(super) pixels: Option<ColorImage>,
    size: [usize; 2],
    texture: Option<TextureHandle>,
}

impl Image {
    pub fn from_rgba(width: u32, height: u32, pixels: &[u8]) -> Result<Self, String> {
        check_size(width, height)?;
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            return Err(format!(
                "a {width}×{height} image has {expected} bytes, not {}",
                pixels.len()
            ));
        }
        let size = [width as usize, height as usize];
        Ok(Self {
            pixels: Some(ColorImage::from_rgba_unmultiplied(size, pixels)),
            size,
            texture: None,
        })
    }

    pub fn from_png(png: &[u8]) -> Result<Self, String> {
        let pixels = decode_png(png, check_size)?;
        Ok(Self {
            size: pixels.size,
            pixels: Some(pixels),
            texture: None,
        })
    }

    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    pub fn pixel_count(&self) -> usize {
        self.size[0] * self.size[1]
    }

    pub fn get_or_load_texture(&mut self, ctx: &egui::Context) -> &TextureHandle {
        let pixels = self.pixels.take();
        let size = self.size;
        self.texture.get_or_insert_with(|| {
            let pixels = pixels.unwrap_or_else(|| ColorImage::new(size, Color32::TRANSPARENT));
            ctx.load_texture("plugin image", pixels, TextureOptions::LINEAR)
        })
    }
}

fn check_size(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 || width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err(format!(
            "an image can be 1 to {MAX_IMAGE_SIDE} pixels wide and high, not {width}×{height}"
        ));
    }
    Ok(())
}
