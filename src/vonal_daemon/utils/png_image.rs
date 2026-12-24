use std::io::Cursor;

use egui::ColorImage;
use png::{ColorType, DecodingError, Transformations};

/// `check_size` runs before memory is allocated for the pixels
pub fn decode_png(png: &[u8], check_size: impl FnOnce(u32, u32) -> Result<(), String>) -> Result<ColorImage, String> {
    let describe = |error: DecodingError| format!("not a PNG image: {error}");
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(describe)?;
    check_size(reader.info().width, reader.info().height)?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).map_err(describe)?;
    let data = &buffer[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        ColorType::Rgba => data.to_vec(),
        ColorType::Rgb => data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        ColorType::GrayscaleAlpha => data.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        ColorType::Grayscale => data.iter().flat_map(|gray| [*gray, *gray, *gray, 255]).collect(),
        ColorType::Indexed => return Err("an indexed PNG which couldn't be expanded".into()),
    };
    let size = [info.width as usize, info.height as usize];
    if rgba.len() != size[0] * size[1] * 4 {
        return Err("a PNG image with missing pixels".into());
    }
    Ok(ColorImage::from_rgba_unmultiplied(size, &rgba))
}
