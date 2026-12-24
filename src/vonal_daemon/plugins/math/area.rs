use egui::plot::PlotBounds;
use serde::Serialize;

use super::{equation::EquationKind, samples::Graph};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Area {
    pub x: [f64; 2],
    pub y: [f64; 2],
}

impl Area {
    pub fn of_bounds(bounds: &PlotBounds) -> Self {
        let [x0, y0] = bounds.min();
        let [x1, y1] = bounds.max();
        Self { x: [x0, x1], y: [y0, y1] }
    }

    pub fn is_finite(&self) -> bool {
        self.x.iter().chain(&self.y).all(|v| v.is_finite())
    }

    pub fn widened_to_aspect(self, aspect: f64) -> Self {
        let [x0, x1] = self.x;
        let [y0, y1] = self.y;
        let (width, height) = (x1 - x0, y1 - y0);
        if width / height < aspect {
            let padding = (height * aspect - width) / 2.0;
            Self { x: [x0 - padding, x1 + padding], ..self }
        } else {
            let padding = (width / aspect - height) / 2.0;
            Self { y: [y0 - padding, y1 + padding], ..self }
        }
    }

    /// The values of the functions, which python knows, instead of the
    /// configured range. Implicit equations are only sampled in `self`, so
    /// all of it is kept for them.
    pub fn fitted_to_values(self, graphs: &[Graph]) -> Self {
        let has_implicit = graphs.iter().any(|graph| graph.kind == EquationKind::Implicit);
        let fit = |range: [f64; 2], kind: EquationKind| {
            let values = graphs
                .iter()
                .filter(|graph| graph.kind == kind)
                .filter_map(|graph| graph.value_range)
                .reduce(union);
            match values {
                None => range,
                Some([low, high]) => {
                    let padding = (high - low) * 0.05;
                    let values = [low - padding, high + padding];
                    if has_implicit { union(range, values) } else { values }
                }
            }
        };
        Self {
            x: fit(self.x, EquationKind::XOfY),
            y: fit(self.y, EquationKind::YOfX),
        }
    }

    pub fn needs_resampling_for(&self, visible: &Area, kinds: &[EquationKind]) -> bool {
        let x_moved = has_moved(self.x, visible.x);
        let y_moved = has_moved(self.y, visible.y);
        kinds.iter().any(|kind| match kind {
            EquationKind::YOfX => x_moved,
            EquationKind::XOfY => y_moved,
            EquationKind::Implicit | EquationKind::List => x_moved || y_moved,
        })
    }
}

fn union([a, b]: [f64; 2], [c, d]: [f64; 2]) -> [f64; 2] {
    [a.min(c), b.max(d)]
}

fn has_moved(sampled: [f64; 2], visible: [f64; 2]) -> bool {
    let tolerance = (sampled[1] - sampled[0]).abs() * 0.02;
    (sampled[0] - visible[0]).abs() > tolerance || (sampled[1] - visible[1]).abs() > tolerance
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(kind: EquationKind, value_range: Option<[f64; 2]>) -> Graph {
        Graph {
            kind,
            value_range,
            ..Default::default()
        }
    }

    #[test]
    fn first_view_shows_the_values() {
        let area = Area { x: [-10.0, 10.0], y: [-10.0, 10.0] };
        let y_of_x = graph(EquationKind::YOfX, Some([0.0, 100.0]));
        assert_eq!(area.fitted_to_values(&[y_of_x.clone()]), Area { y: [-5.0, 105.0], ..area });
        let other = graph(EquationKind::YOfX, Some([-100.0, 0.0]));
        assert_eq!(area.fitted_to_values(&[y_of_x, other]), Area { y: [-110.0, 110.0], ..area });
        let small = graph(EquationKind::YOfX, Some([0.0, 1.0]));
        let circle = graph(EquationKind::Implicit, None);
        assert_eq!(area.fitted_to_values(&[small, circle]), area);
    }

    #[test]
    fn only_the_sampled_axis_matters() {
        let area = Area { x: [-10.0, 10.0], y: [-10.0, 10.0] };
        let moved_up = Area { y: [0.0, 20.0], ..area };
        assert!(!area.needs_resampling_for(&moved_up, &[EquationKind::YOfX]));
        assert!(area.needs_resampling_for(&moved_up, &[EquationKind::XOfY]));
        assert!(area.needs_resampling_for(&moved_up, &[EquationKind::YOfX, EquationKind::Implicit]));
    }
}
