use egui::{vec2, Color32, FontId, Painter, Pos2, Rect, Rounding, Stroke};

use super::{
    convert::{clamp_finite, to_align, to_color, to_stroke, MAX_COORDINATE},
    Frame,
};
use crate::plugins::plugin_host::bindings::vonal::plugin::{
    types::Point,
    ui::{CircleShape, LineShape, PathShape, RectShape, Shape, TextShape},
};

impl Frame {
    pub fn draw(&mut self, shapes: &[Shape]) -> Result<(), String> {
        let rect = self
            .last_canvas
            .ok_or("draw needs a canvas: call canvas first, in the same frame")?;
        let canvas = Canvas {
            painter: self.painter_at(rect),
            origin: rect.min,
        };
        for shape in shapes {
            canvas.draw(shape);
        }
        Ok(())
    }
}

struct Canvas {
    painter: Painter,
    origin: Pos2,
}

impl Canvas {
    /// Shapes at impossible positions are skipped
    fn draw(&self, shape: &Shape) -> Option<()> {
        match shape {
            Shape::Line(line) => self.draw_line(line),
            Shape::Path(path) => self.draw_path(path),
            Shape::Rect(rect) => self.draw_rect(rect),
            Shape::Circle(circle) => self.draw_circle(circle),
            Shape::Text(text) => self.draw_text(text),
        }
    }

    fn position(&self, point: &Point) -> Option<Pos2> {
        let is_valid = |v: f32| v.is_finite() && v.abs() <= MAX_COORDINATE;
        (is_valid(point.x) && is_valid(point.y)).then(|| self.origin + vec2(point.x, point.y))
    }

    fn draw_line(&self, line: &LineShape) -> Option<()> {
        let ends = [self.position(&line.from)?, self.position(&line.to)?];
        self.painter.line_segment(ends, to_stroke(&line.stroke));
        Some(())
    }

    fn draw_path(&self, path: &PathShape) -> Option<()> {
        let points: Vec<Pos2> = path.points.iter().map(|point| self.position(point)).collect::<Option<_>>()?;
        if points.len() < 2 {
            return None;
        }
        let stroke = to_stroke(&path.stroke);
        self.painter.add(match path.closed {
            true => egui::Shape::closed_line(points, stroke),
            false => egui::Shape::line(points, stroke),
        });
        Some(())
    }

    fn draw_rect(&self, rect: &RectShape) -> Option<()> {
        self.painter.rect(
            Rect::from_two_pos(self.position(&rect.min)?, self.position(&rect.max)?),
            Rounding::same(clamp_finite(rect.rounding, 0.0, MAX_COORDINATE)),
            rect.fill.map_or(Color32::TRANSPARENT, to_color),
            rect.stroke.as_ref().map_or(Stroke::NONE, to_stroke),
        );
        Some(())
    }

    fn draw_circle(&self, circle: &CircleShape) -> Option<()> {
        self.painter.circle(
            self.position(&circle.center)?,
            clamp_finite(circle.radius, 0.0, MAX_COORDINATE),
            circle.fill.map_or(Color32::TRANSPARENT, to_color),
            circle.stroke.as_ref().map_or(Stroke::NONE, to_stroke),
        );
        Some(())
    }

    fn draw_text(&self, text: &TextShape) -> Option<()> {
        let size = clamp_finite(text.size, 4.0, 200.0);
        let font = match text.monospace {
            true => FontId::monospace(size),
            false => FontId::proportional(size),
        };
        let position = self.position(&text.position)?;
        self.painter.text(position, to_align(text.anchor), &text.text, font, to_color(text.color));
        Some(())
    }
}
