use std::collections::HashMap;

use super::samples::{GridCrossings, Line};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Edge {
    /// from (i, j) to (i + 1, j)
    Horizontal(usize, usize),
    /// from (i, j) to (i, j + 1)
    Vertical(usize, usize),
}

pub fn marching_squares(grid: &GridCrossings) -> Vec<Line> {
    let GridCrossings { xs, ys, horizontal_crossings, vertical_crossings } = grid;
    let get = |rows: &[Vec<Option<f64>>], i: usize, j: usize| rows.get(j)?.get(i).copied()?;
    let point = |edge: Edge| -> Option<[f64; 2]> {
        match edge {
            Edge::Horizontal(i, j) => {
                let t = get(horizontal_crossings, i, j)?;
                Some([xs[i] + (xs[i + 1] - xs[i]) * t, ys[j]])
            }
            Edge::Vertical(i, j) => {
                let t = get(vertical_crossings, i, j)?;
                Some([xs[i], ys[j] + (ys[j + 1] - ys[j]) * t])
            }
        }
    };

    let segments = segments_in_cells(xs.len(), ys.len(), |edge| point(edge).is_some());
    join_segments(&segments)
        .into_iter()
        .map(|edges| edges.into_iter().filter_map(point).collect())
        .collect()
}

fn segments_in_cells(columns: usize, rows: usize, is_crossed: impl Fn(Edge) -> bool) -> Vec<[Edge; 2]> {
    let mut segments = Vec::new();
    for j in 0..rows.saturating_sub(1) {
        for i in 0..columns.saturating_sub(1) {
            let edges = [Edge::Horizontal(i, j), Edge::Vertical(i + 1, j), Edge::Horizontal(i, j + 1), Edge::Vertical(i, j)];
            let crossed: Vec<Edge> = edges.into_iter().filter(|edge| is_crossed(*edge)).collect();
            match crossed.len() {
                2 | 3 => segments.push([crossed[0], crossed[1]]),
                4 => {
                    // a saddle, any pairing is a fine guess
                    segments.push([crossed[0], crossed[1]]);
                    segments.push([crossed[2], crossed[3]]);
                }
                _ => {}
            }
        }
    }

    segments
}

fn join_segments(segments: &[[Edge; 2]]) -> Vec<Vec<Edge>> {
    let mut by_edge: HashMap<Edge, Vec<usize>> = HashMap::new();
    for (k, segment) in segments.iter().enumerate() {
        for edge in segment {
            by_edge.entry(*edge).or_default().push(k);
        }
    }
    let mut used = vec![false; segments.len()];
    let take_neighbour = |edge: Edge, used: &mut Vec<bool>| -> Option<Edge> {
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
        while let Some(e) = take_neighbour(edge, &mut used) {
            forward.push(e);
            edge = e;
        }
        let mut backward = Vec::new();
        let mut edge = start;
        while let Some(e) = take_neighbour(edge, &mut used) {
            backward.push(e);
            edge = e;
        }
        backward.reverse();
        backward.extend(forward);
        lines.push(backward);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_around_the_middle_of_a_grid_is_closed() {
        let horizontal_crossings = vec![
            vec![None, None],
            vec![Some(0.5), Some(0.5)],
            vec![None, None],
        ];
        let vertical_crossings = vec![vec![None, Some(0.5), None], vec![None, Some(0.5), None]];
        let lines = marching_squares(&GridCrossings {
            xs: vec![0., 1., 2.],
            ys: vec![0., 1., 2.],
            horizontal_crossings,
            vertical_crossings,
        });
        assert_eq!(lines.len(), 1);
        let corners_of_diamond = 4;
        assert_eq!(lines[0].len(), corners_of_diamond + 1);
        assert_eq!(lines[0].first(), lines[0].last());
    }
}
