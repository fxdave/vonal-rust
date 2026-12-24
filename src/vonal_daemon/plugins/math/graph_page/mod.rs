use egui::{
    plot::{Corner, Legend, Plot, PlotBounds},
    Color32, Ui,
};

use super::{
    area::Area,
    equation::EquationKind,
    formula_section::{show_formula_section, show_title_of_next_section},
    image::{ImageAction, ImageMode, ImageSettings},
    job::{GraphResult, SamplingPurpose, SamplingRequest},
    notice::Notice,
    plot_lines::{add_lines, LineStyle, COLORS_ON_DARK},
    view_limits::limit_bounds,
    GraphConfig,
};
use crate::{
    theme::list::{List, ListState},
    utils::screenshot::ImageTarget,
};

#[cfg(test)]
mod tests;

/// The same as the space on the left of the results
const RIGHT_PADDING: f32 = 15.0;
const MIN_PLOT_WIDTH: f32 = 50.0;

pub struct GraphPage {
    result: GraphResult,
    notice: Notice,
    /// Shown instead of the graph while it's open
    image_mode: Option<ImageMode>,
    should_reset_plot: bool,
    bounds_after_reset: Option<PlotBounds>,
    is_view_moved: bool,
    /// "Copy image" is made as tall, so the window keeps its size
    height: f32,
}

struct ShownPlot {
    bounds: PlotBounds,
    aspect: f32,
}

impl GraphPage {
    pub fn new(result: GraphResult) -> Self {
        Self {
            result,
            notice: Notice::default(),
            image_mode: None,
            should_reset_plot: true,
            bounds_after_reset: None,
            is_view_moved: false,
            height: 0.0,
        }
    }

    pub fn replace_samples(&mut self, resampled: GraphResult) {
        let formulas = self.result.formulas.take();
        self.result = GraphResult { formulas, ..resampled };
    }

    pub fn close_image_mode(&mut self) {
        self.image_mode = None;
    }

    /// Returns what has to be sampled, when the view has moved
    pub fn show(&mut self, ui: &mut Ui, config: &GraphConfig, image_settings: &mut ImageSettings) -> Option<SamplingRequest> {
        let top = ui.cursor().top();
        let visible_area = match self.image_mode.take() {
            Some(mode) => self.show_image_mode(ui, mode, config, image_settings),
            None => {
                let visible_area = self.show_graph(ui, config, image_settings);
                self.height = ui.cursor().top() - top;
                visible_area
            }
        };
        self.sampling_request_for(visible_area?)
    }

    fn show_graph(&mut self, ui: &mut Ui, config: &GraphConfig, image_settings: &ImageSettings) -> Option<Area> {
        let (mut is_copy_image_activated, mut is_reset_activated) = (false, false);
        let mut plot = None;
        ui.add(
            List::new()
                .with_initally_selected_row(-1)
                .with_builder(|list| {
                    let result = &self.result;
                    show_formula_section(list, result.formulas.as_ref(), &result.equation.text, &mut self.notice);
                    show_title_of_next_section(list, "Graph");
                    list.passive_row(|ui| plot = Some(self.show_plot(ui, config)));
                    list.row(|row| {
                        is_copy_image_activated = row.accent_action("Copy image…").activated;
                        if self.is_view_moved {
                            is_reset_activated = row.secondary_action("Reset view").activated;
                        }
                    });
                }),
        );
        let plot = plot?;
        if is_copy_image_activated {
            self.open_image_mode(ui, &plot, *image_settings);
        }
        if is_reset_activated {
            self.should_reset_plot = true;
            ui.ctx().request_repaint();
        }
        self.notice.show(ui);
        let is_dragged = ui.input(|i| i.pointer.any_down());
        (!is_dragged).then(|| Area::of_bounds(&plot.bounds))
    }

    fn show_plot(&mut self, ui: &mut Ui, config: &GraphConfig) -> ShownPlot {
        let GraphResult { graphs, home_area, error, .. } = &self.result;
        let has_legend = graphs.len() > 1;
        let mut plot = Plot::new("math_graph")
            .height(config.height)
            .width((ui.available_width() - RIGHT_PADDING).max(MIN_PLOT_WIDTH))
            .include_x(home_area.x[0])
            .include_x(home_area.x[1])
            .include_y(home_area.y[0])
            .include_y(home_area.y[1]);
        if needs_round_circles(&self.result.kinds()) {
            plot = plot.data_aspect(1.0);
        }
        if has_legend {
            plot = plot.legend(Legend::default().position(Corner::LeftTop));
        }
        if std::mem::take(&mut self.should_reset_plot) {
            plot = plot.reset();
            self.bounds_after_reset = None;
        }
        let response = plot.show(ui, |plot_ui| {
            let bounds = plot_ui.plot_bounds();
            if let Some(limited) = limit_bounds(&bounds).filter(|limited| *limited != bounds) {
                plot_ui.set_plot_bounds(limited);
            }
            let style = LineStyle {
                colors: &COLORS_ON_DARK,
                width: 2.0,
                is_in_legend: has_legend,
            };
            add_lines(plot_ui, graphs, &style);
        });
        if let Some(error) = error {
            ui.colored_label(Color32::from_white_alpha(64), error);
        }
        let bounds = *response.transform.bounds();
        self.is_view_moved = are_bounds_different(self.bounds_after_reset.get_or_insert(bounds), &bounds);
        let size = response.response.rect.size();
        ShownPlot {
            bounds,
            aspect: size.x / size.y.max(1.0),
        }
    }

    fn open_image_mode(&mut self, ui: &Ui, plot: &ShownPlot, settings: ImageSettings) {
        let GraphResult { equation, graphs, sampled_area, formulas, .. } = &self.result;
        let title = formulas.as_ref().map_or(equation.text.as_str(), |formulas| formulas.displayable());
        self.image_mode = Some(ImageMode::new(
            graphs.clone(),
            *sampled_area,
            Area::of_bounds(&plot.bounds),
            plot.aspect,
            title.to_string(),
            settings,
        ));
        unselect_rows(ui);
    }

    fn show_image_mode(
        &mut self,
        ui: &mut Ui,
        mut mode: ImageMode,
        config: &GraphConfig,
        settings: &mut ImageSettings,
    ) -> Option<Area> {
        if self.result.error.is_none() {
            mode.set_graphs(&self.result.graphs, self.result.sampled_area);
        }
        let top = ui.cursor().top();
        let action = mode.show(ui, config.height);
        *settings = mode.settings;
        let visible_area = (!mode.is_dragged).then(|| mode.visible_area());
        match action {
            Some(ImageAction::Back) => {
                unselect_rows(ui);
                ui.ctx().request_repaint();
            }
            Some(ImageAction::Copy) => {
                let size @ [width, height] = mode.settings.size_in_pixels();
                mode.request_image(ui, ImageTarget::Clipboard, size);
                self.notice.set(format!("Image copied ({width}×{height})"));
                self.image_mode = Some(mode);
            }
            None => self.image_mode = Some(mode),
        }
        self.notice.show(ui);
        let used_height = ui.cursor().top() - top;
        ui.add_space((self.height - used_height).max(0.0));
        visible_area
    }

    fn sampling_request_for(&self, visible_area: Area) -> Option<SamplingRequest> {
        let GraphResult { equation, sampled_area, home_area, .. } = &self.result;
        let is_needed =
            visible_area.is_finite() && sampled_area.needs_resampling_for(&visible_area, &self.result.kinds());
        is_needed.then(|| SamplingRequest {
            equation: equation.clone(),
            area: visible_area,
            purpose: SamplingPurpose::MovedView { home_area: *home_area },
        })
    }
}

fn unselect_rows(ui: &Ui) {
    ListState::reset(ui.ctx(), -1);
}

/// Functions, like `y == 3**x`, would be flattened by equal scales
fn needs_round_circles(kinds: &[EquationKind]) -> bool {
    kinds.contains(&EquationKind::Implicit)
}

fn are_bounds_different(a: &PlotBounds, b: &PlotBounds) -> bool {
    let tolerance = [a.width().abs() * 1e-3, a.height().abs() * 1e-3];
    (0..2).any(|axis| {
        (a.min()[axis] - b.min()[axis]).abs() > tolerance[axis]
            || (a.max()[axis] - b.max()[axis]).abs() > tolerance[axis]
    })
}
