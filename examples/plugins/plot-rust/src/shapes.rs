use crate::vonal::plugin::{
    types::{Color, Point},
    ui::{self, Anchor, CircleShape, LineShape, PathShape, Shape, Stroke, TextShape},
};

pub const CURVE: Color = rgb(100, 180, 255);
pub const PIN: Color = rgb(255, 140, 90);
pub const AXIS: Color = Color { r: 255, g: 255, b: 255, a: 90 };
pub const GRID: Color = Color { r: 255, g: 255, b: 255, a: 18 };
pub const TEXT: Color = rgb(150, 150, 150);
pub const ERROR: Color = rgb(255, 120, 100);

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

pub fn style(color: Color) -> ui::TextStyle {
    ui::TextStyle {
        size: None,
        color: Some(color),
        monospace: false,
        strong: false,
        wrap: true,
    }
}

pub fn line(from: (f32, f32), to: (f32, f32), width: f32, color: Color) -> Shape {
    Shape::Line(LineShape {
        from: Point { x: from.0, y: from.1 },
        to: Point { x: to.0, y: to.1 },
        stroke: Stroke { width, color },
    })
}

pub fn path(points: Vec<Point>, width: f32) -> Option<Shape> {
    (points.len() >= 2).then(|| {
        Shape::Path(PathShape {
            points,
            stroke: Stroke { width, color: CURVE },
            closed: false,
        })
    })
}

pub fn dot(center: Point, radius: f32, color: Color) -> Shape {
    Shape::Circle(CircleShape {
        center,
        radius,
        fill: Some(color),
        stroke: Some(Stroke { width: 1.5, color: rgb(10, 12, 16) }),
    })
}

pub fn text(at: (f32, f32), text: &str, anchor: Anchor) -> Shape {
    Shape::Text(TextShape {
        position: Point { x: at.0, y: at.1 },
        anchor,
        text: text.into(),
        size: 12.0,
        color: TEXT,
        monospace: false,
    })
}
