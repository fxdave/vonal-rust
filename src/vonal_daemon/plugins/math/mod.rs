use egui::{
    plot::{Corner, Legend, Line, Plot, PlotBounds, PlotPoints, PlotUi},
    Align, Color32, Layout, Rect, RichText, Ui,
};
use poll_promise::Promise;
use serde::Deserialize;
use std::{
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use super::{Plugin, PluginContext};
use crate::{
    config::{ConfigBuilder, ConfigError},
    theme::list::{section_title, List, ListState, ListUi, RowUi},
    utils::{clipboard::copy_to_clipboard, screenshot::ImageTarget},
};

mod graph;
mod image;
use graph::{Equation, EquationKind, Graph, Samples};
use image::{ImageAction, ImageMode, ImageSettings};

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
    /// Like "Copied", shown for a moment under a graph
    notice: Option<(String, Instant)>,
    /// The equation as LaTeX and Unicode, made when it's shown first
    formulas: Option<Formulas>,
    /// "Copy image" is open instead of the graph
    image_mode: Option<ImageMode>,
    /// The last image settings, the next copy starts with them
    image_settings: ImageSettings,
    /// The height of the graph with its buttons, "Copy image" keeps it
    graph_height: f32,
    /// The view right after the plot was reset, to know when it moved
    home_bounds: Option<PlotBounds>,
    /// The view was moved or zoomed, so "Reset view" shows
    can_reset: bool,
}

/// The space on the right of a graph, the same as on the left of the results
const RIGHT_PADDING: f32 = 15.0;

/// The python program which writes formulas as LaTeX or Unicode
const FORMULA_PROGRAM: &str = include_str!("formula.py");

/// An equation written for people, by formula.py
#[derive(Clone, Debug, Deserialize)]
struct Formulas {
    latex: String,
    unicode: String,
    /// Unicode that vonal's fonts can show, x^i instead of xⁱ
    plain: String,
    /// All of it is math: nothing had to be left as code
    #[serde(default)]
    exact: bool,
}

impl Formulas {
    /// The one to show: Unicode when the fonts have all of it
    fn readable(&self) -> &str {
        if crate::theme::has_superscript_letters() {
            &self.unicode
        } else {
            &self.plain
        }
    }
}

/// Where a graph is on the screen and what it shows
#[derive(Clone, Copy)]
struct GraphView {
    rect: Rect,
    bounds: PlotBounds,
    keep_aspect: bool,
}

/// Colors of the equations in a graph
const COLORS: [Color32; 8] = [
    Color32::from_rgb(100, 180, 255),
    Color32::from_rgb(255, 140, 90),
    Color32::from_rgb(120, 220, 120),
    Color32::from_rgb(230, 110, 200),
    Color32::from_rgb(240, 210, 90),
    Color32::from_rgb(90, 220, 220),
    Color32::from_rgb(180, 150, 255),
    Color32::from_rgb(220, 220, 220),
];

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
    /// The value of an expression, and the expression as a formula
    Text(CommandResult, Option<Formulas>),
    Graph(GraphResult),
}

#[derive(Clone)]
struct GraphResult {
    equation: Equation,
    /// One for each equation
    graphs: Vec<Graph>,
    /// The sampled area as `[x_min, x_max, y_min, y_max]`
    region: [f64; 4],
    /// The view when the equation is shown first
    home: [f64; 4],
    /// Set when the whole graph failed, like a NameError
    error: Option<String>,
    /// False for results of zoom and pan
    is_new: bool,
    /// Only for new equations
    formulas: Option<Formulas>,
}

impl GraphResult {
    /// The kinds of the equations, to know which axes are sampled
    fn kinds(&self) -> Vec<EquationKind> {
        match self.equation.kind {
            EquationKind::Multi if !self.graphs.is_empty() => {
                self.graphs.iter().map(|graph| graph.kind).collect()
            }
            kind => vec![kind],
        }
    }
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

    /// The analysis of an equation: its formula, then its graph, each with
    /// what it can be copied as. One list, so the keyboard goes through all.
    fn show_graph(&mut self, ui: &mut Ui, result: &GraphResult) -> Option<Job> {
        if self.image_mode.is_some() {
            return self.show_image_mode(ui, result);
        }
        let top = ui.cursor().top();
        let mut copy_formula = None;
        let (mut copy_image, mut reset_view) = (false, false);
        let mut view = None;
        ui.add(
            List::new()
                .with_initally_selected_row(-1)
                .with_builder(|ui| {
                    copy_formula = formula_section(ui, self.formulas.as_ref(), &result.equation.text);
                    ui.passive_row(|ui| {
                        ui.add_space(SECTION_GAP);
                        section_title(ui, "Graph");
                    });
                    ui.passive_row(|ui| view = Some(self.show_plot(ui, result)));
                    ui.row(|ui| {
                        copy_image = ui.accent_action("Copy image…").activated;
                        // only when there is something to reset
                        if self.can_reset {
                            reset_view = ui.secondary_action("Reset view").activated;
                        }
                    });
                }),
        );
        let view = view?;
        if let Some((name, text)) = copy_formula {
            copy_to_clipboard(&text);
            self.notice = Some((format!("{name} copied"), Instant::now()));
        }
        if copy_image {
            let title = self
                .formulas
                .as_ref()
                .map_or_else(|| result.equation.text.clone(), |f| f.readable().to_string());
            self.image_mode = Some(ImageMode::new(
                result.graphs.clone(),
                result.region,
                view,
                title,
                self.image_settings,
            ));
            // the settings start without a selected row
            ListState::reset(ui.ctx(), -1);
        }
        if reset_view {
            // the plot goes back to the first view, and it's sampled again
            self.reset_plot = true;
            ui.ctx().request_repaint();
        }
        self.show_notice(ui);
        self.graph_height = ui.cursor().top() - top;

        // sample again when the view moved away from the sampled area
        let dragging = ui.input(|i| i.pointer.any_down());
        if self.promise.is_some() || dragging {
            return None;
        }
        resample(result, bounds_to_region(&view.bounds))
    }

    /// The graph, which can be moved and zoomed
    fn show_plot(&mut self, ui: &mut Ui, result: &GraphResult) -> GraphView {
        let [x0, x1, y0, y1] = result.home;
        let kinds = result.kinds();
        let mut plot = Plot::new("math_graph")
            .height(self.config_graph.height)
            // the same space on the right as on the left
            .width((ui.available_width() - RIGHT_PADDING).max(50.0))
            .include_x(x0)
            .include_x(x1)
            .include_y(y0)
            .include_y(y1);
        // round circles: the same scale on both axes when there is an implicit
        // equation, also next to functions like y == sin(x)
        let keep_aspect = keeps_aspect(&kinds);
        if keep_aspect {
            plot = plot.data_aspect(1.0);
        }
        if result.graphs.len() > 1 {
            plot = plot.legend(Legend::default().position(Corner::LeftTop));
        }
        if self.reset_plot {
            plot = plot.reset();
            self.reset_plot = false;
            self.home_bounds = None;
        }
        let response = plot.show(ui, |plot_ui| {
            // egui panics when the view gets too big or too small for f64,
            // so zooming and panning stop at a limit
            if let Some(safe) = safe_bounds(&plot_ui.plot_bounds()) {
                if safe != plot_ui.plot_bounds() {
                    plot_ui.set_plot_bounds(safe);
                }
            }
            add_lines(
                plot_ui,
                &result.graphs,
                &COLORS,
                2.0,
                result.graphs.len() > 1,
            );
        });
        if let Some(error) = &result.error {
            ui.colored_label(Color32::from_white_alpha(64), error);
        }
        let view = GraphView {
            rect: response.response.rect,
            bounds: *response.transform.bounds(),
            keep_aspect,
        };
        if self.home_bounds.is_none() {
            self.home_bounds = Some(view.bounds);
        }
        self.can_reset = self.view_moved(&view.bounds);
        view
    }

    /// The analysis of an expression: its formula, then its value
    fn show_value(&mut self, ui: &mut Ui, result: &CommandResult) {
        let expression = self
            .previous_query
            .as_deref()
            .unwrap_or_default()
            .trim_start_matches(&self.config_prefix)
            .trim()
            .to_string();
        // a formula only when it says more than the value: not for code,
        // nor for a number
        let formulas = self.formulas.as_ref().filter(|formulas| {
            formulas.exact && formulas.readable().trim() != result.stdout.trim()
        });
        let mut copy_formula = None;
        let mut copy_value = false;
        ui.add(
            List::new()
                .with_initally_selected_row(-1)
                .with_builder(|ui| {
                    if formulas.is_some() {
                        copy_formula = formula_section(ui, formulas, &expression);
                        ui.passive_row(|ui| {
                            ui.add_space(SECTION_GAP);
                            section_title(ui, "Result");
                        });
                    }
                    let analysis = formulas.is_some();
                    ui.passive_row(|ui| {
                        if !result.stdout.is_empty() {
                            let mut value = RichText::new(shorten(&result.stdout)).color(Color32::WHITE);
                            // as big as the formula in an analysis
                            if analysis {
                                value = value.size(22.0);
                            }
                            ui.label(value);
                        }
                        if !result.stderr.is_empty() {
                            ui.colored_label(Color32::from_white_alpha(64), shorten(&result.stderr));
                        }
                    });
                    ui.row(|ui| copy_value = ui.secondary_action("Copy").activated);
                }),
        );
        if let Some((name, text)) = copy_formula {
            copy_to_clipboard(&text);
            self.notice = Some((format!("{name} copied"), Instant::now()));
        }
        if copy_value {
            copy_to_clipboard(&result.stdout);
            self.notice = Some(("Result copied".to_string(), Instant::now()));
        }
        self.show_notice(ui);
    }

    /// Whether the view was moved or zoomed since the plot was reset
    fn view_moved(&self, bounds: &PlotBounds) -> bool {
        let Some(home) = &self.home_bounds else {
            return false;
        };
        let differs = |a: f64, b: f64, size: f64| (a - b).abs() > size.abs() * 1e-3;
        let [w, h] = [home.width(), home.height()];
        differs(bounds.min()[0], home.min()[0], w)
            || differs(bounds.max()[0], home.max()[0], w)
            || differs(bounds.min()[1], home.min()[1], h)
            || differs(bounds.max()[1], home.max()[1], h)
    }

    /// "Copy image": the preview and its settings, instead of the graph
    fn show_image_mode(&mut self, ui: &mut Ui, result: &GraphResult) -> Option<Job> {
        let Some(mode) = &mut self.image_mode else {
            return None;
        };
        // graphs sampled again for the image's view
        if result.error.is_none() {
            mode.set_graphs(&result.graphs, result.region);
        }
        let top = ui.cursor().top();
        match mode.show(ui, self.config_graph.height) {
            Some(ImageAction::Copy) => {
                let size = mode.size();
                mode.request(ui, ImageTarget::Clipboard, size);
                self.image_settings = mode.settings;
                self.notice = Some((
                    format!("Image copied ({}×{})", size[0], size[1]),
                    Instant::now(),
                ));
            }
            Some(ImageAction::Back) => {
                self.image_settings = mode.settings;
                self.image_mode = None;
                ListState::reset(ui.ctx(), -1);
                ui.ctx().request_repaint();
            }
            None => {}
        }
        self.show_notice(ui);
        // as tall as the graph was, so the window doesn't change its size
        let used = ui.cursor().top() - top;
        if used < self.graph_height {
            ui.add_space(self.graph_height - used);
        }
        // sample again when the image's view moved away from the sampled area
        let mode = self.image_mode.as_ref()?;
        if self.promise.is_some() || mode.is_dragged {
            return None;
        }
        resample(result, mode.visible_region())
    }

    /// Like "LaTeX copied", for a moment
    fn show_notice(&mut self, ui: &mut Ui) {
        const NOTICE_TIME: Duration = Duration::from_secs(2);
        if let Some((text, at)) = &self.notice {
            match NOTICE_TIME.checked_sub(at.elapsed()) {
                Some(left) => {
                    ui.colored_label(Color32::from_white_alpha(100), text);
                    ui.ctx().request_repaint_after(left);
                }
                None => self.notice = None,
            }
        }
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
            // a new query closes "Copy image" and forgets the old formulas
            self.image_mode = None;
            self.formulas = None;
        }

        if let Some(result) = self.promise.as_ref().and_then(|p| p.ready()) {
            if let MathResult::Graph(GraphResult {
                is_new: true,
                formulas,
                ..
            }) = result
            {
                self.reset_plot = true;
                self.formulas = formulas.clone();
            }
            if let MathResult::Text(_, formulas) = result {
                self.formulas = formulas.clone();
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
            Some(MathResult::Text(result, _)) => self.show_value(ui, &result),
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

/// The first view shows the interesting part of the values: y of `y == f(x)`
/// and x of `x == f(y)`. With implicit ones too, the sampled area stays in it.
fn first_view(region: [f64; 4], graphs: &[Graph]) -> [f64; 4] {
    let has_implicit = graphs.iter().any(|graph| graph.kind == EquationKind::Implicit);
    let range_of = |kind| {
        graphs
            .iter()
            .filter(|graph| graph.kind == kind)
            .filter_map(|graph| graph.value_range)
            .reduce(|[a, b], [c, d]| [a.min(c), b.max(d)])
    };
    let mut view = region;
    for (kind, at) in [(EquationKind::YOfX, 2), (EquationKind::XOfY, 0)] {
        if let Some([lo, hi]) = range_of(kind) {
            let pad = (hi - lo) * 0.05;
            if has_implicit {
                view[at] = view[at].min(lo - pad);
                view[at + 1] = view[at + 1].max(hi + pad);
            } else {
                view[at] = lo - pad;
                view[at + 1] = hi + pad;
            }
        }
    }
    view
}

fn bounds_to_region(bounds: &PlotBounds) -> [f64; 4] {
    let [x0, y0] = bounds.min();
    let [x1, y1] = bounds.max();
    [x0, x1, y0, y1]
}

/// The lines of the equations, each equation in its own color.
/// `named` lines show up in the legend.
fn add_lines(plot_ui: &mut PlotUi, graphs: &[Graph], colors: &[Color32], width: f32, named: bool) {
    for (i, graph) in graphs.iter().enumerate() {
        let color = colors[i % colors.len()];
        let name = graph.label.as_deref().filter(|_| named);
        for line in &graph.lines {
            let mut line = Line::new(PlotPoints::new(line.clone()))
                .color(color)
                .width(width);
            if let Some(name) = name {
                line = line.name(name);
            }
            plot_ui.line(line);
        }
    }
}
/// A job sampling the graph again, when `visible` moved away from the sampled area
fn resample(result: &GraphResult, visible: [f64; 4]) -> Option<Job> {
    let kinds = result.kinds();
    let [rx0, rx1, ry0, ry1] = result.region;
    let differs = |a: f64, b: f64, size: f64| (a - b).abs() > size.abs() * 0.02;
    let x_moved = differs(visible[0], rx0, rx1 - rx0) || differs(visible[1], rx1, rx1 - rx0);
    let y_moved = differs(visible[2], ry0, ry1 - ry0) || differs(visible[3], ry1, ry1 - ry0);
    // y == f(x) is sampled along x, x == f(y) along y, implicit ones on both
    let moved = kinds.iter().any(|kind| match kind {
        EquationKind::YOfX => x_moved,
        EquationKind::XOfY => y_moved,
        EquationKind::Implicit | EquationKind::Multi => x_moved || y_moved,
    });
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

/// "Formula": the expression written out, and a row to copy it in each
/// format, showing what is copied. Gives the format to copy.
fn formula_section(
    ui: &mut ListUi,
    formulas: Option<&Formulas>,
    python: &str,
) -> Option<(&'static str, String)> {
    let (latex, unicode, shown) = match formulas {
        Some(formulas) => (
            formulas.latex.clone(),
            formulas.unicode.clone(),
            formulas.readable().to_string(),
        ),
        None => ("…".to_string(), "…".to_string(), python.to_string()),
    };
    // LaTeX and Python are code, so they're shown in monospace
    let rows = [
        ("Unicode", unicode, false),
        ("LaTeX", latex, true),
        ("Python", python.to_string(), true),
    ];
    let mut copy = None;
    ui.passive_row(|ui| section_title(ui, "Formula"));
    ui.passive_row(|ui| {
        ui.label(
            RichText::new(shorten_line(&shown))
                .size(22.0)
                .color(Color32::from_gray(235)),
        );
        ui.add_space(4.0);
    });
    // one row: a button per format, and what the pointed one copies.
    // The last pointed one stays, so the preview doesn't jump around.
    let preview_id = egui::Id::new("math_formula_preview");
    let ctx = ui.ui.ctx().clone();
    let mut preview: usize = ctx.data(|data| data.get_temp(preview_id)).unwrap_or(0);
    ui.row(|ui| {
        row_title(ui, "Copy as");
        for (i, (name, text, _)) in rows.iter().enumerate() {
            let action = ui.choice(name, i == preview);
            if action.activated {
                copy = Some((*name, text.clone()));
            }
            if action.pointed {
                preview = i;
            }
        }
        let (_, text, monospace) = &rows[preview.min(rows.len() - 1)];
        ui.ui.add_space(6.0);
        let mut label = RichText::new(shorten_line(text)).color(Color32::from_gray(200));
        if *monospace {
            // the monospace font looks bigger at the same size
            let body = egui::TextStyle::Body.resolve(ui.ui.style()).size;
            label = label.monospace().size(body * 0.82);
        }
        ui.ui.add(egui::Label::new(label).wrap(false));
    });
    ctx.data_mut(|data| data.insert_temp(preview_id, preview));
    copy
}

/// Between the formula and the graph, in points
const SECTION_GAP: f32 = 14.0;

/// The title of a row of buttons, as wide in every row, so the buttons line up
fn row_title(row: &mut RowUi, title: &str) {
    let size = egui::vec2(90.0, row.ui.spacing().interact_size.y);
    row.ui
        .allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(size);
            ui.colored_label(Color32::from_gray(150), title);
        });
}

/// Formulas are shown in one line, so a long one is cut
fn shorten_line(text: &str) -> String {
    const MAX_CHARS: usize = 120;
    let line = text.lines().next().unwrap_or_default();
    match line.char_indices().nth(MAX_CHARS) {
        Some((at, _)) => format!("{} …", &line[..at]),
        None if text.lines().count() > 1 => format!("{line} …"),
        None => line.to_string(),
    }
}

/// Whether the graph needs the same scale on both axes, so that circles are
/// round. Only functions, like y == 3**x, would be flattened by it.
fn keeps_aspect(kinds: &[EquationKind]) -> bool {
    kinds.iter().any(|kind| *kind == EquationKind::Implicit)
}

/// LaTeX and Unicode of an expression, None if formula.py can't write it
fn formulas_of(text: &str) -> Option<Formulas> {
    let output = run_python(&[
        FORMULA_PROGRAM.to_string(),
        "all".to_string(),
        text.to_string(),
    ]);
    serde_json::from_str(&output.stdout).ok()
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
                // the formula is written while the value is worked out
                let formulas = thread::spawn({
                    let expression = expression.clone();
                    move || formulas_of(&expression)
                });
                let output = run_python(&[format!("{header}\nprint({expression})")]);
                MathResult::Text(output, formulas.join().ok().flatten())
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
                    // python picks the grid of each implicit equation
                    EquationKind::Multi => (config.samples, config.grid_samples),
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
                // formula.py too, so the legend shows equations like y = x²,
                // and like y = xⁱ when the fonts have superscript letters
                let plain = match crate::theme::has_superscript_letters() {
                    true => "False",
                    false => "True",
                };
                let program = format!(
                    "AS_LIBRARY = True\nPLAIN_LABELS = {plain}\n{FORMULA_PROGRAM}\n{}",
                    graph::PYTHON_PROGRAM
                );
                let args: Vec<String> = [
                    program.as_str(),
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
                    Err(_) if is_new => return MathResult::Text(output, None),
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
                let Some(graphs) = samples.into_graphs() else {
                    // like `[x == 1 for x in range(3)]`, it's plain python
                    return Job::Text(equation.text).run(header, config);
                };
                if is_new {
                    home = first_view(home, &graphs);
                }
                let formulas = if is_new {
                    formulas_of(&equation.text)
                } else {
                    None
                };
                MathResult::Graph(GraphResult {
                    equation,
                    graphs,
                    region,
                    home,
                    error,
                    is_new,
                    formulas,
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

    #[test]
    fn circles_are_round_next_to_functions() {
        use EquationKind::*;
        assert!(keeps_aspect(&[Implicit]));
        assert!(keeps_aspect(&[YOfX, YOfX, Implicit]));
        assert!(!keeps_aspect(&[YOfX]));
        assert!(!keeps_aspect(&[YOfX, XOfY]));
    }

    #[test]
    fn a_function_after_a_letter_is_spaced() {
        if std::process::Command::new("python").arg("--version").output().is_err() {
            eprintln!("skipped: no python");
            return;
        }
        let unicode = |text| formulas_of(text).unwrap().unicode;
        // not "isin(x)", which reads like one function
        assert_eq!(unicode("i * sin(x)"), "i sin(x)");
        assert_eq!(unicode("x**2 * sin(x)"), "x² sin(x)");
        assert_eq!(unicode("2 * sin(x)"), "2sin(x)");
        assert_eq!(unicode("x * y"), "xy");
    }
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

    fn graph(kind: EquationKind, value_range: Option<[f64; 2]>) -> Graph {
        Graph {
            kind,
            value_range,
            ..Default::default()
        }
    }

    #[test]
    fn first_view_shows_the_values() {
        let region = [-10.0, 10.0, -10.0, 10.0];
        let y_of_x = graph(EquationKind::YOfX, Some([0.0, 100.0]));
        assert_eq!(first_view(region, &[y_of_x.clone()]), [-10.0, 10.0, -5.0, 105.0]);
        // several: all of them
        let other = graph(EquationKind::YOfX, Some([-100.0, 0.0]));
        assert_eq!(first_view(region, &[y_of_x.clone(), other]), [-10.0, 10.0, -110.0, 110.0]);
        // with an implicit one the sampled area stays
        let small = graph(EquationKind::YOfX, Some([0.0, 1.0]));
        let circle = graph(EquationKind::Implicit, None);
        assert_eq!(first_view(region, &[small, circle]), region);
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
            graphs: vec![Graph {
                lines: vec![vec![[0.1, -2.3], [1.0, 0.0], [10.0, 2.3]]],
                ..Default::default()
            }],
            region: [-10.0, 10.0, -10.0, 10.0],
            home: [-10.0, 10.0, -10.0, 10.0],
            error: None,
            is_new: true,
            formulas: None,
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

    #[test]
    fn reset_view_shows_after_moving() {
        let ctx = egui::Context::default();
        let mut math = Math::new();
        math.config_graph.height = 300.0;
        math.reset_plot = true;
        let result = GraphResult {
            equation: Equation::parse("y == x").unwrap(),
            graphs: vec![Graph {
                lines: vec![vec![[-10.0, -10.0], [10.0, 10.0]]],
                ..Default::default()
            }],
            region: [-10.0, 10.0, -10.0, 10.0],
            home: [-10.0, 10.0, -10.0, 10.0],
            error: None,
            is_new: true,
            formulas: None,
        };
        let mut frame = |math: &mut Math, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    math.show_graph(ui, &result);
                });
            });
        };
        // on the plot, under the formula
        let pointer = || Event::PointerMoved(pos2(400.0, 320.0));
        // as it was first shown: nothing to reset
        for _ in 0..3 {
            frame(&mut math, vec![pointer()]);
        }
        assert!(!math.can_reset);
        // zoomed in: there is
        frame(&mut math, vec![pointer(), Event::Zoom(2.0)]);
        frame(&mut math, vec![pointer()]);
        assert!(math.can_reset);
        // reset: nothing again
        math.reset_plot = true;
        frame(&mut math, vec![pointer()]);
        frame(&mut math, vec![pointer()]);
        assert!(!math.can_reset);
    }

    #[test]
    fn dragging_the_preview_moves_the_image_and_samples_again() {
        let ctx = egui::Context::default();
        let mut math = Math::new();
        math.config_graph.height = 300.0;
        let result = GraphResult {
            equation: Equation::parse("y == sin(x)").unwrap(),
            graphs: vec![Graph {
                lines: vec![vec![[-10.0, -1.0], [10.0, 1.0]]],
                ..Default::default()
            }],
            region: [-10.0, 10.0, -2.0, 2.0],
            home: [-10.0, 10.0, -2.0, 2.0],
            error: None,
            is_new: false,
            formulas: None,
        };
        let view = GraphView {
            rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 300.0)),
            bounds: PlotBounds::from_min_max([-10.0, -2.0], [10.0, 2.0]),
            keep_aspect: false,
        };
        math.image_mode = Some(ImageMode::new(
            result.graphs.clone(),
            result.region,
            view,
            String::new(),
            ImageSettings::default(),
        ));
        let mut frame = |math: &mut Math, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut job = None;
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    job = math.show_graph(ui, &result);
                });
            });
            job
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let start = pos2(200.0, 150.0);
        assert!(frame(&mut math, vec![Event::PointerMoved(start)]).is_none());
        let preview = math.image_mode.as_ref().unwrap().preview_rect;
        assert!(preview.contains(start));
        let before = math.image_mode.as_ref().unwrap().camera();
        frame(&mut math, vec![button(start, true)]);
        // to the left: the view goes right
        for x in [190.0, 150.0, 100.0, 50.0] {
            frame(&mut math, vec![Event::PointerMoved(pos2(x, 150.0))]);
        }
        let after = math.image_mode.as_ref().unwrap().camera();
        assert!(after.center[0] > before.center[0] + 1.0);
        assert_eq!(after.units_per_point, before.units_per_point);
        // let go: sampled again for the moved image
        let job = frame(&mut math, vec![button(pos2(50.0, 150.0), false)])
            .or_else(|| frame(&mut math, vec![]));
        match job {
            Some(Job::Graph { region, .. }) => assert!(region[1] > 11.0),
            _ => panic!("no new samples for the moved image"),
        }
    }

    #[test]
    fn dragging_the_corner_gives_a_custom_shape() {
        use image::Shape;
        let ctx = egui::Context::default();
        let mut math = Math::new();
        math.config_graph.height = 300.0;
        let result = GraphResult {
            equation: Equation::parse("x**2 + y**2 == 4").unwrap(),
            graphs: vec![Graph::default()],
            region: [-3.0, 3.0, -3.0, 3.0],
            home: [-3.0, 3.0, -3.0, 3.0],
            error: None,
            is_new: false,
            formulas: None,
        };
        let view = GraphView {
            rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 300.0)),
            bounds: PlotBounds::from_min_max([-3.0, -3.0], [3.0, 3.0]),
            keep_aspect: true,
        };
        math.image_mode = Some(ImageMode::new(
            result.graphs.clone(),
            result.region,
            view,
            String::new(),
            ImageSettings::default(),
        ));
        let mut frame = |math: &mut Math, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 600.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    math.show_graph(ui, &result);
                });
            });
        };
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut math, vec![]);
        let mode = math.image_mode.as_ref().unwrap();
        let (before, _camera, before_region) = (mode.preview_rect, mode.camera(), mode.visible_region());
        let corner = before.max;
        frame(&mut math, vec![Event::PointerMoved(corner)]);
        frame(&mut math, vec![button(corner, true)]);
        // narrower and a little shorter: about square
        let to = pos2(before.min.x + before.height() - 20.0, corner.y - 20.0);
        for t in [0.1, 0.5, 1.0] {
            frame(&mut math, vec![Event::PointerMoved(corner + (to - corner) * t)]);
        }
        frame(&mut math, vec![button(to, false)]);
        frame(&mut math, vec![]);
        let mode = math.image_mode.as_ref().unwrap();
        match mode.settings.shape {
            Shape::Custom(aspect) => assert!((aspect - 1.0).abs() < 0.05, "{aspect}"),
            shape => panic!("not custom: {shape:?}"),
        }
        let [width, height] = mode.size();
        assert!((width as i32 - height as i32).abs() < 100, "{width}x{height}");
        // the corner stays under the pointer
        let after = mode.preview_rect;
        assert!((after.max - to).length() < 1.0, "{after:?} {to:?}");
        // the same scale on the screen, and from the same top left: it shows
        // less of the graph, not a smaller one
        let [x0, x1, _, _] = mode.visible_region();
        let shown = |width: f64, rect: Rect| width / rect.width() as f64;
        let ratio = shown(x1 - x0, after) / shown(before_region[1] - before_region[0], before);
        assert!((ratio - 1.0).abs() < 0.03, "{ratio}");
        let [ux, uy] = mode.camera().units_per_point;
        assert_eq!(ux, uy);
        let [x0, x1, _, _] = mode.visible_region();
        assert!(x1 - x0 < 0.7 * (before_region[1] - before_region[0]));
        assert!((x0 - before_region[0]).abs() < 0.05 * (before_region[1] - before_region[0]));
    }
}
