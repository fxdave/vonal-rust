use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

/// `source` is the name of an icon, or a path
pub fn find_icon_file(source: &str, pixels: u32) -> Option<PathBuf> {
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
                xdg_data_dirs().iter().find_map(|dir| {
                    ["svg", "png"]
                        .iter()
                        .map(|ext| dir.join("pixmaps").join(format!("{name}.{ext}")))
                        .find(|path| path.is_file())
                })
            })
    };
    // some themes, like Adwaita, have only the symbolic variant
    let can_have_symbolic_variant = !source.ends_with("-symbolic");
    find_name(source).or_else(|| {
        can_have_symbolic_variant
            .then(|| find_name(&format!("{source}-symbolic")))
            .flatten()
    })
}

static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();

struct Theme {
    dirs: Vec<ThemeDir>,
}

/// Like `/usr/share/icons/hicolor/48x48/apps`
struct ThemeDir {
    path: PathBuf,
    icon_size: u32,
}

const SCALABLE: u32 = 0;

impl Theme {
    fn load(name: &str) -> Option<Self> {
        let mut dirs = Vec::new();
        for base in dirs_of_icon_themes() {
            let root = base.join(name);
            // `48x48/apps`, `scalable/apps` or `apps/48`
            for first in subdirs_of(&root) {
                for second in subdirs_of(&first) {
                    let icon_size = [&first, &second].iter().find_map(|dir| icon_size_of_dir(dir)).unwrap_or(SCALABLE);
                    dirs.push(ThemeDir { path: second, icon_size });
                }
            }
        }
        (!dirs.is_empty()).then_some(Self { dirs })
    }

    fn find(&self, name: &str, pixels: u32) -> Option<PathBuf> {
        let mut best: Option<(PathBuf, u32)> = None;
        for ThemeDir { path: dir, icon_size } in &self.dirs {
            for ext in ["svg", "png"] {
                let path = dir.join(format!("{name}.{ext}"));
                if !path.is_file() {
                    continue;
                }
                let size = if ext == "svg" { SCALABLE } else { (*icon_size).max(1) };
                let is_better = best
                    .as_ref()
                    .is_none_or(|(_, best_size)| rank(size, pixels) < rank(*best_size, pixels));
                if is_better {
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
        SCALABLE => (0, 0),
        size if size >= pixels => (1, size as i64),
        size => (2, -(size as i64)),
    }
}

/// The name is like `48x48`, `48x48@2` or `48`
fn icon_size_of_dir(dir: &Path) -> Option<u32> {
    let name = dir.file_name()?.to_str()?;
    let (size, scale) = match name.split_once('@') {
        Some((size, scale)) => (size, scale.trim_end_matches('x').parse().ok()?),
        None => (name, 1),
    };
    let size = size.split('x').next()?.parse::<u32>().ok()?;
    Some(size * scale)
}

fn subdirs_of(dir: &Path) -> Vec<PathBuf> {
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

/// The theme of the desktop comes first, then the ones it inherits
fn icon_themes() -> Vec<Theme> {
    let mut names = Vec::new();
    let mut next = theme_name_in_gtk_settings();
    while let Some(name) = next.take() {
        if names.contains(&name) {
            break;
        }
        next = first_inherited_theme(&name);
        names.push(name);
    }
    for fallback in ["hicolor", "Adwaita"] {
        if !names.iter().any(|name| name == fallback) {
            names.push(fallback.to_string());
        }
    }
    names.iter().filter_map(|name| Theme::load(name)).collect()
}

fn theme_name_in_gtk_settings() -> Option<String> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
    ["gtk-4.0", "gtk-3.0"].iter().find_map(|gtk| {
        let settings = fs::read_to_string(config.join(gtk).join("settings.ini")).ok()?;
        ini_value(&settings, "gtk-icon-theme-name")
    })
}

fn first_inherited_theme(theme: &str) -> Option<String> {
    dirs_of_icon_themes().iter().find_map(|base| {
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

fn xdg_data_dirs() -> Vec<PathBuf> {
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

fn dirs_of_icon_themes() -> Vec<PathBuf> {
    let home_icons = env::var_os("HOME").map(|home| PathBuf::from(home).join(".icons"));
    home_icons
        .into_iter()
        .chain(xdg_data_dirs().into_iter().map(|dir| dir.join("icons")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_of_dirs() {
        assert_eq!(icon_size_of_dir(Path::new("/x/48x48")), Some(48));
        assert_eq!(icon_size_of_dir(Path::new("/x/24x24@2")), Some(48));
        assert_eq!(icon_size_of_dir(Path::new("/x/32")), Some(32));
        assert_eq!(icon_size_of_dir(Path::new("/x/scalable")), None);
        assert_eq!(icon_size_of_dir(Path::new("/x/apps")), None);
    }

    #[test]
    fn prefers_scalable_then_big_enough() {
        let mut sizes = vec![16, SCALABLE, 64, 24, 256];
        sizes.sort_by_key(|size| rank(*size, 20));
        assert_eq!(sizes, [SCALABLE, 24, 64, 256, 16]);
    }

    #[test]
    fn reads_the_icon_theme_setting() {
        let ini = "[Settings]\ngtk-theme-name=Adwaita-dark\ngtk-icon-theme-name = Papirus\n";
        assert_eq!(ini_value(ini, "gtk-icon-theme-name"), Some("Papirus".into()));
        assert_eq!(ini_value(ini, "Inherits"), None);
    }
}
