use std::sync::Arc;

use egui::{
    plot::{Corner, Legend, Plot},
    RichText, Ui,
};

use super::{Camera, ImageSettings};
use crate::plugins::math::{
    plot_lines::{add_lines, LineStyle, COLORS_ON_DARK, COLORS_ON_LIGHT},
    samples::Graph,
};

const TITLE_SIZE: f32 = 22.0;

pub struct Image {
    pub graphs: Arc<Vec<Graph>>,
    pub camera: Camera,
    pub settings: ImageSettings,
    pub title: String,
}

impl Image {
    pub fn draw(&self, ui: &mut Ui) {
        let settings = &self.settings;
        for font in ui.style_mut().text_styles.values_mut() {
            font.size *= settings.text_scale;
        }
        if settings.has_title {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(&self.title).size(TITLE_SIZE * settings.text_scale).strong())
            });
            ui.add_space(6.0);
        }
        let plot_size = ui.available_size();
        let has_legend = settings.has_legend && self.graphs.len() > 1;
        let mut plot = plot_without_interaction()
            .width(plot_size.x)
            .height(plot_size.y)
            .show_axes([settings.has_grid; 2])
            .show_background(!settings.is_transparent);
        if has_legend {
            plot = plot.legend(Legend::default().position(Corner::LeftTop));
        }
        let style = LineStyle {
            colors: if settings.is_light { &COLORS_ON_LIGHT } else { &COLORS_ON_DARK },
            width: settings.line_width,
            is_in_legend: has_legend,
        };
        plot.show(ui, |plot_ui| {
            plot_ui.set_plot_bounds(self.camera.bounds(plot_size));
            add_lines(plot_ui, &self.graphs, &style);
        });
    }
}

fn plot_without_interaction() -> Plot {
    Plot::new("math_graph_image")
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .allow_boxed_zoom(false)
        .allow_double_click_reset(false)
        .show_x(false)
        .show_y(false)
}
