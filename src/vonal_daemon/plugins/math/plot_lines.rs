use egui::{
    plot::{Line, PlotPoints, PlotUi},
    Color32,
};

use super::samples::Graph;

pub const COLORS_ON_DARK: [Color32; 8] = [
    Color32::from_rgb(100, 180, 255),
    Color32::from_rgb(255, 140, 90),
    Color32::from_rgb(120, 220, 120),
    Color32::from_rgb(230, 110, 200),
    Color32::from_rgb(240, 210, 90),
    Color32::from_rgb(90, 220, 220),
    Color32::from_rgb(180, 150, 255),
    Color32::from_rgb(220, 220, 220),
];

pub const COLORS_ON_LIGHT: [Color32; 8] = [
    Color32::from_rgb(31, 119, 180),
    Color32::from_rgb(230, 100, 10),
    Color32::from_rgb(44, 160, 44),
    Color32::from_rgb(214, 39, 40),
    Color32::from_rgb(148, 103, 189),
    Color32::from_rgb(140, 86, 75),
    Color32::from_rgb(200, 80, 170),
    Color32::from_rgb(90, 90, 90),
];

pub struct LineStyle<'a> {
    pub colors: &'a [Color32],
    pub width: f32,
    pub is_in_legend: bool,
}

pub fn add_lines(plot_ui: &mut PlotUi, graphs: &[Graph], style: &LineStyle) {
    for (graph, color) in graphs.iter().zip(style.colors.iter().cycle()) {
        for points in &graph.lines {
            let mut line = Line::new(PlotPoints::new(points.clone()))
                .color(*color)
                .width(style.width);
            if let Some(label) = graph.label.as_deref().filter(|_| style.is_in_legend) {
                line = line.name(label);
            }
            plot_ui.line(line);
        }
    }
}
