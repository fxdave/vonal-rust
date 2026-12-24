use std::{ffi::OsString, fs, path::PathBuf, time::SystemTime};

/// The top level settings of vonal, where the section of a plugin would be too
const RESERVED_NAMES: [&str; 5] = [
    "plugins",
    "plugin_host",
    "window",
    "placeholder",
    "show_mode_indicator",
];

/// The directories with plugins, the first one with a plugin wins:
/// `$XDG_CONFIG_HOME` (or `~/.config`), then `$XDG_CONFIG_DIRS` (or `/etc/xdg`),
/// each with `vonal/plugins`
pub fn plugin_dirs() -> Vec<PathBuf> {
    plugin_dirs_from(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        std::env::var_os("XDG_CONFIG_DIRS"),
    )
}

fn plugin_dirs_from(
    config_home: Option<OsString>,
    home: Option<OsString>,
    config_dirs: Option<OsString>,
) -> Vec<PathBuf> {
    // the XDG specification says to ignore relative paths
    let absolute = |path: PathBuf| path.is_absolute().then_some(path);
    let config_home = config_home
        .map(PathBuf::from)
        .and_then(absolute)
        .or_else(|| home.map(|home| PathBuf::from(home).join(".config")));
    let config_dirs: Vec<PathBuf> = config_dirs
        .as_ref()
        .and_then(|dirs| dirs.to_str())
        .map(|dirs| {
            dirs.split(':')
                .map(PathBuf::from)
                .filter_map(absolute)
                .collect::<Vec<_>>()
        })
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| vec![PathBuf::from("/etc/xdg")]);
    config_home
        .into_iter()
        .chain(config_dirs)
        .map(|dir| dir.join("vonal").join("plugins"))
        .collect()
}

/// `$XDG_DATA_HOME/vonal/plugins`, with a directory for each plugin
pub fn data_home() -> PathBuf {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
            PathBuf::from(home).join(".local").join("share")
        });
    data_home.join("vonal").join("plugins")
}

/// The name of a plugin is its file name, and its section in the config
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        && !RESERVED_NAMES.contains(&name)
}

pub fn find_plugin_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    if !is_valid_name(name) {
        return None;
    }
    dirs.iter()
        .map(|dir| dir.join(format!("{name}.wasm")))
        .find(|path| path.is_file())
}

fn plugin_names_in(dirs: &[PathBuf]) -> Vec<String> {
    let mut names: Vec<String> = dirs
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "wasm" {
                return None;
            }
            Some(path.file_stem()?.to_str()?.to_string())
        })
        .filter(|name| is_valid_name(name))
        .collect();
    names.sort();
    names.dedup();
    names
}

pub fn exists(name: &str) -> bool {
    find_plugin_in(&plugin_dirs(), name).is_some()
}

pub fn describe_available() -> String {
    let dirs = plugin_dirs();
    let dir_list = dirs
        .iter()
        .map(|dir| dir.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let names = plugin_names_in(&dirs);
    if names.is_empty() {
        format!("There are no plugins (.wasm files) in {dir_list}.")
    } else {
        format!("Plugins in {dir_list}: {}.", names.join(", "))
    }
}

/// Different when the file has changed
#[derive(Clone, PartialEq, Debug)]
pub struct FileVersion {
    pub path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
}

impl FileVersion {
    pub fn of(path: PathBuf) -> Self {
        let metadata = fs::metadata(&path).ok();
        Self {
            modified: metadata.as_ref().and_then(|m| m.modified().ok()),
            len: metadata.map_or(0, |m| m.len()),
            path,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::tests::temp_dir, *};

    #[test]
    fn finds_plugins_in_the_config_dirs() {
        let home = temp_dir();
        let etc = temp_dir();
        let dirs = plugin_dirs_from(
            None,
            Some(home.clone().into()),
            Some(format!("relative:{}", etc.display()).into()),
        );
        assert_eq!(
            dirs,
            vec![
                home.join(".config/vonal/plugins"),
                etc.join("vonal/plugins")
            ]
        );
        for dir in &dirs {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(dirs[0].join("todo.wasm"), "").unwrap();
        fs::write(dirs[1].join("todo.wasm"), "").unwrap();
        fs::write(dirs[1].join("graph.wasm"), "").unwrap();
        fs::write(dirs[1].join("window.wasm"), "").unwrap();
        fs::write(dirs[1].join("notes.txt"), "").unwrap();
        assert_eq!(find_plugin_in(&dirs, "todo"), Some(dirs[0].join("todo.wasm")));
        assert_eq!(find_plugin_in(&dirs, "graph"), Some(dirs[1].join("graph.wasm")));
        assert_eq!(find_plugin_in(&dirs, "nothing"), None);
        assert_eq!(find_plugin_in(&dirs, "window"), None);
        assert_eq!(find_plugin_in(&dirs, "../graph"), None);
        assert_eq!(plugin_names_in(&dirs), vec!["graph", "todo"]);
    }

    #[test]
    fn xdg_dirs_have_defaults() {
        let dirs = plugin_dirs_from(Some("/config".into()), Some("/home/u".into()), None);
        assert_eq!(
            dirs,
            vec![
                PathBuf::from("/config/vonal/plugins"),
                PathBuf::from("/etc/xdg/vonal/plugins")
            ]
        );
        let dirs = plugin_dirs_from(Some("".into()), Some("/home/u".into()), Some("".into()));
        assert_eq!(dirs[0], PathBuf::from("/home/u/.config/vonal/plugins"));
        assert_eq!(dirs[1], PathBuf::from("/etc/xdg/vonal/plugins"));
    }
}
