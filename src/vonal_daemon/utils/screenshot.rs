//! Makes images of what plugins draw, like graphs.
//!
//! egui 0.22 can't take screenshots. So a plugin asks for an image with
//! `request_image`, and after the frame is drawn, `main.rs` calls
//! `handle_request`, which draws it again with its own egui context and
//! painter into a framebuffer of the image's size. The window and its
//! textures aren't touched. The image goes to the clipboard, or back to the
//! plugin as a preview (`take_preview`).

use egui::{Color32, ColorImage, Context, Id, Pos2, Rect, Ui, Visuals};
use egui_glow::glow::{self, HasContext};
use std::sync::Arc;

use super::clipboard::copy_image_to_clipboard;

/// Where an image goes
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageTarget {
    /// copied as a PNG
    Clipboard,
    /// given back to the plugin, see `take_preview`
    Preview,
}

/// Something to draw into an image of its own size
#[derive(Clone)]
pub struct ImageRequest {
    /// In pixels
    pub size: [u32; 2],
    /// Bigger is sharper text and thicker lines
    pub pixels_per_point: f32,
    pub visuals: Visuals,
    /// `Color32::TRANSPARENT` for a see-through image
    pub background: Color32,
    pub target: ImageTarget,
    pub draw: Arc<dyn Fn(&mut Ui) + Send + Sync>,
}

fn request_id() -> Id {
    Id::new("vonal_image_request")
}

fn preview_id() -> Id {
    Id::new("vonal_image_preview")
}

/// Asks for an image to be drawn after this frame.
/// A newer request replaces one that wasn't drawn yet.
pub fn request_image(ctx: &Context, request: ImageRequest) {
    ctx.data_mut(|data| data.insert_temp(request_id(), request));
    ctx.request_repaint();
}

/// The preview drawn for the last `ImageTarget::Preview` request, once
pub fn take_preview(ctx: &Context) -> Option<ColorImage> {
    take::<ColorImage>(ctx, preview_id())
}

fn take<T: 'static + Clone + Send + Sync>(ctx: &Context, id: Id) -> Option<T> {
    ctx.data_mut(|data| {
        let value = data.get_temp::<T>(id);
        data.remove::<T>(id);
        value
    })
}

/// Draws the image asked for in this frame, if any. Call it after egui
/// painted the frame, while the GL context is current.
pub fn handle_request(gl: &Arc<glow::Context>, ctx: &Context) {
    let Some(request) = take::<ImageRequest>(ctx, request_id()) else {
        return;
    };
    let [width, height] = request.size;
    let rgba = match render_rgba(gl, &request) {
        Ok(rgba) => rgba,
        Err(error) => {
            eprintln!("Couldn't make the image: {error}");
            return;
        }
    };
    match request.target {
        ImageTarget::Clipboard => match encode_png(&rgba, width, height) {
            // wl-copy and xclip may take a moment
            Ok(png) => {
                std::thread::spawn(move || copy_image_to_clipboard(&png));
            }
            Err(error) => eprintln!("Couldn't make the image: {error}"),
        },
        ImageTarget::Preview => {
            let image =
                ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
            ctx.data_mut(|data| data.insert_temp(preview_id(), image));
            ctx.request_repaint();
        }
    }
}

/// Draws the request into a framebuffer. Returns RGBA rows from the top,
/// not premultiplied.
fn render_rgba(gl: &Arc<glow::Context>, request: &ImageRequest) -> Result<Vec<u8>, String> {
    let [width, height] = request.size;
    if width == 0 || height == 0 {
        return Err("the image has no size".into());
    }
    let pixels_per_point = request.pixels_per_point;
    let background = request.background;
    let ctx = Context::default();
    ctx.set_fonts(crate::theme::fonts());
    ctx.set_visuals(request.visuals.clone());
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
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MAG_FILTER,
            glow::LINEAR as i32,
        );
        let framebuffer = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(framebuffer));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(texture),
            0,
        );
        let pixels = if gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE
        {
            Err("the framebuffer for the image can't be made".to_string())
        } else {
            gl.disable(glow::SCISSOR_TEST);
            let [r, g, b, a] = background.to_normalized_gamma_f32();
            gl.clear_color(r, g, b, a);
            gl.clear(glow::COLOR_BUFFER_BIT);
            egui_glow::Painter::new(gl.clone(), "", None).map(|mut painter| {
                let size = [width, height];
                painter.paint_and_update_textures(
                    size,
                    pixels_per_point,
                    &[],
                    &first.textures_delta,
                );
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
    Ok(flip_and_unmultiply(&pixels, width as usize))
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

/// GL gives rows from the bottom up, with colors premultiplied by alpha.
/// PNG wants rows from the top, and colors without alpha in them.
fn flip_and_unmultiply(pixels: &[u8], width: usize) -> Vec<u8> {
    let mut image: Vec<u8> = pixels.chunks(width * 4).rev().flatten().copied().collect();
    for pixel in image.chunks_mut(4) {
        let alpha = pixel[3] as u32;
        if alpha == 0 {
            pixel.copy_from_slice(&[0, 0, 0, 0]);
        } else if alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = (*channel as u32 * 255 / alpha).min(255) as u8;
            }
        }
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
    fn flips_rows() {
        // 1x2: bottom row red, top row blue
        let pixels = [255, 0, 0, 255, 0, 0, 255, 255];
        assert_eq!(
            flip_and_unmultiply(&pixels, 1),
            vec![0, 0, 255, 255, 255, 0, 0, 255]
        );
    }

    #[test]
    fn unmultiplies_alpha() {
        // half see-through red, premultiplied
        assert_eq!(
            flip_and_unmultiply(&[128, 0, 0, 128], 1),
            vec![255, 0, 0, 128]
        );
        assert_eq!(flip_and_unmultiply(&[9, 9, 9, 0], 1), vec![0, 0, 0, 0]);
    }

    #[test]
    fn encodes_a_png() {
        let png = encode_png(&[1, 2, 3, 255], 1, 1).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
