use std::{fs, path::Path};

use egui::{Color32, ColorImage};

use crate::utils::png_image::decode_png;

/// At most `width` × `height` pixels
pub fn load_image(path: &Path, width: u32, height: u32) -> Option<ColorImage> {
    let bytes = fs::read(path).ok()?;
    let is_svg = path.extension().is_some_and(|ext| ext == "svg") || bytes.starts_with(b"<");
    let mut image = if is_svg {
        decode_svg(&bytes, width, height)?
    } else {
        shrink(decode_png(&bytes, |_, _| Ok(())).ok()?, width, height)
    };
    let is_symbolic = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.ends_with("-symbolic"));
    if is_symbolic {
        for pixel in &mut image.pixels {
            *pixel = with_color_for_dark_window(*pixel);
        }
    }
    Some(image)
}

fn decode_svg(bytes: &[u8], width: u32, height: u32) -> Option<ColorImage> {
    use egui_extras::image::{load_svg_bytes, load_svg_bytes_with_size, FitTo};
    let [w, h] = load_svg_bytes(bytes).ok()?.size;
    let scale = (width as f32 / w as f32).min(height as f32 / h as f32);
    let side = |side: usize| ((side as f32 * scale).round() as u32).max(1);
    load_svg_bytes_with_size(bytes, FitTo::Size(side(w), side(h))).ok()
}

fn with_color_for_dark_window(pixel: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(220, 220, 220, pixel.a())
}

/// Averages the pixels, so the image isn't grainy when it's drawn small
fn shrink(image: ColorImage, width: u32, height: u32) -> ColorImage {
    let [w, h] = image.size;
    let factor = (w as f32 / width as f32)
        .max(h as f32 / height as f32)
        .floor() as usize;
    if factor < 2 {
        return image;
    }
    let size = [w / factor, h / factor];
    let mut pixels = Vec::with_capacity(size[0] * size[1]);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let mut sum = [0u32; 4];
            for dy in 0..factor {
                for dx in 0..factor {
                    let p = image.pixels[(y * factor + dy) * w + x * factor + dx];
                    for (s, c) in sum.iter_mut().zip(p.to_array()) {
                        *s += c as u32;
                    }
                }
            }
            let n = (factor * factor) as u32;
            let [r, g, b, a] = sum.map(|s| (s / n) as u8);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage { size, pixels }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::{super::icon_theme::find_icon_file, *};

    #[test]
    fn loads_files_and_finds_nothing_for_missing_ones() {
        let dir = env::temp_dir().join(format!("vonal-icon-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let svg = dir.join("dot.svg");
        fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#,
        )
        .unwrap();
        let path = svg.to_str().unwrap();
        assert_eq!(find_icon_file(path, 18), Some(svg.clone()));
        let image = load_image(&svg, 18, 18).unwrap();
        assert_eq!(image.size, [18, 9]);

        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 64, 32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&vec![200; 64 * 32 * 3]).unwrap();
        }
        let png_path = dir.join("big.png");
        fs::write(&png_path, png).unwrap();
        let image = load_image(&png_path, 16, 16).unwrap();
        assert_eq!(image.size, [16, 8]);
        assert_eq!(image.pixels[0], Color32::from_rgb(200, 200, 200));

        assert_eq!(find_icon_file(&format!("{}/nope.png", dir.display()), 18), None);
        assert_eq!(find_icon_file("", 18), None);
        fs::remove_dir_all(dir).unwrap();
    }
}
