//! Plots equations like `y == 3**x` or `x**2 + y**2 == 1`, or a list of them
//! like `[y == x**i for i in range(3)]`.
//!
//! Python samples the equation (see graph.py) and prints JSON.
//! Rust turns the samples into line segments.

use serde::Deserialize;
use std::collections::HashMap;

/// The python program which samples an equation.
pub const PYTHON_PROGRAM: &str = include_str!("graph.py");

/// An expression of the form `lhs == rhs` which uses `x` or `y`.
#[derive(Debug, Clone, PartialEq)]
pub struct Equation {
    /// The expression as it was typed
    pub text: String,
    pub lhs: String,
    pub rhs: String,
    pub kind: EquationKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum EquationKind {
    /// `y == f(x)`, `rhs` is `f(x)`
    #[default]
    YOfX,
    /// `x == f(y)`, `rhs` is `f(y)`
    XOfY,
    /// Anything else, like `x**2 + y**2 == 1`
    Implicit,
    /// A list, tuple or comprehension of equations, `rhs` is all of it.
    /// Python decides if it really is one, and the kind of each equation.
    Multi,
}

impl Equation {
    /// Returns an equation if the expression is one, `None` otherwise.
    pub fn parse(expression: &str) -> Option<Self> {
        let Some(at) = find_top_level_equals(expression) else {
            return Self::parse_multi(expression);
        };
        let lhs = expression[..at].trim();
        let rhs = expression[at + 2..].trim();
        if lhs.is_empty() || rhs.is_empty() {
            return None;
        }

        let lhs_names = free_names(lhs);
        let rhs_names = free_names(rhs);
        let uses = |name: &str| lhs_names.iter().chain(&rhs_names).any(|n| n == name);
        if !uses("x") && !uses("y") {
            return None;
        }
        // things like `lambda x: x == 1` or `[x for x in a] == b` are not graphs
        if lhs_names.iter().chain(&rhs_names).any(|n| n == "lambda" || n == "for") {
            return None;
        }

        let only = |names: &Vec<String>, name: &str| names.iter().all(|n| n != name);
        let (kind, lhs, rhs) = if lhs == "y" && only(&rhs_names, "y") {
            (EquationKind::YOfX, lhs, rhs)
        } else if rhs == "y" && only(&lhs_names, "y") {
            (EquationKind::YOfX, rhs, lhs)
        } else if lhs == "x" && only(&rhs_names, "x") && rhs_names.iter().any(|n| n == "y") {
            (EquationKind::XOfY, lhs, rhs)
        } else if rhs == "x" && only(&lhs_names, "x") && lhs_names.iter().any(|n| n == "y") {
            (EquationKind::XOfY, rhs, lhs)
        } else {
            (EquationKind::Implicit, lhs, rhs)
        };

        Some(Self {
            text: expression.trim().to_string(),
            lhs: lhs.to_string(),
            rhs: rhs.to_string(),
            kind,
        })
    }

    /// The mode argument of graph.py
    pub fn mode(&self) -> &'static str {
        match self.kind {
            EquationKind::YOfX => "x",
            EquationKind::XOfY => "y",
            EquationKind::Implicit => "implicit",
            EquationKind::Multi => "multi",
        }
    }

    /// Things like `[y == x**i for i in range(3)]` or `(y == x, y == -x)`:
    /// brackets around all of it, with `==` and `x` or `y` inside.
    fn parse_multi(expression: &str) -> Option<Self> {
        let text = expression.trim();
        if !is_wrapped(text) || !text.contains("==") {
            return None;
        }
        let names = free_names(text);
        if !names.iter().any(|n| n == "x" || n == "y") || names.iter().any(|n| n == "lambda") {
            return None;
        }
        Some(Self {
            text: text.to_string(),
            lhs: String::new(),
            rhs: text.to_string(),
            kind: EquationKind::Multi,
        })
    }
}

/// Whether the first bracket closes at the very end, like `[...]` but not `(a) + (b)`.
fn is_wrapped(text: &str) -> bool {
    let bytes = text.as_bytes();
    let (Some(&first), Some(&last)) = (bytes.first(), bytes.last()) else {
        return false;
    };
    if !matches!((first, last), (b'[', b']') | (b'(', b')')) {
        return false;
    }
    let mut depth = 0;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'\'' | b'"' => quote = Some(c),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return i == bytes.len() - 1;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    false
}

/// Finds the only `==` which is not inside brackets or strings.
fn find_top_level_equals(expression: &str) -> Option<usize> {
    let bytes = expression.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut found = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'\'' | b'"' => quote = Some(c),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b'=' if depth == 0 && bytes.get(i + 1) == Some(&b'=') => {
                    let before = if i > 0 { bytes[i - 1] } else { b' ' };
                    let after = bytes.get(i + 2).copied().unwrap_or(b' ');
                    if b"=!<>".contains(&before) || after == b'=' || found.is_some() {
                        return None;
                    }
                    found = Some(i);
                    i += 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    found
}

/// Names used in a python expression, without attributes (`a.x`) and strings.
fn free_names(expression: &str) -> Vec<String> {
    let chars: Vec<char> = expression.chars().collect();
    let mut names = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != c {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
        } else if c.is_ascii_digit() {
            // numbers like 1e5, 0x1f or 1.5j
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let is_attribute = chars[..start]
                .iter()
                .rev()
                .find(|c| !c.is_whitespace())
                .map_or(false, |c| *c == '.');
            if !is_attribute {
                names.push(chars[start..i].iter().collect());
            }
        } else {
            i += 1;
        }
    }
    names
}

/// The output of graph.py
#[derive(Debug, Default, Deserialize)]
pub struct Samples {
    pub mode: String,
    #[serde(default)]
    pub ts: Vec<f64>,
    #[serde(default)]
    pub vs: Vec<Option<f64>>,
    #[serde(default)]
    pub mids: Vec<Option<f64>>,
    #[serde(default)]
    pub xs: Vec<f64>,
    #[serde(default)]
    pub ys: Vec<f64>,
    #[serde(default)]
    pub h: Vec<Vec<Option<f64>>>,
    #[serde(default)]
    pub v: Vec<Vec<Option<f64>>>,
    #[serde(default)]
    pub error: Option<String>,
    /// The equation, in a list of them
    #[serde(default)]
    pub label: Option<String>,
    /// The equations of mode "multi"
    #[serde(default)]
    pub graphs: Vec<Samples>,
}

/// Lines of one equation to draw, ready for the plot.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Graph {
    pub kind: EquationKind,
    /// The equation, shown in the legend when there are more
    pub label: Option<String>,
    pub lines: Vec<Vec<[f64; 2]>>,
    /// A good default view as `[min, max]` for the axis of the values.
    /// `None` for implicit equations, they use the sampled area.
    pub value_range: Option<[f64; 2]>,
}

impl Samples {
    pub fn parse(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    /// One graph for each equation. Mode "none" means it wasn't a list of
    /// equations: `None`, so it's shown as text.
    pub fn into_graphs(self) -> Option<Vec<Graph>> {
        match self.mode.as_str() {
            "none" => None,
            "multi" => Some(self.graphs.into_iter().map(Samples::into_graph).collect()),
            _ => Some(vec![self.into_graph()]),
        }
    }

    pub fn into_graph(self) -> Graph {
        let label = self.label.clone();
        match self.mode.as_str() {
            "x" | "y" => {
                let segments = split_segments(&self.ts, &self.vs, &self.mids);
                let value_range = value_range(&self.vs);
                let swap = self.mode == "y";
                let lines = segments
                    .into_iter()
                    .map(|segment| {
                        segment
                            .into_iter()
                            .map(|[t, v]| if swap { [v, t] } else { [t, v] })
                            .collect()
                    })
                    .collect();
                let kind = if swap { EquationKind::XOfY } else { EquationKind::YOfX };
                Graph {
                    kind,
                    label,
                    lines,
                    value_range,
                }
            }
            _ => Graph {
                kind: EquationKind::Implicit,
                label,
                lines: marching_squares(&self.xs, &self.ys, &self.h, &self.v),
                value_range: None,
            },
        }
    }
}

/// Splits samples of a function into lines.
/// Lines break where the function has no value and where it jumps (asymptotes).
/// `mids[k]` is the value between `ts[k]` and `ts[k + 1]`.
pub fn split_segments(ts: &[f64], vs: &[Option<f64>], mids: &[Option<f64>]) -> Vec<Vec<[f64; 2]>> {
    let threshold = value_range(vs).map_or(f64::INFINITY, |[lo, hi]| (hi - lo) * 0.2);
    let mut segments = Vec::new();
    let mut current: Vec<[f64; 2]> = Vec::new();
    for (k, (t, v)) in ts.iter().zip(vs).enumerate() {
        let Some(v) = v else {
            if current.len() > 1 {
                segments.push(std::mem::take(&mut current));
            }
            current.clear();
            continue;
        };
        if let Some(&[_, previous]) = current.last() {
            let mid = mids.get(k - 1).copied().flatten();
            if is_jump(previous, *v, mid, threshold) {
                if current.len() > 1 {
                    segments.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
        current.push([*t, *v]);
    }
    if current.len() > 1 {
        segments.push(current);
    }
    segments
}

/// A big step where the middle is not between the two sides is a jump.
/// A continuous function has its middle value between the two sides when
/// the samples are dense enough.
fn is_jump(a: f64, b: f64, mid: Option<f64>, threshold: f64) -> bool {
    if (b - a).abs() <= threshold {
        return false;
    }
    match mid {
        Some(mid) => mid < a.min(b) || mid > a.max(b),
        None => true,
    }
}

/// A view range for the values which ignores huge outliers (like tan(x) near pi/2).
fn value_range(vs: &[Option<f64>]) -> Option<[f64; 2]> {
    let mut sorted: Vec<f64> = vs.iter().flatten().copied().collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let at = |p: f64| sorted[((sorted.len() - 1) as f64 * p).round() as usize];
    let (low, high) = (at(0.05), at(0.95));
    let span = high - low;
    let min = sorted[0].max(low - span * 3.0);
    let max = sorted[sorted.len() - 1].min(high + span * 3.0);
    if max - min < 1e-9 {
        // a constant, show some space around it
        let pad = (max.abs() * 0.5).max(1.0);
        return Some([min - pad, max + pad]);
    }
    Some([min, max])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Edge {
    /// from (i, j) to (i + 1, j)
    H(usize, usize),
    /// from (i, j) to (i, j + 1)
    V(usize, usize),
}

/// Builds lines from the sign changes on the edges of a grid.
/// `h[j][i]` and `v[j][i]` tell where the line crosses an edge (0..1).
pub fn marching_squares(
    xs: &[f64],
    ys: &[f64],
    h: &[Vec<Option<f64>>],
    v: &[Vec<Option<f64>>],
) -> Vec<Vec<[f64; 2]>> {
    let get = |rows: &[Vec<Option<f64>>], i: usize, j: usize| rows.get(j)?.get(i).copied()?;
    let point = |edge: Edge| -> Option<[f64; 2]> {
        match edge {
            Edge::H(i, j) => {
                let t = get(h, i, j)?;
                Some([xs[i] + (xs[i + 1] - xs[i]) * t, ys[j]])
            }
            Edge::V(i, j) => {
                let t = get(v, i, j)?;
                Some([xs[i], ys[j] + (ys[j + 1] - ys[j]) * t])
            }
        }
    };

    // every cell gives zero, one or two segments
    let mut segments: Vec<[Edge; 2]> = Vec::new();
    for j in 0..ys.len().saturating_sub(1) {
        for i in 0..xs.len().saturating_sub(1) {
            let edges = [Edge::H(i, j), Edge::V(i + 1, j), Edge::H(i, j + 1), Edge::V(i, j)];
            let crossed: Vec<Edge> = edges.into_iter().filter(|e| point(*e).is_some()).collect();
            match crossed.len() {
                2 | 3 => segments.push([crossed[0], crossed[1]]),
                4 => {
                    // saddle, any pairing is a fine guess
                    segments.push([crossed[0], crossed[1]]);
                    segments.push([crossed[2], crossed[3]]);
                }
                _ => {}
            }
        }
    }

    // join segments which share an edge into lines
    let mut by_edge: HashMap<Edge, Vec<usize>> = HashMap::new();
    for (k, segment) in segments.iter().enumerate() {
        for edge in segment {
            by_edge.entry(*edge).or_default().push(k);
        }
    }
    let mut used = vec![false; segments.len()];
    let next = |edge: Edge, used: &mut Vec<bool>| -> Option<Edge> {
        let k = *by_edge.get(&edge)?.iter().find(|k| !used[**k])?;
        used[k] = true;
        let [a, b] = segments[k];
        Some(if a == edge { b } else { a })
    };

    let mut lines = Vec::new();
    for k in 0..segments.len() {
        if used[k] {
            continue;
        }
        used[k] = true;
        let [start, end] = segments[k];
        let mut forward = vec![start, end];
        let mut edge = end;
        while let Some(e) = next(edge, &mut used) {
            forward.push(e);
            edge = e;
        }
        let mut backward = Vec::new();
        let mut edge = start;
        while let Some(e) = next(edge, &mut used) {
            backward.push(e);
            edge = e;
        }
        backward.reverse();
        backward.extend(forward);
        lines.push(backward.into_iter().filter_map(point).collect());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(expression: &str) -> Option<EquationKind> {
        Equation::parse(expression).map(|e| e.kind)
    }

    #[test]
    fn detects_equations() {
        assert_eq!(kind("y == 3**x"), Some(EquationKind::YOfX));
        assert_eq!(kind("y==3**x"), Some(EquationKind::YOfX));
        assert_eq!(kind(" sin(x) == y "), Some(EquationKind::YOfX));
        assert_eq!(kind("y == 2"), Some(EquationKind::YOfX));
        assert_eq!(kind("x == y**2"), Some(EquationKind::XOfY));
        assert_eq!(kind("x**2 + y**2 == 1"), Some(EquationKind::Implicit));
        assert_eq!(kind("y**2 == x"), Some(EquationKind::XOfY));
        assert_eq!(kind("x == 3"), Some(EquationKind::Implicit));
        assert_eq!(kind("y == y**2 + x"), Some(EquationKind::Implicit));

        let e = Equation::parse("3**x == y").unwrap();
        assert_eq!((e.lhs.as_str(), e.rhs.as_str()), ("y", "3**x"));
    }

    #[test]
    fn ignores_non_equations() {
        assert_eq!(kind("1 == 1"), None);
        assert_eq!(kind("sin(x)"), None);
        assert_eq!(kind("x <= 1"), None);
        assert_eq!(kind("x != 1"), None);
        assert_eq!(kind("x >= 1"), None);
        assert_eq!(kind("y = 3"), None);
        assert_eq!(kind("y == x == 1"), None);
        assert_eq!(kind("(lambda x: x == 1)(1)"), None);
        assert_eq!(kind("lambda x: x == 1"), None);
        assert_eq!(kind("'x' == 'y'"), None);
        assert_eq!(kind("a.x == b.y"), None);
        assert_eq!(kind("0x1f == 31"), None);
        assert_eq!(kind("y =="), None);
        assert_eq!(kind("'==' + str(x)"), None);
    }

    #[test]
    fn detects_lists_of_equations() {
        assert_eq!(kind("[y == x**i for i in range(3)]"), Some(EquationKind::Multi));
        assert_eq!(kind("(y == sin(x), y == cos(x))"), Some(EquationKind::Multi));
        assert_eq!(kind(" [y == x, x**2 + y**2 == 1] "), Some(EquationKind::Multi));
        // python decides later that this one is plain python
        assert_eq!(kind("[x for x in range(3) if x == 1]"), Some(EquationKind::Multi));
        assert_eq!(
            Equation::parse("[y == x]").unwrap().text,
            "[y == x]".to_string()
        );
    }

    #[test]
    fn ignores_other_lists() {
        assert_eq!(kind("[1, 2] + [3]"), None);
        assert_eq!(kind("(y) + (x == 1)"), None);
        assert_eq!(kind("[a == b for a in range(3)]"), None);
        assert_eq!(kind("[x, y]"), None);
        assert_eq!(kind("[lambda x: x == 1]"), None);
        assert_eq!(kind("[']', x == 1]"), Some(EquationKind::Multi));
    }

    #[test]
    fn splits_at_missing_values() {
        let ts = [0., 1., 2., 3., 4., 5.];
        let vs = [Some(0.), Some(1.), None, Some(3.), Some(4.), Some(5.)];
        let mids = [Some(0.5), None, None, Some(3.5), Some(4.5)];
        let segments = split_segments(&ts, &vs, &mids);
        assert_eq!(
            segments,
            vec![vec![[0., 0.], [1., 1.]], vec![[3., 3.], [4., 4.], [5., 5.]]]
        );
    }

    #[test]
    fn splits_at_asymptotes() {
        // like tan(x) around pi/2
        let ts = [0., 1., 2., 3., 4., 5.];
        let vs = [Some(1.), Some(2.), Some(50.), Some(-50.), Some(-2.), Some(-1.)];
        let mids = [Some(1.5), Some(5.), Some(200.), Some(-5.), Some(-1.5)];
        let segments = split_segments(&ts, &vs, &mids);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].last(), Some(&[2., 50.]));
        assert_eq!(segments[1].first(), Some(&[3., -50.]));
    }

    #[test]
    fn keeps_steep_continuous_functions() {
        let ts: Vec<f64> = (0..20).map(|k| k as f64).collect();
        let vs: Vec<Option<f64>> = ts.iter().map(|t| Some(3f64.powf(*t))).collect();
        let mids: Vec<Option<f64>> = ts.iter().map(|t| Some(3f64.powf(t + 0.5))).collect();
        let segments = split_segments(&ts, &vs, &mids[..19]);
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].len(), 20);
    }

    #[test]
    fn value_range_ignores_outliers() {
        let mut vs: Vec<Option<f64>> = (0..100).map(|k| Some(k as f64 / 10.0)).collect();
        vs.push(Some(1e9));
        let [lo, hi] = value_range(&vs).unwrap();
        assert_eq!(lo, 0.0);
        assert!(hi < 100.0);
        assert_eq!(value_range(&[Some(2.0), Some(2.0)]), Some([1.0, 3.0]));
        assert_eq!(value_range(&[None]), None);
    }

    #[test]
    fn marching_squares_joins_a_closed_line() {
        // a 2x2 grid where only the center point is inside
        let xs = [0., 1., 2.];
        let ys = [0., 1., 2.];
        let h = vec![
            vec![None, None],
            vec![Some(0.5), Some(0.5)],
            vec![None, None],
        ];
        let v = vec![vec![None, Some(0.5), None], vec![None, Some(0.5), None]];
        let lines = marching_squares(&xs, &ys, &h, &v);
        assert_eq!(lines.len(), 1);
        // a closed diamond: 4 points and the first again
        assert_eq!(lines[0].len(), 5);
        assert_eq!(lines[0].first(), lines[0].last());
    }

    #[test]
    fn parses_python_output() {
        let samples = Samples::parse(
            r#"{"mode": "y", "ts": [0, 1, 2], "vs": [0, 1, null], "mids": [0.5, null]}"#,
        )
        .unwrap();
        let graph = samples.into_graph();
        assert_eq!(graph.lines, vec![vec![[0., 0.], [1., 1.]]]);

        let samples =
            Samples::parse(r#"{"mode": "implicit", "xs": [], "ys": [], "h": [], "v": [], "error": "NameError"}"#)
                .unwrap();
        assert_eq!(samples.error.as_deref(), Some("NameError"));
        assert!(Samples::parse("garbage").is_err());
    }
}
