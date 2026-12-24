use crate::{
    expr::Expr,
    number::{nice_step, shorten},
    shapes::{dot, line, path, text, AXIS, CURVE, GRID, PIN},
    view::View,
    vonal::plugin::{
        types::Point,
        ui::{self, Anchor, CanvasInput, Shape},
    },
    Plot,
};

const MIN_POINTS_BETWEEN_GRID_LINES: f64 = 70.0;
const MAX_DRAWN_Y: f32 = 1e5;

impl Plot {
    pub fn draw(&self, input: &CanvasInput, expr: &Expr) {
        let Some(view) = self.view else {
            return;
        };
        let size = input.size;
        let mut shapes = grid_and_axes(&view, size, self.has_grid);
        shapes.extend(curve(&view, size, expr, if self.is_thick { 3.5 } else { 2.0 }));
        if let Some(pointer) = input.hover.filter(|_| self.has_crosshair) {
            shapes.extend(crosshair(&view, size, expr, pointer));
        }
        if let Some(point) = self.pinned {
            shapes.push(dot(view.to_screen(size, point), 5.0, PIN));
        }
        ui::draw(&shapes);
    }
}

fn grid_and_axes(view: &View, size: Point, has_grid: bool) -> Vec<Shape> {
    let mut shapes = Vec::new();
    let (left, top) = view.to_world(size, Point { x: 0.0, y: 0.0 });
    let (right, bottom) = view.to_world(size, size);
    let step = nice_step(MIN_POINTS_BETWEEN_GRID_LINES * view.units_per_point);
    let origin = view.to_screen(size, (0.0, 0.0));
    let label_x = origin.x.clamp(2.0, size.x - 40.0);
    let label_y = origin.y.clamp(2.0, size.y - 16.0);
    for i in (left / step).ceil() as i64..=(right / step).floor() as i64 {
        let x = i as f64 * step;
        let at = view.to_screen(size, (x, 0.0)).x;
        if has_grid {
            shapes.push(line((at, 0.0), (at, size.y), 1.0, GRID));
        }
        if i != 0 {
            shapes.push(text((at + 3.0, label_y + 2.0), &shorten(x), Anchor::TopLeft));
        }
    }
    for i in (bottom / step).ceil() as i64..=(top / step).floor() as i64 {
        let y = i as f64 * step;
        let at = view.to_screen(size, (0.0, y)).y;
        if has_grid {
            shapes.push(line((0.0, at), (size.x, at), 1.0, GRID));
        }
        if i != 0 {
            shapes.push(text((label_x + 3.0, at - 2.0), &shorten(y), Anchor::BottomLeft));
        }
    }
    shapes.push(line((0.0, origin.y), (size.x, origin.y), 1.0, AXIS));
    shapes.push(line((origin.x, 0.0), (origin.x, size.y), 1.0, AXIS));
    shapes
}

/// Broken where the function is undefined or jumps
fn curve(view: &View, size: Point, expr: &Expr, width: f32) -> Vec<Shape> {
    let mut shapes = Vec::new();
    let mut unbroken_part: Vec<Point> = Vec::new();
    for column in 0..=size.x as i32 {
        let x = view.to_world(size, Point { x: column as f32, y: 0.0 }).0;
        let point = view.to_screen(size, (x, expr.eval(x)));
        let is_drawable = point.y.is_finite() && point.y.abs() <= MAX_DRAWN_Y;
        let jumps = unbroken_part.last().is_some_and(|last| (last.y - point.y).abs() > size.y * 2.0);
        if !is_drawable || jumps {
            shapes.extend(path(std::mem::take(&mut unbroken_part), width));
        }
        if is_drawable {
            unbroken_part.push(point);
        }
    }
    shapes.extend(path(unbroken_part, width));
    shapes
}

fn crosshair(view: &View, size: Point, expr: &Expr, pointer: Point) -> Vec<Shape> {
    let x = view.to_world(size, pointer).0;
    let y = expr.eval(x);
    let mut shapes = vec![line((pointer.x, 0.0), (pointer.x, size.y), 1.0, AXIS)];
    if y.is_finite() {
        shapes.push(dot(view.to_screen(size, (x, y)), 4.0, CURVE));
    }
    let coordinates = format!("x = {}   y = {}", shorten(x), shorten(y));
    shapes.push(text((8.0, 6.0), &coordinates, Anchor::TopLeft));
    shapes
}
