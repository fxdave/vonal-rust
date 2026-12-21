use std::{
    env, fs,
    io::Write,
    process::{Command, Stdio},
};

/// Copies a PNG image, with wl-copy on Wayland or xclip on X11 (xsel can't copy images)
pub fn copy_image_to_clipboard(png: &[u8]) {
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &["--type", "image/png"]),
        ("xclip", &["-selection", "clipboard", "-t", "image/png"]),
    ];
    match find_tool(candidates) {
        Some((program, args)) => {
            if let Err(error) = run(program, args, png) {
                eprintln!("failed to copy the image with {program}: {error}");
            }
        }
        None => eprintln!("no wl-copy or xclip found to copy the image"),
    }
}

pub fn copy_to_clipboard(input: &str) {
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xsel", &["-b", "-i"]),
        ("xclip", &["-selection", "c"]),
    ];

    match find_tool(candidates) {
        Some((program, args)) => {
            if let Err(error) = run(program, args, input.as_bytes()) {
                eprintln!("failed to copy with {program}: {error}");
            }
        }
        None if is_wayland() => eprintln!("no wl-copy, xsel or xclip found"),
        None => eprintln!("no xsel or xclip found"),
    }
}

fn is_wayland() -> bool {
    env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
}

/// The first program that's installed. wl-copy only works on Wayland, the
/// X11 tools work everywhere through XWayland.
fn find_tool<'a>(candidates: &'a [(&'a str, &'a [&'a str])]) -> Option<&'a (&'a str, &'a [&'a str])> {
    let is_wayland = is_wayland();
    candidates
        .iter()
        .filter(|(program, _)| is_wayland || *program != "wl-copy")
        .find(|(program, _)| is_program_in_path(program))
}

fn run(program: &str, args: &[&str], input: &[u8]) -> std::io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input)?;
    }
    // wl-copy and xsel fork into the background to serve the clipboard, so this returns quickly
    child.wait()?;
    Ok(())
}

fn is_program_in_path(program: &str) -> bool {
    env::var("PATH")
        .unwrap_or("/".into())
        .split(':')
        .map(|dir| format!("{dir}/{program}"))
        .filter_map(|path| fs::metadata(path).ok())
        .next()
        .is_some()
}
