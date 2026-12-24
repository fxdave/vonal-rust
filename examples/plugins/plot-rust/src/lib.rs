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
    client,
    config::{self, Value},
    host, query,
    ui::{self, CanvasInput, Toggle},
};

use expr::Expr;
use number::shorten;
use shapes::{style, ERROR, PIN, TEXT};
use view::View;
use vonalc_command::{reply, EXIT_CANCELLED};

mod drawing;
mod expr;
mod number;
mod shapes;
mod view;
mod vonalc_command;

struct Plot {
    prefix: String,
    height: f32,
    formula: String,
    expr: Result<Expr, String>,
    /// `None` until the size of the canvas is known
    view: Option<View>,
    has_grid: bool,
    has_crosshair: bool,
    is_thick: bool,
    pinned: Option<(f64, f64)>,
    notice: Option<String>,
    is_picking_for_command: bool,
}

thread_local! {
    static PLOT: RefCell<Plot> = RefCell::new(Plot {
        prefix: "plot ".into(),
        height: 320.0,
        formula: String::new(),
        expr: Err(String::new()),
        view: None,
        has_grid: true,
        has_crosshair: true,
        is_thick: false,
        pinned: None,
        notice: None,
        is_picking_for_command: false,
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
        PLOT.with_borrow_mut(|plot| plot.run_command(args, stdin));
    }

    fn window_hidden() {
        PLOT.with_borrow_mut(|plot| {
            if std::mem::take(&mut plot.is_picking_for_command) {
                reply(EXIT_CANCELLED, "", "");
            }
        });
    }
}

export!(Component);

impl Plot {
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
        }
        let expr = match &self.expr {
            Ok(expr) => expr.clone(),
            Err(error) => {
                ui::passive_row();
                ui::styled_label(&format!("Can't plot it: {error}"), style(ERROR));
                return;
            }
        };

        ui::start_unselected();
        self.is_picking_for_command &= client::waiting();
        if self.is_picking_for_command {
            ui::passive_row();
            ui::styled_label("Click a point to give it to vonalc", style(PIN));
        }
        ui::passive_row();
        let input = ui::canvas(0.0, self.height);
        self.move_view_and_pin(&input, &expr);
        self.draw(&input, &expr);

        self.show_settings();
        self.show_actions(input.size.x);
    }

    fn show_settings(&mut self) {
        ui::section_title("View");
        ui::row();
        ui::setting_label("Show");
        let toggles = [
            Toggle { name: "Grid".into(), on: self.has_grid },
            Toggle { name: "Crosshair".into(), on: self.has_crosshair },
        ];
        match ui::toggles(&toggles) {
            Some(0) => self.has_grid = !self.has_grid,
            Some(1) => self.has_crosshair = !self.has_crosshair,
            _ => {}
        }
        ui::row();
        ui::setting_label("Line");
        if let Some(selected) = ui::select(&["Thin".into(), "Thick".into()], self.is_thick as u32) {
            self.is_thick = selected == 1;
        }
    }

    fn show_actions(&mut self, canvas_width: f32) {
        ui::row();
        if let Some((x, y)) = self.pinned {
            if ui::accent_action(&format!("Copy ({}, {})", shorten(x), shorten(y))) {
                host::copy(&format!("{x}, {y}"));
                self.notice = Some("Copied".into());
            }
        }
        if ui::secondary_action("Reset view") {
            self.view = Some(View::home(canvas_width));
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

    fn move_view_and_pin(&mut self, input: &CanvasInput, expr: &Expr) {
        let size = input.size;
        let view = self.view.get_or_insert_with(|| View::home(size.x));
        if input.double_clicked {
            *view = View::home(size.x);
            return;
        }
        if input.dragging {
            view.drag(input.drag_delta);
        }
        let zoom_of_scrolling = (input.scroll.y as f64 * 0.003).exp();
        let factor = input.zoom as f64 * zoom_of_scrolling;
        if let (Some(at), true) = (input.hover, factor != 1.0) {
            view.zoom_around(size, at, factor);
        }
        if let (true, Some(at)) = (input.clicked, input.hover) {
            let x = view.to_world(size, at).0;
            let y = expr.eval(x);
            self.pinned = y.is_finite().then_some((x, y));
            self.notice = None;
            if let (true, Some((x, y))) = (self.is_picking_for_command, self.pinned) {
                self.is_picking_for_command = false;
                reply(0, &format!("{x}\t{y}\n"), "");
                host::hide_window();
            }
        }
    }
}
