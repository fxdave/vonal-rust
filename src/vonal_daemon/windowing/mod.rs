use std::cell::Cell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use egui_glow::glow;
use glutin::config::ConfigTemplateBuilder;
use glutin::context::{ContextApi, ContextAttributesBuilder, Version};
use glutin::display::GetGlDisplay;
use glutin::prelude::*;
use glutin::surface::GlSurface;
use glutin_winit::GlWindow;
use raw_window_handle::{
    HasRawDisplayHandle, HasRawWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use winit::dpi::PhysicalSize;
use winit::event_loop::{EventLoop, EventLoopWindowTarget};
use winit::monitor::MonitorHandle;
use winit::platform::wayland::WindowBuilderExtWayland;
use winit::window::WindowBuilder;

pub fn create_display<TUserEvent>(
    event_loop: &EventLoop<TUserEvent>,
) -> (GlutinWindowContext, egui_glow::painter::Context) {
    let window_builder = WindowBuilder::new()
        .with_visible(false)
        .with_decorations(false)
        .with_resizable(false)
        .with_window_level(winit::window::WindowLevel::AlwaysOnTop)
        .with_inner_size(PhysicalSize {
            width: 10,
            height: 10,
        })
        .with_transparent(true)
        .with_title("Vonal")
        .with_name("vonal", "vonal");

    let template_builder = ConfigTemplateBuilder::new().with_alpha_size(8);

    let (window, gl_config) = glutin_winit::DisplayBuilder::new()
        .with_window_builder(Some(window_builder.clone()))
        .build(event_loop, template_builder, |configs| {
            // Find the config with the maximum number of samples
            configs
                .reduce(|acc, current| {
                    let is_current_transparent = current.supports_transparency().unwrap_or(false);
                    let is_acc_transparent = acc.supports_transparency().unwrap_or(false);
                    let gain_bigger_samples = current.num_samples() > acc.num_samples();

                    let case_transparency_is_not_supported =
                        !is_acc_transparent && !is_current_transparent && gain_bigger_samples;
                    let case_transparency_is_supported =
                        is_acc_transparent && is_current_transparent && gain_bigger_samples;
                    let case_transparency_become_supported =
                        !is_acc_transparent && is_current_transparent;
                    let is_current_better = case_transparency_become_supported
                        || case_transparency_is_supported
                        || case_transparency_is_not_supported;

                    if is_current_better {
                        current
                    } else {
                        acc
                    }
                })
                .unwrap()
        })
        .unwrap();

    let window = window.unwrap();
    let gl_window = unsafe { GlutinWindowContext::new(window, window_builder, gl_config) };

    let gl = unsafe {
        glow::Context::from_loader_function(|s| {
            let s = std::ffi::CString::new(s)
                .expect("failed to construct C string from string for gl proc address");

            gl_window.gl_display.get_proc_address(&s)
        })
    };

    (gl_window, gl)
}

/// The repaint interval on Wayland when no monitor tells its refresh rate (60 Hz)
const FALLBACK_FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

/// How long the compositor has to tell the monitor of a shown window
const WAYLAND_MONITOR_TIMEOUT: Duration = Duration::from_secs(1);

pub enum MonitorError {
    /// On Wayland the monitor is only known once the compositor has shown the window
    NotKnownYet,
    Failed(String),
}

pub struct GlutinWindowContext {
    pub window: winit::window::Window,
    pub gl_context: glutin::context::PossiblyCurrentContext,
    pub gl_display: glutin::display::Display,
    pub gl_surface: glutin::surface::Surface<glutin::surface::WindowSurface>,
    gl_config: glutin::config::Config,
    window_builder: WindowBuilder,
    is_visible: Cell<bool>,
    is_focused: Cell<bool>,
    /// When the current window was first drawn
    presented_at: Cell<Option<Instant>>,
    requested_size: Cell<PhysicalSize<u32>>,
    is_resized: Cell<bool>,
}

impl GlutinWindowContext {
    #[allow(unsafe_code)]
    unsafe fn new(
        winit_window: winit::window::Window,
        window_builder: WindowBuilder,
        config: glutin::config::Config,
    ) -> Self {
        let raw_window_handle = winit_window.raw_window_handle();
        let context_attributes =
            glutin::context::ContextAttributesBuilder::new().build(Some(raw_window_handle));

        // Since glutin by default tries to create OpenGL core context, which may not be
        // present we should try gles.
        let fallback_context_attributes = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::Gles(None))
            .build(Some(raw_window_handle));

        // There are also some old devices that support neither modern OpenGL nor GLES.
        // To support these we can try and create a 2.1 context.
        let legacy_context_attributes = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::OpenGl(Some(Version::new(2, 1))))
            .build(Some(raw_window_handle));

        let gl_display = config.display();
        let gl_context_candidate = unsafe {
            gl_display
                .create_context(&config, &context_attributes)
                .unwrap_or_else(|_| {
                    gl_display
                        .create_context(&config, &fallback_context_attributes)
                        .unwrap_or_else(|_| {
                            gl_display
                                .create_context(&config, &legacy_context_attributes)
                                .expect("failed to create context")
                        })
                })
        };

        let surface_attributes = winit_window.build_surface_attributes(Default::default());
        let gl_surface = gl_display
            .create_window_surface(&config, &surface_attributes)
            .unwrap();

        let gl_context = gl_context_candidate.make_current(&gl_surface).unwrap();
        set_swap_interval(
            &gl_context,
            &gl_surface,
            matches!(winit_window.raw_display_handle(), RawDisplayHandle::Wayland(_)),
        );

        GlutinWindowContext {
            window: winit_window,
            gl_context,
            gl_display,
            gl_surface,
            gl_config: config,
            window_builder,
            is_visible: Cell::new(false),
            is_focused: Cell::new(false),
            presented_at: Cell::new(None),
            requested_size: Cell::new(PhysicalSize::default()),
            is_resized: Cell::new(false),
        }
    }

    pub fn window(&self) -> &winit::window::Window {
        &self.window
    }

    pub fn resize(&self, physical_size: winit::dpi::PhysicalSize<u32>) {
        self.gl_surface.resize(
            &self.gl_context,
            physical_size.width.try_into().unwrap(),
            physical_size.height.try_into().unwrap(),
        );
    }

    /// Called at the start of every frame, before the layout sets the size with `set_size`.
    pub fn reset_size(&self) {
        // On X11 the surface is shrunk every frame and the size is set again, which keeps
        // the window manager (e.g. bspwm) placing and sizing it right. Wayland flickers with
        // that, because every size change is a new buffer the compositor shows.
        if !self.is_wayland() {
            self.resize(PhysicalSize {
                width: 10,
                height: 10,
            });
        }
    }

    pub fn set_size(&self, size: PhysicalSize<u32>) {
        if self.is_wayland() {
            if self.requested_size.get() == size {
                return;
            }
            self.requested_size.set(size);
            self.is_resized.set(true);
        }

        self.resize(size);
        self.window.set_inner_size(size);
        self.window.set_max_inner_size(Some(size));
    }

    /// Returns whether the size has changed since the last call, only on Wayland
    pub fn take_is_resized(&self) -> bool {
        self.is_resized.replace(false)
    }

    pub fn swap_buffers(&self) -> glutin::error::Result<()> {
        if self.presented_at.get().is_none() {
            self.presented_at.set(Some(Instant::now()));
        }
        self.gl_surface.swap_buffers(&self.gl_context)
    }

    /// On Wayland drawing a hidden window would show it, on X11 it's drawn while hidden too,
    /// so it has the right size and content when it's shown.
    /// How long to wait between continuous repaints, or `None` when vsync paces them (X11).
    pub fn frame_interval(&self) -> Option<Duration> {
        if !self.is_wayland() {
            return None;
        }

        // Before the compositor tells the monitor, the fastest one is used, so it's never too slow
        let refresh_rate = self
            .window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .or_else(|| {
                self.window
                    .available_monitors()
                    .filter_map(|monitor| monitor.refresh_rate_millihertz())
                    .max()
            });

        Some(match refresh_rate {
            Some(millihertz) if millihertz > 0 => {
                Duration::from_secs_f64(1000.0 / f64::from(millihertz))
            }
            // the compositor doesn't tell any refresh rate
            _ => FALLBACK_FRAME_INTERVAL,
        })
    }

    pub fn can_draw(&self) -> bool {
        self.is_visible() || !self.is_wayland()
    }

    pub fn is_wayland(&self) -> bool {
        matches!(
            self.window.raw_display_handle(),
            RawDisplayHandle::Wayland(_)
        )
    }

    pub fn is_visible(&self) -> bool {
        self.window
            .is_visible()
            .unwrap_or_else(|| self.is_visible.get())
    }

    /// Whether vonal last showed the window, which is known right away,
    /// unlike what the window system says.
    pub fn should_be_visible(&self) -> bool {
        self.is_visible.get()
    }

    pub fn set_visible(&self, visible: bool) {
        self.is_visible.set(visible);
        self.window.set_visible(visible);
        if visible {
            self.window.request_redraw();
        }
    }

    /// Wayland can't hide a window, so the presented one is replaced
    /// with a new window that stays unmapped until it's drawn again.
    pub fn recreate_hidden_window<TUserEvent>(
        &mut self,
        event_loop: &EventLoopWindowTarget<TUserEvent>,
    ) {
        if !self.is_wayland() || self.is_visible.get() || self.presented_at.get().is_none() {
            return;
        }

        let window =
            glutin_winit::finalize_window(event_loop, self.window_builder.clone(), &self.gl_config)
                .unwrap();
        let surface_attributes = window.build_surface_attributes(Default::default());
        let gl_surface = unsafe {
            self.gl_display
                .create_window_surface(&self.gl_config, &surface_attributes)
                .unwrap()
        };
        self.gl_context.make_current(&gl_surface).unwrap();
        set_swap_interval(&self.gl_context, &gl_surface, true);

        // the old surface has to be dropped before its window
        drop(std::mem::replace(&mut self.gl_surface, gl_surface));
        self.window = window;
        self.presented_at.set(None);
        self.is_focused.set(false);
        self.requested_size.set(PhysicalSize::default());
    }

    pub fn set_focused(&self, is_focused: bool) {
        self.is_focused.set(is_focused);
    }

    /// Whether the window is on the monitor the user is on.
    pub fn is_on_focused_monitor(&self) -> bool {
        if self.is_wayland() {
            // Wayland doesn't tell which monitor the user is on, but when the window doesn't
            // have the keyboard focus, the user is working somewhere else
            return self.is_focused.get();
        }

        match (self.get_focused_monitor(), self.window.current_monitor()) {
            (Ok(focused), Some(current)) => focused.position() == current.position(),
            // the window shows the error when the monitor isn't found
            _ => true,
        }
    }

    pub fn get_focused_monitor(&self) -> Result<MonitorHandle, MonitorError> {
        if self.is_wayland() {
            return self.get_wayland_monitor();
        }

        let (x, y) = self.query_pointer().ok_or_else(|| {
            MonitorError::Failed("Couldn't get the pointer position from X11.".into())
        })?;
        self.window
            .available_monitors()
            .find(|monitor| {
                let position = monitor.position();
                let size = monitor.size();

                let x_ok = position.x <= x && x < (position.x + size.width as i32);
                let y_ok = position.y <= y && y < (position.y + size.height as i32);

                x_ok && y_ok
            })
            .ok_or_else(|| {
                MonitorError::Failed(format!("No monitor is under the pointer at {x}, {y}."))
            })
    }

    /// Wayland doesn't expose the global pointer position, but the compositor tells
    /// which monitor the window is on, once it has shown the window.
    fn get_wayland_monitor(&self) -> Result<MonitorHandle, MonitorError> {
        if let Some(monitor) = self.window.current_monitor() {
            return Ok(monitor);
        }

        // with one monitor it can't be anywhere else
        let mut monitors = self.window.available_monitors();
        if let (Some(monitor), None) = (monitors.next(), monitors.next()) {
            return Ok(monitor);
        }

        match self.presented_at.get() {
            Some(presented_at) if presented_at.elapsed() > WAYLAND_MONITOR_TIMEOUT => {
                Err(MonitorError::Failed(
                    "The compositor didn't tell which monitor the window is on.".into(),
                ))
            }
            _ => Err(MonitorError::NotKnownYet),
        }
    }

    /// The pointer position on the root window, or `None` when it can't be queried.
    /// Xlib is loaded at runtime, like winit does, so vonal doesn't need libX11 on Wayland.
    fn query_pointer(&self) -> Option<(i32, i32)> {
        let RawDisplayHandle::Xlib(display) = self.window().raw_display_handle() else {
            return None;
        };
        let RawWindowHandle::Xlib(window) = self.window().raw_window_handle() else {
            return None;
        };
        let xlib = xlib()?;

        let mut root: x11_dl::xlib::Window = 0;
        let mut child: x11_dl::xlib::Window = 0;
        let (mut root_x, mut root_y, mut win_x, mut win_y) = (0, 0, 0, 0);
        let mut mask: u32 = 0;
        let is_on_screen = unsafe {
            (xlib.XQueryPointer)(
                display.display.cast::<x11_dl::xlib::Display>(),
                window.window,
                &mut root,
                &mut child,
                &mut root_x,
                &mut root_y,
                &mut win_x,
                &mut win_y,
                &mut mask,
            )
        };

        (is_on_screen != 0).then_some((root_x, root_y))
    }
}

fn set_swap_interval(
    gl_context: &glutin::context::PossiblyCurrentContext,
    gl_surface: &glutin::surface::Surface<glutin::surface::WindowSurface>,
    is_wayland: bool,
) {
    // On Wayland, vsync makes `swap_buffers` wait for the compositor's frame callback, and a
    // surface the compositor isn't showing -- because it's on another workspace, for
    // instance -- never gets one. Rendering, window recreation and `vonalc` commands all share
    // this thread, so the whole daemon froze. Without vsync nothing tears on Wayland, because
    // the compositor only shows whole frames, and `frame_interval` paces the repaints instead.
    // X11 keeps vsync, there a swap doesn't wait for the window to be shown.
    let interval = if is_wayland {
        glutin::surface::SwapInterval::DontWait
    } else {
        glutin::surface::SwapInterval::Wait(std::num::NonZeroU32::MIN)
    };
    if let Err(error) = gl_surface.set_swap_interval(gl_context, interval) {
        eprintln!("Failed to set the swap interval: {error}");
    }
}

fn xlib() -> Option<&'static x11_dl::xlib::Xlib> {
    static XLIB: OnceLock<Option<x11_dl::xlib::Xlib>> = OnceLock::new();
    XLIB.get_or_init(|| match x11_dl::xlib::Xlib::open() {
        Ok(xlib) => Some(xlib),
        Err(error) => {
            eprintln!("Failed to load Xlib: {error}");
            None
        }
    })
    .as_ref()
}
