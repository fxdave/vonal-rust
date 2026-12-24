use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn resolve(path: &str, cwd: Option<&str>) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => Path::new(cwd.unwrap_or("")).join(path),
    }
}

/// `@FILE` is replaced with the text of the file
pub fn read_if_file_argument(argument: String, cwd: Option<&str>) -> Result<String, String> {
    let Some(path) = argument.strip_prefix('@') else {
        return Ok(argument);
    };
    let file = resolve(path, cwd);
    let couldnt_read = |error: &dyn std::fmt::Display| format!("couldn't read {path}: {error}");
    // reading a pipe would freeze vonal until something is written into it
    if fs::metadata(&file).map_err(|error| couldnt_read(&error))?.is_file() {
        fs::read_to_string(file).map_err(|error| couldnt_read(&error))
    } else {
        Err(couldnt_read(&"it isn't a regular file"))
    }
}

pub fn complete_file_argument(typed: &str, cwd: Option<&str>) -> Vec<String> {
    let Some(path) = typed.strip_prefix('@') else {
        return Vec::new();
    };
    let (dir, name) = path.split_at(path.rfind('/').map_or(0, |slash| slash + 1));
    let Ok(entries) = fs::read_dir(resolve(if dir.is_empty() { "." } else { dir }, cwd)) else {
        return Vec::new();
    };
    let mut files: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name().into_string().ok()?;
            let is_unasked_hidden = file.starts_with('.') && !name.starts_with('.');
            let slash = if entry.path().is_dir() { "/" } else { "" };
            (file.starts_with(name) && !is_unasked_hidden).then(|| format!("@{dir}{file}{slash}"))
        })
        .collect();
    files.sort();
    files
}

const ICONS_OF_EXTENSIONS: &[(&str, &str)] = &[
    ("png", "image-png,image-x-generic"),
    ("jpg jpeg", "image-jpeg,image-x-generic"),
    ("gif webp bmp svg", "image-x-generic"),
    ("mp3 ogg opus flac wav m4a", "audio-x-generic"),
    ("mp4 mkv webm avi mov", "video-x-generic"),
    ("html htm", "text-html,text-x-generic"),
    ("sh py rs js ts c h cpp go", "text-x-script,text-x-generic"),
    ("pdf", "application-pdf,x-office-document"),
    ("odt doc docx rtf", "x-office-document"),
    ("ods xls xlsx csv", "x-office-spreadsheet"),
    ("odp ppt pptx", "x-office-presentation"),
    ("zip tar gz xz zst bz2 7z rar", "package-x-generic"),
];

pub fn icon_names(file: &str, cwd: Option<&str>) -> &'static str {
    let path = resolve(file, cwd);
    if path.is_dir() {
        return "folder";
    }
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    ICONS_OF_EXTENSIONS
        .iter()
        .find(|(extensions, _)| extensions.split(' ').any(|e| e == extension))
        .map_or("text-x-generic", |(_, icons)| icons)
}

pub fn abbreviate_home(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    match path.strip_prefix(home.trim_end_matches('/')) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("~{rest}"),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_file_arguments_relative_to_the_caller() {
        let dir = std::env::temp_dir().join(format!("vonal-menu-read-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("menu.jinja"), "<Row>a</Row>").unwrap();
        let cwd = dir.to_str();
        assert_eq!(read_if_file_argument("@menu.jinja".into(), cwd), Ok("<Row>a</Row>".into()));
        assert_eq!(read_if_file_argument("<Row>b</Row>".into(), cwd), Ok("<Row>b</Row>".into()));
        let error = |argument: &str| read_if_file_argument(argument.into(), cwd).unwrap_err();
        assert!(error("@nope.jinja").starts_with("couldn't read nope.jinja: No such file"));
        assert_eq!(error("@."), "couldn't read .: it isn't a regular file");
        fs::remove_dir_all(dir).unwrap();
    }
}
