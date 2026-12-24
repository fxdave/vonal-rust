use crate::vonal::plugin::types::Point;

const UNITS_OF_HOME_VIEW: f64 = 20.0;

#[derive(Clone, Copy, PartialEq)]
pub struct View {
    pub center: (f64, f64),
    pub units_per_point: f64,
}

impl View {
    pub fn home(canvas_width: f32) -> Self {
        Self {
            center: (0.0, 0.0),
            units_per_point: UNITS_OF_HOME_VIEW / canvas_width.max(1.0) as f64,
        }
    }

    pub fn to_screen(&self, size: Point, (x, y): (f64, f64)) -> Point {
        Point {
            x: ((x - self.center.0) / self.units_per_point) as f32 + size.x / 2.0,
            y: size.y / 2.0 - ((y - self.center.1) / self.units_per_point) as f32,
        }
    }

    pub fn to_world(&self, size: Point, at: Point) -> (f64, f64) {
        (
            self.center.0 + (at.x - size.x / 2.0) as f64 * self.units_per_point,
            self.center.1 - (at.y - size.y / 2.0) as f64 * self.units_per_point,
        )
    }

    pub fn drag(&mut self, points: Point) {
        self.center.0 -= points.x as f64 * self.units_per_point;
        self.center.1 += points.y as f64 * self.units_per_point;
    }

    pub fn zoom_around(&mut self, size: Point, fixed: Point, factor: f64) {
        let before = self.to_world(size, fixed);
        self.units_per_point = (self.units_per_point / factor).clamp(1e-9, 1e9);
        let after = self.to_world(size, fixed);
        self.center.0 += before.0 - after.0;
        self.center.1 += before.1 - after.1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_converts_both_ways() {
        let view = View { center: (1.0, 2.0), units_per_point: 0.5 };
        let size = Point { x: 100.0, y: 50.0 };
        let at = view.to_screen(size, (3.0, 1.0));
        assert_eq!((at.x, at.y), (54.0, 27.0));
        assert_eq!(view.to_world(size, at), (3.0, 1.0));
    }
}
