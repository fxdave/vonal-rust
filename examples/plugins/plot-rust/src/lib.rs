//! A vonal plugin in Rust: `plot sin(x) * x` draws the function on a
//! canvas. Drag to move, scroll to zoom, double-click to go back, click to
//! pin a point and copy it.
//!
//! It has a command too: `vonalc plot 'x^2' 1 2 3` prints the values, and
//! `vonalc plot 'x^2'` shows the plot and prints the point the user clicks.
//!
//! Build: `cargo build --release --target wasm32-wasip2`, then copy
//! `target/wasm32-wasip2/release/plot.wasm` to `~/.config/vonal/plugins/`
//! and add "plot" to `plugins` in vonal's config.

use std::cell::RefCell;

wit_bindgen::generate!({
    path: "../../../wit",
    world: "vonal-command-plugin",
});

use exports::vonal::plugin::{command, plugin::Guest};
use vonal::plugin::{
    client::{self, Output},
    config::{self, Value},
    host, query,
    types::{Color, Point},
    ui::{self, Anchor, CanvasInput, CircleShape, LineShape, PathShape, Shape, Stroke, TextShape, Toggle},
};

mod expr;
use expr::Expr;

const CURVE: Color = rgb(100, 180, 255);
const PIN: Color = rgb(255, 140, 90);
const AXIS: Color = Color { r: 255, g: 255, b: 255, a: 90 };
const GRID: Color = Color { r: 255, g: 255, b: 255, a: 18 };
const TEXT: Color = rgb(150, 150, 150);
const ERROR: Color = rgb(255, 120, 100);

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

/// What the canvas shows: its middle, and how much a point is
#[derive(Clone, Copy, PartialEq)]
struct View {
    center: (f64, f64),
    units_per_point: f64,
}

impl View {
    /// x from -10 to 10 on a canvas of `width` points
    fn home(width: f32) -> Self {
        Self {
            center: (0.0, 0.0),
            units_per_point: 20.0 / width.max(1.0) as f64,
        }
    }

    fn to_screen(&self, size: Point, (x, y): (f64, f64)) -> Point {
        Point {
            x: ((x - self.center.0) / self.units_per_point) as f32 + size.x / 2.0,
            y: size.y / 2.0 - ((y - self.center.1) / self.units_per_point) as f32,
        }
    }

    fn to_world(&self, size: Point, at: Point) -> (f64, f64) {
        (
            self.center.0 + (at.x - size.x / 2.0) as f64 * self.units_per_point,
            self.center.1 - (at.y - size.y / 2.0) as f64 * self.units_per_point,
        )
    }
}

struct Plot {
    prefix: String,
    height: f32,
    /// The formula on the canvas, and what it is
    formula: String,
    expr: Result<Expr, String>,
    /// None until the canvas' size is known
    view: Option<View>,
    grid: bool,
    crosshair: bool,
    thick: bool,
    pinned: Option<(f64, f64)>,
    notice: Option<String>,
    /// A `vonalc plot` waits for the point the user clicks
    picking: bool,
}

thread_local! {
    static PLOT: RefCell<Plot> = RefCell::new(Plot {
        prefix: "plot ".into(),
        height: 320.0,
        formula: String::new(),
        expr: Err(String::new()),
        view: None,
        grid: true,
        crosshair: true,
        thick: false,
        pinned: None,
        notice: None,
        picking: false,
    });
}

struct Component;

impl Guest for Component {
    fn configure() -> Result<(), String> {
        let prefix = config::get_or_create("prefix", &Value::Text("plot ".into()))?;
        let height = config::get_or_create("height", &Value::Float(320.0))?;
        PLOT.with_borrow_mut(|plot| {
            if let Value::Text(prefix) = prefix {
                plot.prefix = prefix;
            }
            if let Value::Float(height) = height {
                plot.height = height.clamp(100.0, 2000.0) as f32;
            }
        });
        Ok(())
    }

    fn search() {
        PLOT.with_borrow_mut(|plot| plot.search());
    }
}

impl command::Guest for Component {
    fn name() -> String {
        "plot".into()
    }

    fn run(args: Vec<String>, stdin: Option<String>) {
        PLOT.with_borrow_mut(|plot| plot.command(args, stdin));
    }

    fn window_hidden() {
        PLOT.with_borrow_mut(|plot| {
            if std::mem::take(&mut plot.picking) {
                reply(EXIT_CANCELLED, "", "");
            }
        });
    }
}

export!(Component);

const USAGE: &str = "Usage: vonalc plot FORMULA [X ...]
Prints the value of FORMULA at each X, one per line. With - as X, the x
values are read from stdin, one per line.
Without X, it shows the plot, and prints the point the user clicks: x and y.
Exit status: 0 done, 1 cancelled (the window was hidden), 2 error.
";
const EXIT_CANCELLED: u8 = 1;
const EXIT_ERROR: u8 = 2;

fn reply(exit_code: u8, stdout: &str, stderr: &str) {
    client::reply(&Output {
        stdout: stdout.into(),
        stderr: stderr.into(),
        exit_code,
    });
}

/// The values of `expr` at the x values of `args`, a line each
fn values(expr: &Expr, args: &[String], stdin: Option<&str>) -> Result<String, String> {
    let mut out = String::new();
    for arg in args {
        let xs: Vec<&str> = match arg.as_str() {
            "-" => stdin.unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).collect(),
            arg => vec![arg],
        };
        for x in xs {
            let x: f64 = x.trim().parse().map_err(|_| format!("\"{x}\" isn't a number"))?;
            out.push_str(&format!("{}\n", expr.eval(x)));
        }
    }
    Ok(out)
}

impl Plot {
    /// `vonalc plot FORMULA [X ...]`
    fn command(&mut self, args: Vec<String>, stdin: Option<String>) {
        let Some((formula, xs)) = args.split_first() else {
            return reply(EXIT_ERROR, "", USAGE);
        };
        if formula == "--help" || formula == "-h" {
            return reply(0, USAGE, "");
        }
        let expr = match expr::parse(formula) {
            Ok(expr) => expr,
            Err(error) => return reply(EXIT_ERROR, "", &format!("vonalc plot: {error}\n")),
        };
        if xs.iter().any(|x| x == "-") && stdin.is_none() {
            // `run` is called again with it
            return client::ask_for_stdin();
        }
        if !xs.is_empty() {
            return match values(&expr, xs, stdin.as_deref()) {
                Ok(values) => reply(0, &values, ""),
                Err(error) => reply(EXIT_ERROR, "", &format!("vonalc plot: {error}\n")),
            };
        }
        // the plot, where the user clicks a point
        query::set(&format!("{}{formula}", self.prefix));
        query::move_cursor_to_end();
        host::show_window();
        self.picking = true;
    }

    fn search(&mut self) {
        let query = query::get();
        let Some(formula) = query.strip_prefix(&self.prefix) else {
            return;
        };
        query::break_flow();
        if formula.trim().is_empty() {
            ui::passive_row();
            ui::label("Type a formula of x, like sin(x) * x");
            return;
        }
        if formula != self.formula {
            self.formula = formula.to_string();
            self.expr = expr::parse(formula);
            self.pinned = None;
            self.notice = None;
            // the view stays, so the formula can be edited while it's looked at
        }
        let expr = match &self.expr {
            Ok(expr) => expr.clone(),
            Err(error) => {
                ui::passive_row();
                ui::styled_label(&format!("Can't plot it: {error}"), style(ERROR));
                return;
            }
        };

        // a page, not a list of results: nothing is focused at first
        ui::start_unselected();
        // e.g. the script was stopped
        if self.picking && !client::waiting() {
            self.picking = false;
        }
        if self.picking {
            ui::passive_row();
            ui::styled_label("Click a point to give it to vonalc", style(PIN));
        }
        ui::passive_row();
        let input = ui::canvas(0.0, self.height);
        self.handle(&input, &expr);
        self.draw(&input, &expr);

        ui::section_title("View");
        ui::row();
        ui::setting_label("Show");
        let toggles = [
            Toggle { name: "Grid".into(), on: self.grid },
            Toggle { name: "Crosshair".into(), on: self.crosshair },
        ];
        match ui::toggles(&toggles) {
            Some(0) => self.grid = !self.grid,
            Some(1) => self.crosshair = !self.crosshair,
            _ => {}
        }
        ui::row();
        ui::setting_label("Line");
        if let Some(selected) = ui::select(&["Thin".into(), "Thick".into()], self.thick as u32) {
            self.thick = selected == 1;
        }

        ui::row();
        if let Some((x, y)) = self.pinned {
            if ui::accent_action(&format!("Copy ({}, {})", short(x), short(y))) {
                host::copy(&format!("{x}, {y}"));
                self.notice = Some("Copied".into());
            }
        }
        if ui::secondary_action("Reset view") {
            self.view = Some(View::home(input.size.x));
        }
        if let Some(notice) = &self.notice {
            ui::label(notice);
        }
        ui::passive_row();
        ui::styled_label(
            "Drag to move, scroll to zoom, double-click to go back, click to pin a point",
            style(TEXT),
        );
    }

    /// Moves and zooms the view, pins points
    fn handle(&mut self, input: &CanvasInput, expr: &Expr) {
        let size = input.size;
        let view = self.view.get_or_insert_with(|| View::home(size.x));
        if input.double_clicked {
            *view = View::home(size.x);
            return;
        }
        if input.dragging {
            view.center.0 -= input.drag_delta.x as f64 * view.units_per_point;
            view.center.1 += input.drag_delta.y as f64 * view.units_per_point;
        }
        // scrolling up zooms in, around the pointer
        let factor = input.zoom as f64 * (input.scroll.y as f64 * 0.003).exp();
        if let (Some(at), true) = (input.hover, factor != 1.0) {
            let before = view.to_world(size, at);
            view.units_per_point = (view.units_per_point / factor).clamp(1e-9, 1e9);
            let after = view.to_world(size, at);
            view.center.0 += before.0 - after.0;
            view.center.1 += before.1 - after.1;
        }
        if let (true, Some(at)) = (input.clicked, input.hover) {
            let x = view.to_world(size, at).0;
            let y = expr.eval(x);
            self.pinned = y.is_finite().then_some((x, y));
            self.notice = None;
            // the answer of `vonalc plot FORMULA`
            if let (true, Some((x, y))) = (self.picking, self.pinned) {
                self.picking = false;
                reply(0, &format!("{x}\t{y}\n"), "");
                host::hide_window();
            }
        }
    }

    fn draw(&self, input: &CanvasInput, expr: &Expr) {
        let Some(view) = self.view else {
            return;
        };
        let size = input.size;
        let mut shapes = Vec::new();
        let (left, top) = view.to_world(size, Point { x: 0.0, y: 0.0 });
        let (right, bottom) = view.to_world(size, size);

        // the grid, and the numbers of its lines on the axes
        let step = nice_step(70.0 * view.units_per_point);
        let origin = view.to_screen(size, (0.0, 0.0));
        let label_y = origin.y.clamp(2.0, size.y - 16.0);
        let label_x = origin.x.clamp(2.0, size.x - 40.0);
        for i in (left / step).ceil() as i64..=(right / step).floor() as i64 {
            let x = i as f64 * step;
            let at = view.to_screen(size, (x, 0.0)).x;
            if self.grid {
                shapes.push(line((at, 0.0), (at, size.y), 1.0, GRID));
            }
            if i != 0 {
                shapes.push(text((at + 3.0, label_y + 2.0), &short(x), Anchor::TopLeft));
            }
        }
        for i in (bottom / step).ceil() as i64..=(top / step).floor() as i64 {
            let y = i as f64 * step;
            let at = view.to_screen(size, (0.0, y)).y;
            if self.grid {
                shapes.push(line((0.0, at), (size.x, at), 1.0, GRID));
            }
            if i != 0 {
                shapes.push(text((label_x + 3.0, at - 2.0), &short(y), Anchor::BottomLeft));
            }
        }
        shapes.push(line((0.0, origin.y), (size.x, origin.y), 1.0, AXIS));
        shapes.push(line((origin.x, 0.0), (origin.x, size.y), 1.0, AXIS));

        // the curve: a path for each part, broken where it's undefined or jumps
        let width = if self.thick { 3.5 } else { 2.0 };
        let mut part: Vec<Point> = Vec::new();
        for column in 0..=size.x as i32 {
            let x = view.to_world(size, Point { x: column as f32, y: 0.0 }).0;
            let at = view.to_screen(size, (x, expr.eval(x)));
            let jumps = part.last().is_some_and(|last| (last.y - at.y).abs() > size.y * 2.0);
            if !at.y.is_finite() || at.y.abs() > 1e5 || jumps {
                shapes.extend(path(std::mem::take(&mut part), width));
            }
            if at.y.is_finite() && at.y.abs() <= 1e5 {
                part.push(at);
            }
        }
        shapes.extend(path(part, width));

        // where the pointer is
        if let (true, Some(hover)) = (self.crosshair, input.hover) {
            let x = view.to_world(size, hover).0;
            let y = expr.eval(x);
            shapes.push(line((hover.x, 0.0), (hover.x, size.y), 1.0, AXIS));
            let at = view.to_screen(size, (x, y));
            if y.is_finite() {
                shapes.push(dot(at, 4.0, CURVE));
            }
            shapes.push(text((8.0, 6.0), &format!("x = {}   y = {}", short(x), short(y)), Anchor::TopLeft));
        }
        if let Some(point) = self.pinned {
            shapes.push(dot(view.to_screen(size, point), 5.0, PIN));
        }
        ui::draw(&shapes);
    }
}

/// 1, 2 or 5 times a power of 10, at least `min`
fn nice_step(min: f64) -> f64 {
    let magnitude = 10f64.powf(min.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| m * magnitude)
        .find(|step| *step >= min)
        .unwrap_or(10.0 * magnitude)
}

/// A number with a few digits, like 0.25 or 1.5e-7
fn short(value: f64) -> String {
    if value == 0.0 || (1e-4..1e6).contains(&value.abs()) {
        let text = format!("{value:.4}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" { "0".into() } else { text.into() }
    } else {
        format!("{value:.2e}")
    }
}

fn style(color: Color) -> ui::TextStyle {
    ui::TextStyle {
        size: None,
        color: Some(color),
        monospace: false,
        strong: false,
        wrap: true,
    }
}

fn line(from: (f32, f32), to: (f32, f32), width: f32, color: Color) -> Shape {
    Shape::Line(LineShape {
        from: Point { x: from.0, y: from.1 },
        to: Point { x: to.0, y: to.1 },
        stroke: Stroke { width, color },
    })
}

fn path(points: Vec<Point>, width: f32) -> Option<Shape> {
    (points.len() >= 2).then(|| {
        Shape::Path(PathShape {
            points,
            stroke: Stroke { width, color: CURVE },
            closed: false,
        })
    })
}

fn dot(center: Point, radius: f32, color: Color) -> Shape {
    Shape::Circle(CircleShape {
        center,
        radius,
        fill: Some(color),
        stroke: Some(Stroke { width: 1.5, color: rgb(10, 12, 16) }),
    })
}

fn text(at: (f32, f32), text: &str, anchor: Anchor) -> Shape {
    Shape::Text(TextShape {
        position: Point { x: at.0, y: at.1 },
        anchor,
        text: text.into(),
        size: 12.0,
        color: TEXT,
        monospace: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_nice() {
        assert_eq!(nice_step(0.7), 1.0);
        assert_eq!(nice_step(1.3), 2.0);
        assert_eq!(nice_step(3.0), 5.0);
        assert_eq!(nice_step(7.0), 10.0);
        assert_eq!(nice_step(0.03), 0.05);
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!(short(0.25), "0.25");
        assert_eq!(short(2.0), "2");
        assert_eq!(short(-0.0), "0");
        assert_eq!(short(1.0 / 3.0), "0.3333");
        assert_eq!(short(1.5e-7), "1.50e-7");
    }

    #[test]
    fn the_view_converts_both_ways() {
        let view = View { center: (1.0, 2.0), units_per_point: 0.5 };
        let size = Point { x: 100.0, y: 50.0 };
        let at = view.to_screen(size, (3.0, 1.0));
        assert_eq!((at.x, at.y), (54.0, 27.0));
        assert_eq!(view.to_world(size, at), (3.0, 1.0));
    }

    #[test]
    fn values_of_arguments_and_stdin() {
        let expr = expr::parse("x^2").unwrap();
        let args = ["2".to_string(), "-".to_string()];
        assert_eq!(values(&expr, &args, Some("3\n\n0.5\n")).unwrap(), "4\n9\n0.25\n");
        assert!(values(&expr, &["a".to_string()], None).unwrap_err().contains("\"a\""));
    }
}
