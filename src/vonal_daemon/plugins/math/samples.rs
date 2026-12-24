use serde::Deserialize;

use super::{equation::EquationKind, marching_squares::marching_squares};

pub type Line = Vec<[f64; 2]>;

#[derive(Debug, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum SamplingAnswer {
    Sampled {
        graphs: Vec<SampledEquation>,
        error: Option<String>,
    },
    /// E.g. `[x == 1 for x in range(3)]`, which is plain python
    NotEquations,
    Failed {
        error: String,
    },
}

#[derive(Debug, Deserialize)]
pub struct SampledEquation {
    label: Option<String>,
    samples: Samples,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Samples {
    YOfX(FunctionSamples),
    XOfY(FunctionSamples),
    Implicit(GridCrossings),
}

#[derive(Debug, Deserialize)]
struct FunctionSamples {
    arguments: Vec<f64>,
    values: Vec<Option<f64>>,
    /// `middle_values[k]` is between `values[k]` and `values[k + 1]`
    middle_values: Vec<Option<f64>>,
}

/// `horizontal_crossings[j][i]` is where the graph crosses the edge from
/// `(xs[i], ys[j])` to `(xs[i + 1], ys[j])`, from 0 to 1. The vertical ones go
/// to `(xs[i], ys[j + 1])`.
#[derive(Debug, Deserialize)]
pub struct GridCrossings {
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
    pub horizontal_crossings: Vec<Vec<Option<f64>>>,
    pub vertical_crossings: Vec<Vec<Option<f64>>>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    pub kind: EquationKind,
    pub label: Option<String>,
    pub lines: Vec<Line>,
    /// Without outliers. `None` for implicit equations.
    pub value_range: Option<[f64; 2]>,
}

impl From<SampledEquation> for Graph {
    fn from(SampledEquation { label, samples }: SampledEquation) -> Self {
        match samples {
            Samples::YOfX(samples) => Graph {
                kind: EquationKind::YOfX,
                label,
                lines: samples.split_into_lines(),
                value_range: value_range_without_outliers(&samples.values),
            },
            Samples::XOfY(samples) => Graph {
                kind: EquationKind::XOfY,
                label,
                lines: samples.split_into_lines().into_iter().map(swap_axes).collect(),
                value_range: value_range_without_outliers(&samples.values),
            },
            Samples::Implicit(crossings) => Graph {
                kind: EquationKind::Implicit,
                label,
                lines: marching_squares(&crossings),
                value_range: None,
            },
        }
    }
}

fn swap_axes(line: Line) -> Line {
    line.into_iter().map(|[a, b]| [b, a]).collect()
}

impl FunctionSamples {
    /// Lines break where there's no value, and at jumps, like the asymptotes of tan(x)
    fn split_into_lines(&self) -> Vec<Line> {
        let min_jump = value_range_without_outliers(&self.values).map_or(f64::INFINITY, |[low, high]| (high - low) * 0.2);
        let mut lines = vec![Line::new()];
        for (k, (argument, value)) in self.arguments.iter().zip(&self.values).enumerate() {
            let Some(value) = value else {
                lines.push(Line::new());
                continue;
            };
            let current_line = lines.last_mut().expect("there's always a line");
            match current_line.last() {
                Some(&[_, previous]) if is_jump(previous, *value, self.middle_values.get(k - 1).copied().flatten(), min_jump) => {
                    lines.push(vec![[*argument, *value]]);
                }
                _ => current_line.push([*argument, *value]),
            }
        }
        lines.retain(|line| line.len() > 1);
        lines
    }
}

/// When the samples are dense enough, the middle value of a continuous
/// function is between the two sides.
fn is_jump(left: f64, right: f64, middle: Option<f64>, min_jump: f64) -> bool {
    if (right - left).abs() <= min_jump {
        return false;
    }
    match middle {
        Some(middle) => middle < left.min(right) || middle > left.max(right),
        None => true,
    }
}

fn value_range_without_outliers(values: &[Option<f64>]) -> Option<[f64; 2]> {
    let mut sorted: Vec<f64> = values.iter().flatten().copied().collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let (smallest, biggest) = (*sorted.first()?, *sorted.last()?);
    let percentile = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    let (low, high) = (percentile(0.05), percentile(0.95));
    let usual_span = high - low;
    let min = smallest.max(low - usual_span * 3.0);
    let max = biggest.min(high + usual_span * 3.0);
    let is_constant = max - min < 1e-9;
    if is_constant {
        let padding = (max.abs() * 0.5).max(1.0);
        return Some([min - padding, max + padding]);
    }
    Some([min, max])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(arguments: &[f64], values: &[Option<f64>], middle_values: &[Option<f64>]) -> Vec<Line> {
        let samples = FunctionSamples {
            arguments: arguments.to_vec(),
            values: values.to_vec(),
            middle_values: middle_values.to_vec(),
        };
        samples.split_into_lines()
    }

    #[test]
    fn splits_at_missing_values() {
        let arguments = [0., 1., 2., 3., 4., 5.];
        let values = [Some(0.), Some(1.), None, Some(3.), Some(4.), Some(5.)];
        let middle_values = [Some(0.5), None, None, Some(3.5), Some(4.5)];
        assert_eq!(
            lines(&arguments, &values, &middle_values),
            vec![vec![[0., 0.], [1., 1.]], vec![[3., 3.], [4., 4.], [5., 5.]]]
        );
    }

    #[test]
    fn splits_at_asymptotes() {
        let arguments = [0., 1., 2., 3., 4., 5.];
        let like_tan = [Some(1.), Some(2.), Some(50.), Some(-50.), Some(-2.), Some(-1.)];
        let middle_values = [Some(1.5), Some(5.), Some(200.), Some(-5.), Some(-1.5)];
        let lines = lines(&arguments, &like_tan, &middle_values);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].last(), Some(&[2., 50.]));
        assert_eq!(lines[1].first(), Some(&[3., -50.]));
    }

    #[test]
    fn keeps_steep_continuous_functions() {
        let arguments: Vec<f64> = (0..20).map(|k| k as f64).collect();
        let values: Vec<Option<f64>> = arguments.iter().map(|t| Some(3f64.powf(*t))).collect();
        let middle_values: Vec<Option<f64>> = arguments.iter().map(|t| Some(3f64.powf(t + 0.5))).collect();
        let lines = lines(&arguments, &values, &middle_values[..19]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), 20);
    }

    #[test]
    fn value_range_ignores_outliers() {
        let mut values: Vec<Option<f64>> = (0..100).map(|k| Some(k as f64 / 10.0)).collect();
        values.push(Some(1e9));
        let [low, high] = value_range_without_outliers(&values).unwrap();
        assert_eq!(low, 0.0);
        assert!(high < 100.0);
        assert_eq!(value_range_without_outliers(&[Some(2.0), Some(2.0)]), Some([1.0, 3.0]));
        assert_eq!(value_range_without_outliers(&[None]), None);
    }

    #[test]
    fn reads_the_answers_of_python() {
        let answer = r#"{"outcome": "sampled", "error": "NameError", "graphs": [{"label": null, "samples":
            {"kind": "x_of_y", "arguments": [0, 1, 2], "values": [0, 3, null], "middle_values": [0.5, null]}}]}"#;
        let Ok(SamplingAnswer::Sampled { graphs, error }) = serde_json::from_str(answer) else {
            panic!("expected samples");
        };
        assert_eq!(error.as_deref(), Some("NameError"));
        let graphs: Vec<Graph> = graphs.into_iter().map(Graph::from).collect();
        assert_eq!(graphs[0].kind, EquationKind::XOfY);
        assert_eq!(graphs[0].lines, vec![vec![[0., 0.], [3., 1.]]]);
    }
}
