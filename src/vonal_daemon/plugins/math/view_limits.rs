use egui::plot::PlotBounds;

/// egui pans with f32 math (pixels times units per pixel), which overflows to
/// NaN when the view is wider than about 1e38 units per pixel, and then the
/// plot panics.
pub const VIEW_LIMIT: f64 = 1e30;

/// `None` when the bounds aren't numbers, like before the first frame
pub fn limit_bounds(bounds: &PlotBounds) -> Option<PlotBounds> {
    let [x0, y0] = bounds.min();
    let [x1, y1] = bounds.max();
    let (x0, x1) = limit_axis(x0, x1)?;
    let (y0, y1) = limit_axis(y0, y1)?;
    Some(PlotBounds::from_min_max([x0, y0], [x1, y1]))
}

/// Gives back exactly the same numbers when they are inside the limits
fn limit_axis(min: f64, max: f64) -> Option<(f64, f64)> {
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    // min + max and max - min could overflow
    let center = min * 0.5 + max * 0.5;
    let half_width = max * 0.5 - min * 0.5;
    let limited_center = center.clamp(-VIEW_LIMIT, VIEW_LIMIT);
    let min_half_width_with_different_ends = limited_center.abs().max(1.0) * 1e-9;
    let allowed_half_widths = min_half_width_with_different_ends..=VIEW_LIMIT;
    if center == limited_center && allowed_half_widths.contains(&half_width) {
        return Some((min, max));
    }
    let half_width = half_width.clamp(*allowed_half_widths.start(), *allowed_half_widths.end());
    Some((limited_center - half_width, limited_center + half_width))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_normal_views() {
        assert_eq!(limit_axis(-10.0, 10.0), Some((-10.0, 10.0)));
        assert_eq!(limit_axis(0.1, 0.2), Some((0.1, 0.2)));
        assert_eq!(limit_axis(f64::INFINITY, f64::NEG_INFINITY), None);
    }

    #[test]
    fn limits_big_views() {
        assert_eq!(limit_axis(-1e300, 1e300), Some((-VIEW_LIMIT, VIEW_LIMIT)));
        let (min, max) = limit_axis(1e200, 1e200 + 1e190).unwrap();
        assert!(max <= 2.0 * VIEW_LIMIT && min < max);
    }

    #[test]
    fn moves_equal_ends_apart() {
        let (min, max) = limit_axis(1e20, 1e20).unwrap();
        assert!(max - min >= 1e20 * 1e-9);
    }
}
