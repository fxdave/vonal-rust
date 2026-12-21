//! Makes images of what plugins draw, like graphs.
//!
//! egui 0.22 can't take screenshots, so a plugin asks for one, and after the
//! frame is drawn, but before it's shown, `main.rs` makes it:
//! - `request`: an area of the window, read back from the GPU
//! - `request_image`: something drawn again in its own size, into a framebuffer

use egui::{Context, Id, Pos2, Rect, Style, Ui};
use egui_glow::glow::{self, HasContext};
use std::sync::Arc;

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

/// Something to draw into an image of its own size, see `render_png`
#[derive(Clone)]
pub struct ImageRequest {
    /// In pixels
    pub size: [u32; 2],
    /// Bigger is sharper text and thicker lines
    pub pixels_per_point: f32,
    pub draw: Arc<dyn Fn(&mut Ui) + Send + Sync>,
}

fn image_id() -> Id {
    Id::new("vonal_image_request")
}

/// Asks for an image to be drawn after the next frame
pub fn request_image(ctx: &Context, request: ImageRequest) {
    ctx.data_mut(|data| data.insert_temp(image_id(), request));
    ctx.request_repaint();
}

/// The image asked for, once
pub fn take_image(ctx: &Context) -> Option<ImageRequest> {
    ctx.data_mut(|data| {
        let request = data.get_temp::<ImageRequest>(image_id());
        data.remove::<ImageRequest>(image_id());
        request
    })
}

/// Draws the request with its own egui and painter into a framebuffer, so the
/// window and its textures aren't touched, and returns a PNG.
pub fn render_png(
    gl: &Arc<glow::Context>,
    style: Arc<Style>,
    request: &ImageRequest,
) -> Result<Vec<u8>, String> {
    let [width, height] = request.size;
    let pixels_per_point = request.pixels_per_point;
    let background = style.visuals.extreme_bg_color;
    let ctx = Context::default();
    ctx.set_style(style);
    let size_in_points = egui::vec2(width as f32, height as f32) / pixels_per_point;
    let run = || {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size_in_points)),
            pixels_per_point: Some(pixels_per_point),
            ..Default::default()
        };
        ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(background).inner_margin(12.0))
                .show(ctx, |ui| (request.draw)(ui));
        })
    };
    // the first frame finds the sizes of things, like the legend
    let first = run();
    let second = run();
    let primitives = ctx.tessellate(second.shapes);

    // SAFETY: the context is current while main.rs draws, and everything made
    // here is deleted here
    let pixels = unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width as i32,
            height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            None,
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        let framebuffer = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(texture),
            0,
        );
        let pixels = if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE {
            Err("the framebuffer for the image can't be made".to_string())
        } else {
            gl.disable(glow::SCISSOR_TEST);
            let [r, g, b, a] = background.to_normalized_gamma_f32();
            gl.clear_color(r, g, b, a);
            gl.clear(glow::COLOR_BUFFER_BIT);
            egui_glow::Painter::new(gl.clone(), "", None).map(|mut painter| {
                let size = [width, height];
                painter.paint_and_update_textures(size, pixels_per_point, &[], &first.textures_delta);
                painter.paint_and_update_textures(
                    size,
                    pixels_per_point,
                    &primitives,
                    &second.textures_delta,
                );
                let pixels = read_rgba(gl, [0, 0], [width as i32, height as i32]);
                painter.destroy();
                pixels
            })
        };
        // back to the window
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.delete_framebuffer(framebuffer);
        gl.delete_texture(texture);
        gl.disable(glow::SCISSOR_TEST);
        pixels?
    };
    encode_png(&flip_and_make_opaque(&pixels, width as usize), width, height)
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

    // GL counts rows from the bottom
    let pixels = read_rgba(gl, [x, fb_height - y - height], [width, height]);
    let image = flip_and_make_opaque(&pixels, width as usize);
    encode_png(&image, width as u32, height as u32)
}

/// RGBA pixels of the bound framebuffer, rows from the bottom up
fn read_rgba(gl: &glow::Context, [x, y]: [i32; 2], [width, height]: [i32; 2]) -> Vec<u8> {
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: the buffer has room for width * height RGBA pixels
    unsafe {
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        gl.read_pixels(
            x,
            y,
            width,
            height,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelPackData::Slice(&mut pixels),
        );
    }
    pixels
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
