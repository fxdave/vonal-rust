use std::error::Error;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::{fs, os::unix::net::UnixListener, sync::mpsc, time::Duration, time::Instant};
use std::{os::unix::net::UnixStream, thread};

use crate::config::ConfigError;
use common::{Command, Commands};
use config::watcher::ConfigEvent;
use config::ConfigBuilder;
use derive_more::{Display, Error};
use egui_glow::glow::{self};
use egui_glow::painter::Context;
use windowing::GlutinWindowContext;
use winit::event::{Event, StartCause, WindowEvent};
use winit::event_loop::{ControlFlow, EventLoop, EventLoopBuilder, EventLoopWindowTarget};
use winit::platform::run_return::EventLoopExtRunReturn;

mod app;
#[path = "../common.rs"]
mod common;
mod config;
mod plugins;
mod theme;
mod utils;
mod windowing;

fn main() {
    let mut app = app::App::new();

    let (tx, rx) = mpsc::channel();
    let tx_clone = tx.clone();

    // start listening for vonalc commands
    thread::spawn(move || {
        if let Err(error) = start_socket(&tx_clone) {
            tx_clone.send(UserEvent::Quit).unwrap();
            eprintln!("Exiting because of this error: {error:?}");
        }
    });

    // start listening for config file changes
    // a wrong config, e.g. a plugin which isn't installed anymore, is shown
    // in the window, like when the config is saved
    match app.configure(ConfigBuilder::new_safe()) {
        Ok(config_builder) => config_builder.save().unwrap(),
        Err(error) => app.set_error(Some(describe_config_error(error))),
    }
    thread::spawn(move || {
        if let Err(error) = start_config_watcher(&tx) {
            tx.send(UserEvent::Quit).unwrap();
            eprintln!("Config watcher is closing: {error:?}");
        }
    });

    start_gui(app, rx);
}

fn start_socket(tx: &mpsc::Sender<UserEvent>) -> Result<(), Box<dyn Error>> {
    let socket = common::socket_path();

    if UnixStream::connect(&socket).is_ok() {
        return Err(Box::new(SocketError {
            message: format!("One daemon is already listening on {}", socket.display()),
        }));
    }

    // Delete old socket if necessary
    if socket.exists() {
        fs::remove_file(&socket)?;
    }

    // Bind to socket
    let stream = UnixListener::bind(&socket).map_err(|error| SocketError {
        message: format!("Failed to bind socket {}: {error}", socket.display()),
    })?;

    eprintln!("Server started on {}, waiting for clients", socket.display());

    // Iterate over clients, blocks if no client available
    for client in stream.incoming() {
        // A single misbehaving client must never take the daemon down, so
        // per-client failures are logged and skipped instead of returned.
        let mut stream = match client {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("Failed to accept a client: {error}");
                continue;
            }
        };

        // Without a timeout, a client that connects but never writes blocks
        // this loop forever, silently freezing every command that follows.
        if let Err(error) = stream.set_read_timeout(Some(Duration::from_secs(2))) {
            eprintln!("Failed to set a read timeout: {error}");
        }

        // Read the whole message. A single read can return a partial one,
        // which then fails to decode.
        let mut buffer = Vec::new();
        if let Err(error) = stream.read_to_end(&mut buffer) {
            eprintln!("Failed to read from a client: {error}");
            continue;
        }

        match bincode::deserialize(&buffer) {
            Ok(commands) => {
                let commands: Commands = commands;
                // a plugin answers its command on the same connection
                let wants_answer = commands
                    .0
                    .iter()
                    .any(|command| matches!(command, Command::Plugin { .. }));
                let client = wants_answer.then_some(stream);
                tx.send(UserEvent::CliCommands(commands, client))?
            }
            Err(error) => {
                eprintln!("Failed to decode a command ({} bytes): {error}", buffer.len());
            }
        }
    }

    Ok(())
}

#[derive(Default, Debug, Display, Error)]
#[display(fmt = "{message}")]
struct SocketError {
    message: String,
}

/// Whether egui is running a frame on the event loop thread
static IS_IN_FRAME: AtomicBool = AtomicBool::new(false);

fn start_gui(mut app: app::App, rx: mpsc::Receiver<UserEvent>) {
    let mut event_loop: EventLoop<UserEvent> = EventLoopBuilder::with_user_event().build();
    let (mut gl_window, gl) = windowing::create_display(&event_loop);
    let gl = std::sync::Arc::new(gl);
    let mut egui_glow = egui_glow::EguiGlow::new(&event_loop, gl.clone(), None);
    egui_glow.egui_ctx.set_fonts(theme::fonts());

    // Background work, like a plugin's command, asks egui for a repaint when it's done.
    // That has to wake the event loop, otherwise the result only shows on the next input.
    let repaint_proxy = std::sync::Mutex::new(event_loop.create_proxy());
    egui_glow.egui_ctx.set_request_repaint_callback(move |info| {
        // during a frame the requested repaint is already scheduled, and paced, by `redraw`
        if info.after.is_zero() && !IS_IN_FRAME.load(Ordering::Relaxed) {
            if let Ok(proxy) = repaint_proxy.lock() {
                let _ = proxy.send_event(UserEvent::Repaint);
            }
        }
    });

    let proxy = event_loop.create_proxy();

    thread::spawn(move || {
        while let Ok(message) = rx.recv() {
            proxy.send_event(message).expect("Couldn't send message");
        }
    });

    event_loop.run_return(|event, event_loop, control_flow| {
        handle_platform_event(
            event,
            event_loop,
            control_flow,
            &mut app,
            &mut egui_glow,
            &mut gl_window,
            gl.clone(),
        )
    });
}

fn handle_platform_event(
    event: Event<UserEvent>,
    event_loop: &EventLoopWindowTarget<UserEvent>,
    control_flow: &mut ControlFlow,
    app: &mut app::App,
    egui_glow: &mut egui_glow::EguiGlow,
    gl_window: &mut GlutinWindowContext,
    gl: Arc<Context>,
) {
    gl_window.recreate_hidden_window(event_loop);

    match event {
        Event::RedrawRequested(_) => {
            *control_flow = if gl_window.can_draw() {
                redraw(app, egui_glow, gl_window, gl)
            } else {
                ControlFlow::Wait
            };
        }
        Event::WindowEvent { window_id, event } if window_id == gl_window.window().id() => {
            match event {
                WindowEvent::CloseRequested | WindowEvent::Destroyed => {
                    gl_window.set_visible(false);
                }
                WindowEvent::Focused(is_focused) => gl_window.set_focused(is_focused),
                WindowEvent::Resized(ref physical_size) => {
                    gl_window.resize(*physical_size);
                }
                WindowEvent::ScaleFactorChanged {
                    ref new_inner_size, ..
                } => {
                    gl_window.resize(**new_inner_size);
                }
                _ => {}
            }

            if gl_window.is_visible() {
                let event_response = egui_glow.on_event(&event);
                if event_response.repaint {
                    gl_window.window().request_redraw();
                }
            }
        }
        Event::LoopDestroyed => {
            egui_glow.destroy();
        }
        Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
            gl_window.window().request_redraw();
        }
        Event::UserEvent(UserEvent::CliCommands(commands, client)) => {
            parse_cli(commands.0, client, event_loop, gl_window, app);
        }
        Event::UserEvent(UserEvent::Repaint) => {
            if gl_window.can_draw() {
                gl_window.window().request_redraw();
            }
        }
        Event::UserEvent(UserEvent::Quit) => control_flow.set_exit(),
        Event::UserEvent(UserEvent::ConfigEvent(event)) => match event {
            ConfigEvent::Created => println!("Config file created"),
            ConfigEvent::Deleted => println!("Config file deleted"),
            ConfigEvent::Modified => {
                println!("Config file modified");
                let result = ConfigBuilder::new().and_then(|builder| app.configure(builder));
                match result {
                    Ok(_) => {
                        println!("Config has reloaded");
                        app.set_error(None);
                    }
                    Err(error) => app.set_error(Some(describe_config_error(error))),
                }
                gl_window.window().request_redraw();
            }
            ConfigEvent::None => (),
        },
        _ => {}
    }

    // e.g. Escape, `vonalc hide`, toggle or closing the window
    app.set_window_visible(gl_window.should_be_visible());
}

fn describe_config_error(error: ConfigError) -> String {
    match error {
        ConfigError::BadEntryError {
            message: Some(message),
            ..
        } => message,
        ConfigError::BadEntryError {
            name,
            message: None,
        } => format!("Wrong config file entry at {name}."),
        ConfigError::ParseError => "Config syntax error".to_string(),
    }
}

fn parse_cli(
    commands: Vec<Command>,
    mut client: Option<UnixStream>,
    event_loop: &EventLoopWindowTarget<UserEvent>,
    gl_window: &mut GlutinWindowContext,
    app: &mut app::App,
) {
    for command in commands {
        match command {
            Command::Show => bring_window(event_loop, gl_window),
            Command::Hide => hide_window(gl_window),
            Command::Toggle => toggle_window(event_loop, gl_window),
            Command::SetQuery { query } => {
                app.query = query;
                app.reset_search_input_cursor = true;
                gl_window.window().request_redraw();
            }
            Command::Restart => restart(),
            Command::Plugin { name, args, stdin } => {
                let Some(client) = client.take() else {
                    continue;
                };
                let client = plugins::PluginClient::new(client);
                if app.run_plugin_command(&name, args, stdin, client) {
                    // where the user is, like `show`, also from another workspace
                    bring_window(event_loop, gl_window);
                    gl_window.window().focus_window();
                }
                gl_window.window().request_redraw();
            }
        }
    }
}

fn restart() {
    println!("Restarting. ");
    use std::os::unix::process::CommandExt;
    std::process::Command::new("/proc/self/exe").exec();
    std::process::exit(0);
}

/// Hides the window only when it's where the user is, otherwise it's brought there.
fn toggle_window(
    event_loop: &EventLoopWindowTarget<UserEvent>,
    gl_window: &mut GlutinWindowContext,
) {
    if gl_window.is_visible() && gl_window.is_on_focused_monitor() {
        hide_window(gl_window);
    } else {
        bring_window(event_loop, gl_window);
    }
}

/// Shows the window where the user is, also when it's open somewhere else
fn bring_window(
    event_loop: &EventLoopWindowTarget<UserEvent>,
    gl_window: &mut GlutinWindowContext,
) {
    if !gl_window.is_visible() || gl_window.is_on_focused_monitor() {
        show_window(gl_window, true);
    } else if gl_window.is_wayland() {
        // The compositor decides where a window goes and puts a new one where the user is
        gl_window.set_visible(false);
        gl_window.recreate_hidden_window(event_loop);
        show_window(gl_window, true);
    } else {
        show_window(gl_window, true);
        gl_window.window().focus_window();
    }
}

fn hide_window(gl_window: &GlutinWindowContext) {
    gl_window.set_visible(false);
}

fn show_window(gl_window: &GlutinWindowContext, show: bool) {
    gl_window.set_visible(show);
    // when the monitor isn't found, the window shows the error itself
    if let Ok(monitor) = gl_window.get_focused_monitor() {
        gl_window.window().set_outer_position(monitor.position());
    }
}

fn redraw(
    app: &mut app::App,
    egui_glow: &mut egui_glow::EguiGlow,
    gl_window: &GlutinWindowContext,
    gl: Arc<Context>,
) -> ControlFlow {
    let scale_factor = gl_window.window().scale_factor() as f32 * app.config.scale_factor;
    IS_IN_FRAME.store(true, Ordering::Relaxed);
    let repaint_after = egui_glow.run(gl_window.window(), |egui_ctx| {
        #[allow(clippy::cast_possible_truncation)]
        egui_ctx.set_pixels_per_point(scale_factor);
        app.update(egui_ctx, gl_window);
    });
    IS_IN_FRAME.store(false, Ordering::Relaxed);

    // the layout was made for the old size, so it's only drawn in the next frame
    if gl_window.take_is_resized() {
        gl_window.window().request_redraw();
        return ControlFlow::Poll;
    }
    let control_flow = if repaint_after.is_zero() {
        match gl_window.frame_interval() {
            // vsync paces the loop
            None => {
                gl_window.window().request_redraw();
                ControlFlow::Poll
            }
            // Without vsync the loop would spin as fast as the GPU allows and starve
            // `vonalc` commands. No `request_redraw` here: a pending redraw is delivered
            // without waiting, so the next frame is requested on `ResumeTimeReached`.
            Some(interval) => match Instant::now().checked_add(interval) {
                Some(instant) => ControlFlow::WaitUntil(instant),
                None => ControlFlow::Poll,
            },
        }
    } else if let Some(instant) = Instant::now().checked_add(repaint_after) {
        ControlFlow::WaitUntil(instant)
    } else {
        ControlFlow::Wait
    };

    unsafe {
        use glow::HasContext as _;
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        gl.clear(glow::COLOR_BUFFER_BIT);
    }

    // draw things behind egui here
    egui_glow.paint(gl_window.window());
    // draw things on top of egui here

    // a plugin asked for an image, like of a graph
    utils::screenshot::handle_request(&gl, &egui_glow.egui_ctx);
    if let Err(error) = gl_window.swap_buffers() {
        eprintln!("Failed to present a frame: {error}");
    }

    control_flow
}

fn start_config_watcher(tx: &mpsc::Sender<UserEvent>) -> Result<(), Box<dyn Error>> {
    let mut watcher = config::watcher::Watcher::new()?;

    for event in watcher.get_stream() {
        tx.send(UserEvent::ConfigEvent(event))?;
    }

    Ok(())
}

#[derive(Debug)]
enum UserEvent {
    Quit,
    /// egui asked for a repaint from outside a frame
    Repaint,
    /// The client waits for an answer, if it sent a plugin's command
    CliCommands(Commands, Option<UnixStream>),
    ConfigEvent(ConfigEvent),
}
