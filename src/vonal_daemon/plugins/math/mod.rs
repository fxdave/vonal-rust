use egui::{
    plot::{Line, Plot, PlotBounds, PlotPoints},
    Color32, Ui,
};
use poll_promise::Promise;
use std::{
    process::{Command, Stdio},
    thread,
};

use super::{Plugin, PluginContext};
use crate::{
    config::{ConfigBuilder, ConfigError},
    theme::list::List,
    utils::clipboard::copy_to_clipboard,
};

mod graph;
use graph::{Equation, EquationKind, Graph, Samples};

#[derive(Default)]
pub struct Math {
    promise: Option<Promise<MathResult>>,
    previous_query: Option<String>,
    result: Option<MathResult>,
    /// The plot forgets its zoom and pan once, when a new equation is shown.
    reset_plot: bool,
    config_prefix: String,
    config_python_header: String,
    config_graph: GraphConfig,
}

#[derive(Default, Clone)]
struct GraphConfig {
    x_range: [f64; 2],
    y_range: [f64; 2],
    samples: usize,
    grid_samples: usize,
    height: f32,
}

#[derive(Clone)]
struct CommandResult {
    stdout: String,
    stderr: String,
}

#[derive(Clone)]
enum MathResult {
    Text(CommandResult),
    Graph(GraphResult),
}

#[derive(Clone)]
struct GraphResult {
    equation: Equation,
    graph: Graph,
    /// The sampled area as `[x_min, x_max, y_min, y_max]`
    region: [f64; 4],
    /// The view when the equation is shown first
    home: [f64; 4],
    /// Set when the whole graph failed, like a NameError
    error: Option<String>,
    /// False for results of zoom and pan
    is_new: bool,
}

impl Math {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts python in the background
    fn start(&mut self, egui_ctx: egui::Context, job: Job) {
        let (sender, promise) = Promise::new();
        let header = self.config_python_header.clone();
        let config = self.config_graph.clone();
        thread::spawn(move || {
            sender.send(job.run(&header, &config));
            egui_ctx.request_repaint();
        });
        self.promise = Some(promise);
    }

    fn show_graph(&mut self, ui: &mut Ui, result: &GraphResult) -> Option<Job> {
        let [x0, x1, y0, y1] = result.home;
        let mut plot = Plot::new("math_graph")
            .height(self.config_graph.height)
            .include_x(x0)
            .include_x(x1)
            .include_y(y0)
            .include_y(y1);
        if result.equation.kind == EquationKind::Implicit {
            plot = plot.data_aspect(1.0);
        }
        if self.reset_plot {
            plot = plot.reset();
            self.reset_plot = false;
        }
        let response = plot.show(ui, |plot_ui| {
            // egui panics when the view gets too big or too small for f64,
            // so zooming and panning stop at a limit
            if let Some(safe) = safe_bounds(&plot_ui.plot_bounds()) {
                if safe != plot_ui.plot_bounds() {
                    plot_ui.set_plot_bounds(safe);
                }
            }
            for line in &result.graph.lines {
                plot_ui.line(
                    Line::new(PlotPoints::new(line.clone()))
                        .color(Color32::from_rgb(100, 180, 255))
                        .width(2.0_f32),
                );
            }
        });
        if let Some(error) = &result.error {
            ui.colored_label(Color32::from_white_alpha(64), error);
        }

        // sample again when the view moved away from the sampled area
        let dragging = ui.input(|i| i.pointer.any_down());
        if self.promise.is_some() || dragging {
            return None;
        }
        let visible = bounds_to_region(response.transform.bounds());
        let [rx0, rx1, ry0, ry1] = result.region;
        let differs = |a: f64, b: f64, size: f64| (a - b).abs() > size.abs() * 0.02;
        let x_moved = differs(visible[0], rx0, rx1 - rx0) || differs(visible[1], rx1, rx1 - rx0);
        let y_moved = differs(visible[2], ry0, ry1 - ry0) || differs(visible[3], ry1, ry1 - ry0);
        let moved = match result.equation.kind {
            EquationKind::YOfX => x_moved,
            EquationKind::XOfY => y_moved,
            EquationKind::Implicit => x_moved || y_moved,
        };
        if !moved || visible.iter().any(|v| !v.is_finite()) {
            return None;
        }
        Some(Job::Graph {
            equation: result.equation.clone(),
            region: visible,
            home: result.home,
            is_new: false,
        })
    }
}

impl Plugin for Math {
    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext) {
        if !ctx.query.starts_with(&self.config_prefix) {
            return;
        }

        if self.previous_query.as_deref() != Some(ctx.query.as_str()) {
            let expression = ctx
                .query
                .trim_start_matches(&self.config_prefix)
                .to_string();
            let job = match Equation::parse(&expression) {
                Some(equation) => {
                    let region = self.first_region(&equation, ui.available_width());
                    Job::Graph {
                        equation,
                        region,
                        home: region,
                        is_new: true,
                    }
                }
                None => Job::Text(expression),
            };
            self.start(ui.ctx().clone(), job);
            self.previous_query = Some(ctx.query.clone());
        }

        if let Some(result) = self.promise.as_ref().and_then(|p| p.ready()) {
            if let MathResult::Graph(GraphResult { is_new: true, .. }) = result {
                self.reset_plot = true;
            }
            self.result = Some(result.clone());
            self.promise = None;
        }

        match self.result.clone() {
            Some(MathResult::Graph(result)) => {
                if let Some(job) = self.show_graph(ui, &result) {
                    self.start(ui.ctx().clone(), job);
                }
            }
            Some(MathResult::Text(result)) => {
                if !result.stdout.is_empty() {
                    ui.colored_label(Color32::from_white_alpha(255), shorten(&result.stdout));
                }
                if !result.stderr.is_empty() {
                    ui.colored_label(Color32::from_white_alpha(64), shorten(&result.stderr));
                }
                let stdout_to_copy = result.stdout;
                ui.add(
                    List::new()
                        .with_initally_selected_row(-1)
                        .with_builder(|ui| {
                            ui.row(|ui| {
                                if ui.secondary_action("Copy").activated {
                                    copy_to_clipboard(&stdout_to_copy)
                                }
                            });
                        }),
                );
            }
            None => {}
        }

        ctx.break_flow();
    }

    fn before_search(&mut self, ctx: &mut PluginContext) {
        if ctx.query.starts_with('=') {
            ctx.break_flow();
        }
    }

    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        builder.group("math_plugin", |builder| {
            self.config_prefix = builder.get_or_create("prefix", "=".to_string())?;
            self.config_python_header =
                builder.get_or_create("python_header", "from math import *".to_string())?;
            let x_min = builder.get_or_create("graph_x_min", -10.0)?;
            let x_max = builder.get_or_create("graph_x_max", 10.0)?;
            let y_min = builder.get_or_create("graph_y_min", -10.0)?;
            let y_max = builder.get_or_create("graph_y_max", 10.0)?;
            self.config_graph = GraphConfig {
                x_range: [x_min, x_max],
                y_range: [y_min, y_max],
                samples: builder.get_or_create("graph_samples", 500usize)?.max(2),
                grid_samples: builder.get_or_create("graph_grid_samples", 200usize)?.max(2),
                height: builder.get_or_create("graph_height", 300.0)?,
            };
            Ok(())
        })?;
        // show the new settings
        self.previous_query = None;

        Ok(builder)
    }
}

impl Math {
    /// The area to sample when an equation is shown first.
    /// Implicit equations keep the aspect ratio, so circles are round.
    fn first_region(&self, equation: &Equation, width: f32) -> [f64; 4] {
        let [x0, x1] = self.config_graph.x_range;
        let [y0, y1] = self.config_graph.y_range;
        if equation.kind != EquationKind::Implicit {
            return [x0, x1, y0, y1];
        }
        let aspect = (width / self.config_graph.height.max(1.0)) as f64;
        let (w, h) = (x1 - x0, y1 - y0);
        if w / h < aspect {
            let pad = (h * aspect - w) / 2.0;
            [x0 - pad, x1 + pad, y0, y1]
        } else {
            let pad = (w / aspect - h) / 2.0;
            [x0, x1, y0 - pad, y1 + pad]
        }
    }
}

fn bounds_to_region(bounds: &PlotBounds) -> [f64; 4] {
    let [x0, y0] = bounds.min();
    let [x1, y1] = bounds.max();
    [x0, x1, y0, y1]
}

/// A long result would make the window huge, so only its start is shown.
/// Copy still copies all of it.
fn shorten(text: &str) -> String {
    const MAX_CHARS: usize = 1000;
    const MAX_LINES: usize = 20;
    let mut short: String = text.lines().take(MAX_LINES).collect::<Vec<_>>().join("\n");
    if let Some((at, _)) = short.char_indices().nth(MAX_CHARS) {
        short.truncate(at);
    }
    if short.len() < text.trim_end().len() {
        short.push_str(" …");
    }
    short
}

/// How far the view can go from 0. egui pans with f32 math (pixels times
/// units per pixel), which overflows to NaN when the view is wider than
/// about 1e38 units per pixel, and then the plot panics.
const VIEW_LIMIT: f64 = 1e30;

/// Keeps one axis of the view inside `VIEW_LIMIT`, and wide enough that its
/// ends are still different numbers. Inside the limits it gives back the same
/// numbers. None when it's not a number, like before the first frame.
fn safe_axis(min: f64, max: f64) -> Option<(f64, f64)> {
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    // halves first, so it can't overflow
    let center = (min * 0.5 + max * 0.5).clamp(-VIEW_LIMIT, VIEW_LIMIT);
    let smallest = center.abs().max(1.0) * 1e-9;
    let half = max * 0.5 - min * 0.5;
    if center == min * 0.5 + max * 0.5 && (smallest..=VIEW_LIMIT).contains(&half) {
        return Some((min, max));
    }
    let half = half.clamp(smallest, VIEW_LIMIT);
    Some((center - half, center + half))
}

fn safe_bounds(bounds: &PlotBounds) -> Option<PlotBounds> {
    let [x0, y0] = bounds.min();
    let [x1, y1] = bounds.max();
    let (x0, x1) = safe_axis(x0, x1)?;
    let (y0, y1) = safe_axis(y0, y1)?;
    Some(PlotBounds::from_min_max([x0, y0], [x1, y1]))
}

/// Work for the background thread
enum Job {
    Text(String),
    Graph {
        equation: Equation,
        region: [f64; 4],
        home: [f64; 4],
        is_new: bool,
    },
}

impl Job {
    fn run(self, header: &str, config: &GraphConfig) -> MathResult {
        match self {
            Job::Text(expression) => {
                MathResult::Text(run_python(&[format!("{header}\nprint({expression})")]))
            }
            Job::Graph {
                equation,
                region,
                mut home,
                is_new,
            } => {
                let [x0, x1, y0, y1] = region;
                let (n, m) = match equation.kind {
                    EquationKind::YOfX | EquationKind::XOfY => (config.samples, 0),
                    EquationKind::Implicit => {
                        // square cells, grid_samples along the longer side
                        let long = config.grid_samples as f64;
                        let ratio = (x1 - x0) / (y1 - y0);
                        if ratio >= 1.0 {
                            (config.grid_samples, (long / ratio).ceil().max(2.0) as usize)
                        } else {
                            ((long * ratio).ceil().max(2.0) as usize, config.grid_samples)
                        }
                    }
                };
                let (a, b) = match equation.kind {
                    EquationKind::XOfY => ([y0, y1], [x0, x1]),
                    _ => ([x0, x1], [y0, y1]),
                };
                let args: Vec<String> = [
                    graph::PYTHON_PROGRAM,
                    header,
                    equation.mode(),
                    &equation.lhs,
                    &equation.rhs,
                ]
                .iter()
                .map(|s| s.to_string())
                .chain([a[0], a[1], b[0], b[1]].iter().map(|v| v.to_string()))
                .chain([n, m].iter().map(|v| v.to_string()))
                .collect();
                let output = run_python(&args);
                let samples = match Samples::parse(&output.stdout) {
                    Ok(samples) => samples,
                    // the first time it shows what python said, like a SyntaxError
                    Err(_) if is_new => return MathResult::Text(output),
                    // after zoom or pan, the graph stays with a short error
                    Err(error) => Samples {
                        error: Some(match output.stderr.lines().last() {
                            Some(line) => line.to_string(),
                            None => format!("Couldn't draw this area: {error}"),
                        }),
                        ..Default::default()
                    },
                };
                let error = samples.error.clone();
                let graph = samples.into_graph();
                // the first view shows the interesting part of the values
                if let (true, Some([lo, hi])) = (is_new, graph.value_range) {
                    let pad = (hi - lo) * 0.05;
                    match equation.kind {
                        EquationKind::YOfX => home = [x0, x1, lo - pad, hi + pad],
                        EquationKind::XOfY => home = [lo - pad, hi + pad, y0, y1],
                        EquationKind::Implicit => {}
                    }
                }
                MathResult::Graph(GraphResult {
                    equation,
                    graph,
                    region,
                    home,
                    error,
                    is_new,
                })
            }
        }
    }
}

/// Runs `python -c <args>`
fn run_python(args: &[String]) -> CommandResult {
    let call = Command::new("python")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .arg("-c")
        .args(args)
        .spawn();

    match call.and_then(|child| child.wait_with_output()) {
        Ok(out) => CommandResult {
            stdout: String::from_utf8_lossy(&out.stdout).into(),
            stderr: String::from_utf8_lossy(&out.stderr).into(),
        },
        Err(err) => CommandResult {
            stdout: String::new(),
            stderr: format!("{err:?}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Event, RawInput, Rect};

    #[test]
    fn shorten_keeps_short_results() {
        assert_eq!(shorten("42"), "42");
        assert_eq!(shorten("a\nb\n"), "a\nb");
    }

    #[test]
    fn shorten_cuts_long_results() {
        let long = "x".repeat(100_000);
        let short = shorten(&long);
        assert!(short.chars().count() < 1010 && short.ends_with('…'));
        let many_lines = "line\n".repeat(1000);
        assert_eq!(shorten(&many_lines).lines().count(), 20);
    }

    #[test]
    fn safe_axis_keeps_normal_views() {
        assert_eq!(safe_axis(-10.0, 10.0), Some((-10.0, 10.0)));
        assert_eq!(safe_axis(0.1, 0.2), Some((0.1, 0.2)));
        assert_eq!(safe_axis(f64::INFINITY, f64::NEG_INFINITY), None);
    }

    #[test]
    fn safe_axis_limits_views() {
        let (min, max) = safe_axis(-1e300, 1e300).unwrap();
        assert_eq!((min, max), (-VIEW_LIMIT, VIEW_LIMIT));
        // ends that are the same number are moved apart
        let (min, max) = safe_axis(1e20, 1e20).unwrap();
        assert!(max - min >= 1e20 * 1e-9);
        // far away views come back
        let (min, max) = safe_axis(1e200, 1e200 + 1e190).unwrap();
        assert!(max <= 2.0 * VIEW_LIMIT && min < max);
    }

    /// Zooms and pans the plot of an equation many times, like the mouse wheel does
    fn zoom_many_times(equation: &str, zoom: f32) {
        let ctx = egui::Context::default();
        let mut math = Math::new();
        math.config_graph.height = 300.0;
        let result = GraphResult {
            equation: Equation::parse(equation).unwrap(),
            graph: Graph {
                lines: vec![vec![[0.1, -2.3], [1.0, 0.0], [10.0, 2.3]]],
                ..Default::default()
            },
            region: [-10.0, 10.0, -10.0, 10.0],
            home: [-10.0, 10.0, -10.0, 10.0],
            error: None,
            is_new: true,
        };
        for _ in 0..1500 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                events: vec![
                    Event::PointerMoved(pos2(400.0, 150.0)),
                    Event::Zoom(zoom),
                    // scrolling pans, which overflowed f32 inside egui when zoomed out
                    Event::Scroll(vec2(7.0, 10.0)),
                ],
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    math.show_graph(ui, &result);
                });
            });
        }
    }

    #[test]
    fn zooming_out_far_doesnt_crash() {
        zoom_many_times("y == log(x)", 0.5);
        zoom_many_times("x**2 + y**2 == 25", 0.5);
    }

    #[test]
    fn zooming_in_far_doesnt_crash() {
        zoom_many_times("y == log(x)", 2.0);
        zoom_many_times("x**2 + y**2 == 25", 2.0);
    }
}
