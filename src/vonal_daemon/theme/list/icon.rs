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
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

use egui::{
    pos2, vec2, Color32, ColorImage, Context, Id, Rect, Sense, TextureHandle, TextureOptions,
    Ui, Vec2,
};

use super::RowUi;

/// The side of the icon of a row, in points
pub const ICON_SIZE: f32 = 18.0;

impl<'a> RowUi<'a> {
    /// A square icon at the start of a row. Without an icon, or when it's
    /// not found, the room is left empty, so the rows still line up.
    pub fn icon(&mut self, source: Option<&str>) {
        icon(self.ui, source, ICON_SIZE);
    }
}

/// A square icon of `size` points, see the module's documentation
pub fn icon(ui: &mut Ui, source: Option<&str>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let pixels = (size * ui.ctx().pixels_per_point()).round() as u32;
    let texture = source.and_then(|source| load(ui.ctx(), source, pixels, pixels));
    if let Some(texture) = texture {
        let shown = fit(texture.size_vec2(), rect.size());
        let rect = Rect::from_center_size(rect.center(), shown);
        paint(ui, &texture, rect);
    }
}

/// A picture at its own size, but at most `max_size`.
/// Gives false when it can't be loaded.
pub fn show_picture(ui: &mut Ui, source: &str, max_size: Vec2) -> bool {
    let ppp = ui.ctx().pixels_per_point();
    let pixels = |points: f32| (points * ppp).round().max(1.0) as u32;
    let Some(texture) = load(ui.ctx(), source, pixels(max_size.x), pixels(max_size.y)) else {
        return false;
    };
    let size = fit(texture.size_vec2() / ppp, max_size);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    paint(ui, &texture, rect);
    true
}

fn paint(ui: &Ui, texture: &TextureHandle, rect: Rect) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
}

/// `size`, made smaller to fit in `max_size`, keeping its shape
fn fit(size: Vec2, max_size: Vec2) -> Vec2 {
    let scale = (max_size.x / size.x).min(max_size.y / size.y).min(1.0);
    if scale.is_finite() && scale > 0.0 {
        size * scale
    } else {
        max_size
    }
}

/// The loaded textures, `None` for what isn't found
#[derive(Clone, Default)]
struct Cache(Arc<Mutex<HashMap<(String, u32, u32), Option<TextureHandle>>>>);

/// The texture of the icon or picture, at most `width` × `height` pixels
fn load(ctx: &Context, source: &str, width: u32, height: u32) -> Option<TextureHandle> {
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<Cache>(Id::new("#icons")).clone());
    let mut cache = cache.0.lock().ok()?;
    cache
        .entry((source.to_string(), width, height))
        .or_insert_with(|| {
            let path = source.split(',').map(str::trim).find_map(|source| find(source, width))?;
            let image = decode(&path, width, height)?;
            Some(ctx.load_texture(source, image, TextureOptions::LINEAR))
        })
        .clone()
}

/// The file of an icon name, or the path itself
fn find(source: &str, pixels: u32) -> Option<PathBuf> {
    if source.is_empty() {
        return None;
    }
    if source.contains('/') {
        let path = match source.strip_prefix("~/") {
            Some(rest) => PathBuf::from(env::var_os("HOME")?).join(rest),
            None => PathBuf::from(source),
        };
        return path.is_file().then_some(path);
    }
    let themes = THEMES.get_or_init(icon_themes);
    let find_name = |name: &str| {
        themes
            .iter()
            .find_map(|theme| theme.find(name, pixels))
            .or_else(|| {
                data_dirs().iter().find_map(|dir| {
                    ["svg", "png"]
                        .iter()
                        .map(|ext| dir.join("pixmaps").join(format!("{name}.{ext}")))
                        .find(|path| path.is_file())
                })
            })
    };
    // some themes have only the symbolic one, like Adwaita
    find_name(source).or_else(|| {
        (!source.ends_with("-symbolic"))
            .then(|| find_name(&format!("{source}-symbolic")))
            .flatten()
    })
}

static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();

/// The folders of an icon theme, like `/usr/share/icons/hicolor/48x48/apps`
struct Theme {
    /// with the size of their icons, 0 for scalable ones
    dirs: Vec<(PathBuf, u32)>,
}

impl Theme {
    fn load(name: &str) -> Option<Self> {
        let mut dirs = Vec::new();
        for base in icon_bases() {
            let root = base.join(name);
            // `48x48/apps`, `scalable/apps` or `apps/48`
            for first in read_dirs(&root) {
                for second in read_dirs(&first) {
                    let size = [&first, &second]
                        .iter()
                        .find_map(|dir| dir_size(dir))
                        .unwrap_or(0);
                    dirs.push((second, size));
                }
            }
        }
        (!dirs.is_empty()).then_some(Self { dirs })
    }

    /// A scalable one, or the smallest one at least as big as `pixels`,
    /// or the biggest one
    fn find(&self, name: &str, pixels: u32) -> Option<PathBuf> {
        let mut best: Option<(PathBuf, u32)> = None;
        for (dir, size) in &self.dirs {
            for ext in ["svg", "png"] {
                let path = dir.join(format!("{name}.{ext}"));
                if !path.is_file() {
                    continue;
                }
                let size = if ext == "svg" { 0 } else { (*size).max(1) };
                let better = match &best {
                    None => true,
                    Some((_, best)) => rank(size, pixels) < rank(*best, pixels),
                };
                if better {
                    best = Some((path, size));
                }
            }
        }
        best.map(|(path, _)| path)
    }
}

/// Lower is better: scalable, then big enough, then the biggest
fn rank(size: u32, pixels: u32) -> (u8, i64) {
    match size {
        0 => (0, 0),
        size if size >= pixels => (1, size as i64),
        size => (2, -(size as i64)),
    }
}

/// `48x48`, `48x48@2` or `48` as 48
fn dir_size(dir: &Path) -> Option<u32> {
    let name = dir.file_name()?.to_str()?;
    let (size, scale) = match name.split_once('@') {
        Some((size, scale)) => (size, scale.trim_end_matches('x').parse().ok()?),
        None => (name, 1),
    };
    let size = size.split('x').next()?.parse::<u32>().ok()?;
    Some(size * scale)
}

fn read_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

/// The theme of the desktop, the themes it inherits, then the usual ones
fn icon_themes() -> Vec<Theme> {
    let mut names = Vec::new();
    let mut next = user_theme();
    while let Some(name) = next.take() {
        if names.contains(&name) {
            break;
        }
        next = inherits(&name);
        names.push(name);
    }
    for fallback in ["hicolor", "Adwaita"] {
        if !names.iter().any(|name| name == fallback) {
            names.push(fallback.to_string());
        }
    }
    names.iter().filter_map(|name| Theme::load(name)).collect()
}

/// `gtk-icon-theme-name` of the GTK settings
fn user_theme() -> Option<String> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
    ["gtk-4.0", "gtk-3.0"].iter().find_map(|gtk| {
        let settings = fs::read_to_string(config.join(gtk).join("settings.ini")).ok()?;
        ini_value(&settings, "gtk-icon-theme-name")
    })
}

/// The first theme in `Inherits` of the theme's `index.theme`
fn inherits(theme: &str) -> Option<String> {
    icon_bases().iter().find_map(|base| {
        let index = fs::read_to_string(base.join(theme).join("index.theme")).ok()?;
        let parents = ini_value(&index, "Inherits")?;
        parents
            .split(',')
            .map(str::trim)
            .find(|parent| !parent.is_empty() && *parent != "hicolor")
            .map(str::to_string)
    })
}

fn ini_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        let value = value.trim().trim_matches('"');
        (name.trim() == key && !value.is_empty()).then(|| value.to_string())
    })
}

/// `$XDG_DATA_HOME` and `$XDG_DATA_DIRS`
fn data_dirs() -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from);
    let mut dirs: Vec<PathBuf> = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(home.clone()?.join(".local/share")))
        .into_iter()
        .collect();
    let system = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    dirs
}

fn icon_bases() -> Vec<PathBuf> {
    let home_icons = env::var_os("HOME").map(|home| PathBuf::from(home).join(".icons"));
    home_icons
        .into_iter()
        .chain(data_dirs().into_iter().map(|dir| dir.join("icons")))
        .collect()
}

/// The image of an SVG or PNG file, at most `width` × `height` pixels.
/// Symbolic icons are drawn light, for the dark window.
fn decode(path: &Path, width: u32, height: u32) -> Option<ColorImage> {
    let bytes = fs::read(path).ok()?;
    let is_svg = path.extension().is_some_and(|ext| ext == "svg") || bytes.starts_with(b"<");
    let mut image = if is_svg {
        decode_svg(&bytes, width, height)?
    } else {
        shrink(decode_png(&bytes)?, width, height)
    };
    let symbolic = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.ends_with("-symbolic"));
    if symbolic {
        for pixel in &mut image.pixels {
            *pixel = Color32::from_rgba_unmultiplied(220, 220, 220, pixel.a());
        }
    }
    Some(image)
}

fn decode_svg(bytes: &[u8], width: u32, height: u32) -> Option<ColorImage> {
    use egui_extras::image::{load_svg_bytes, load_svg_bytes_with_size, FitTo};
    // its own size gives its shape, then it's drawn as big as it fits
    let [w, h] = load_svg_bytes(bytes).ok()?.size;
    let scale = (width as f32 / w as f32).min(height as f32 / h as f32);
    let side = |side: usize| ((side as f32 * scale).round() as u32).max(1);
    load_svg_bytes_with_size(bytes, FitTo::Size(side(w), side(h))).ok()
}

fn decode_png(bytes: &[u8]) -> Option<ColorImage> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    let data = &buffer[..info.buffer_size()];
    let size = [info.width as usize, info.height as usize];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data.chunks(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|g| [*g, *g, *g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    (rgba.len() == size[0] * size[1] * 4).then(|| ColorImage::from_rgba_unmultiplied(size, &rgba))
}

/// A big image made smaller by averaging, so it isn't grainy when it's
/// drawn small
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
            // the pixels are premultiplied, so they average as they are
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage { size, pixels }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_of_dirs() {
        assert_eq!(dir_size(Path::new("/x/48x48")), Some(48));
        assert_eq!(dir_size(Path::new("/x/24x24@2")), Some(48));
        assert_eq!(dir_size(Path::new("/x/32")), Some(32));
        assert_eq!(dir_size(Path::new("/x/scalable")), None);
        assert_eq!(dir_size(Path::new("/x/apps")), None);
    }

    #[test]
    fn prefers_scalable_then_big_enough() {
        let mut sizes = vec![16, 0, 64, 24, 256];
        sizes.sort_by_key(|size| rank(*size, 20));
        assert_eq!(sizes, [0, 24, 64, 256, 16]);
    }

    #[test]
    fn fits_keeping_the_shape() {
        assert_eq!(fit(vec2(200.0, 100.0), vec2(50.0, 50.0)), vec2(50.0, 25.0));
        assert_eq!(fit(vec2(10.0, 20.0), vec2(50.0, 50.0)), vec2(10.0, 20.0));
    }

    #[test]
    fn reads_the_icon_theme_setting() {
        let ini = "[Settings]\ngtk-theme-name=Adwaita-dark\ngtk-icon-theme-name = Papirus\n";
        assert_eq!(ini_value(ini, "gtk-icon-theme-name"), Some("Papirus".into()));
        assert_eq!(ini_value(ini, "Inherits"), None);
    }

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
        assert_eq!(find(path, 18), Some(svg.clone()));
        let image = decode(&svg, 18, 18).unwrap();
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
        let image = decode(&png_path, 16, 16).unwrap();
        assert_eq!(image.size, [16, 8]);
        assert_eq!(image.pixels[0], Color32::from_rgb(200, 200, 200));

        assert_eq!(find(&format!("{}/nope.png", dir.display()), 18), None);
        assert_eq!(find("", 18), None);
        fs::remove_dir_all(dir).unwrap();
    }
}
