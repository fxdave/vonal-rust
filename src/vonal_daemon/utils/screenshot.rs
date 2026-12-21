//! Copies a part of the window as an image.
//!
//! egui 0.22 can't take screenshots, so a plugin asks for an area with
//! `request`, and after the frame is drawn, but before it's shown, `main.rs`
//! reads those pixels back from the GPU.

use egui::{Context, Id, Rect};
use egui_glow::glow::{self, HasContext};

fn id() -> Id {
    Id::new("vonal_screenshot_request")
}

/// Asks for an area (in points) of the next drawn frame to be copied
pub fn request(ctx: &Context, rect: Rect) {
    ctx.data_mut(|data| data.insert_temp(id(), rect));
    ctx.request_repaint();
}

/// The area asked for, once
pub fn take(ctx: &Context) -> Option<Rect> {
    ctx.data_mut(|data| {
        let rect = data.get_temp::<Rect>(id());
        data.remove::<Rect>(id());
        rect
    })
}

/// Reads an area of the drawn frame as a PNG.
/// `framebuffer` is the size of the window in pixels.
pub fn read_png(
    gl: &glow::Context,
    rect: Rect,
    pixels_per_point: f32,
    framebuffer: [u32; 2],
) -> Result<Vec<u8>, String> {
    let [fb_width, fb_height] = framebuffer.map(|v| v as i32);
    let x = ((rect.min.x * pixels_per_point).round() as i32).clamp(0, fb_width);
    let y = ((rect.min.y * pixels_per_point).round() as i32).clamp(0, fb_height);
    let width = ((rect.width() * pixels_per_point).round() as i32).min(fb_width - x);
    let height = ((rect.height() * pixels_per_point).round() as i32).min(fb_height - y);
    if width <= 0 || height <= 0 {
        return Err(format!("nothing to copy in {rect:?}"));
    }

    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: the buffer has room for width * height RGBA pixels
    unsafe {
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        // GL counts rows from the bottom
        gl.read_pixels(
            x,
            fb_height - y - height,
            width,
            height,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(&mut pixels),
        );
    }
    let image = flip_and_make_opaque(&pixels, width as usize);
    encode_png(&image, width as u32, height as u32)
}

/// GL gives rows from the bottom up. The window may be see-through, but a
/// copied image is better without that.
fn flip_and_make_opaque(pixels: &[u8], width: usize) -> Vec<u8> {
    let mut image: Vec<u8> = pixels.chunks(width * 4).rev().flatten().copied().collect();
    for pixel in image.chunks_mut(4) {
        pixel[3] = 255;
    }
    image
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flips_rows_and_makes_opaque() {
        // 1x2: bottom row red and half see-through, top row blue
        let pixels = [255, 0, 0, 128, 0, 0, 255, 255];
        assert_eq!(flip_and_make_opaque(&pixels, 1), vec![0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn encodes_a_png() {
        let png = encode_png(&[1, 2, 3, 255], 1, 1).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
