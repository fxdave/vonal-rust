use std::{
    env, fs,
    io::Write,
    process::{Command, Stdio},
};

pub fn copy_to_clipboard(input: &str) {
    let is_wayland = env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty());
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xsel", &["-b", "-i"]),
        ("xclip", &["-selection", "c"]),
    ];

    let tool = candidates
        .iter()
        // wl-copy only works on Wayland, the X11 tools work everywhere through XWayland
        .filter(|(program, _)| is_wayland || *program != "wl-copy")
        .find(|(program, _)| is_program_in_path(program));

    match tool {
        Some((program, args)) => {
            if let Err(error) = run(program, args, input) {
                eprintln!("failed to copy with {program}: {error}");
            }
        }
        None if is_wayland => eprintln!("no wl-copy, xsel or xclip found"),
        None => eprintln!("no xsel or xclip found"),
    }
}

fn run(program: &str, args: &[&str], input: &str) -> std::io::Result<()> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes())?;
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
