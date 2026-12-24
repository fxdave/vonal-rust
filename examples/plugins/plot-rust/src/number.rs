/// 1, 2 or 5 times a power of 10, at least `min`
pub fn nice_step(min: f64) -> f64 {
    let magnitude = 10f64.powf(min.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| m * magnitude)
        .find(|step| *step >= min)
        .unwrap_or(10.0 * magnitude)
}

/// Like 0.25 or 1.50e-7
pub fn shorten(value: f64) -> String {
    if value == 0.0 || (1e-4..1e6).contains(&value.abs()) {
        let text = format!("{value:.4}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" { "0".into() } else { text.into() }
    } else {
        format!("{value:.2e}")
    }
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
        assert_eq!(shorten(0.25), "0.25");
        assert_eq!(shorten(2.0), "2");
        assert_eq!(shorten(-0.0), "0");
        assert_eq!(shorten(1.0 / 3.0), "0.3333");
        assert_eq!(shorten(1.5e-7), "1.50e-7");
    }
}
