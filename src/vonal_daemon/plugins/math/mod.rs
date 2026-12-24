use std::thread;

use egui::Ui;
use poll_promise::Promise;

use super::{Plugin, PluginContext};
use crate::config::{ConfigBuilder, ConfigError};
use area::Area;
use equation::{Equation, EquationKind};
use graph_page::GraphPage;
use image::ImageSettings;
use job::{Job, MathResult, SamplingPurpose, SamplingRequest};
use value_page::ValuePage;

mod area;
mod equation;
mod formula;
mod formula_section;
mod graph_page;
mod image;
mod job;
mod marching_squares;
mod notice;
mod plot_lines;
mod python;
mod samples;
mod value_page;
mod view_limits;

#[derive(Default)]
pub struct Math {
    config_prefix: String,
    config_python_header: String,
    config_graph: GraphConfig,
    previous_query: Option<String>,
    running_job: Option<Promise<MathResult>>,
    page: Option<Page>,
    last_image_settings: ImageSettings,
}

enum Page {
    Value(ValuePage),
    Graph(GraphPage),
}

#[derive(Default, Clone)]
struct GraphConfig {
    x_range: [f64; 2],
    y_range: [f64; 2],
    samples: usize,
    grid_samples: usize,
    height: f32,
}

impl Math {
    pub fn new() -> Self {
        Self::default()
    }

    fn start_job(&mut self, egui_ctx: &egui::Context, job: Job) {
        let (sender, promise) = Promise::new();
        let egui_ctx = egui_ctx.clone();
        let python_header = self.config_python_header.clone();
        let config = self.config_graph.clone();
        thread::spawn(move || {
            sender.send(job.run(&python_header, &config));
            egui_ctx.request_repaint();
        });
        self.running_job = Some(promise);
    }

    fn job_for(&self, expression: &str, width: f32) -> Job {
        match Equation::parse(expression) {
            Some(equation) => Job::SampleGraph(SamplingRequest {
                area: self.first_area(&equation, width),
                equation,
                purpose: SamplingPurpose::NewEquation,
            }),
            None => Job::Evaluate(expression.to_string()),
        }
    }

    fn first_area(&self, equation: &Equation, width: f32) -> Area {
        let configured = Area {
            x: self.config_graph.x_range,
            y: self.config_graph.y_range,
        };
        match equation.kind {
            EquationKind::Implicit => configured.widened_to_aspect((width / self.config_graph.height.max(1.0)) as f64),
            _ => configured,
        }
    }

    fn take_finished_result(&mut self) -> Option<MathResult> {
        match self.running_job.take()?.try_take() {
            Ok(result) => Some(result),
            Err(unfinished) => {
                self.running_job = Some(unfinished);
                None
            }
        }
    }

    fn show_result(&mut self, result: MathResult) {
        match (result, &mut self.page) {
            (MathResult::Value { expression, output, formulas }, _) => {
                self.page = Some(Page::Value(ValuePage::new(expression, output, formulas)));
            }
            (MathResult::Graph(result), Some(Page::Graph(page))) if result.purpose != SamplingPurpose::NewEquation => {
                page.replace_samples(result);
            }
            (MathResult::Graph(result), _) => self.page = Some(Page::Graph(GraphPage::new(result))),
        }
    }
}

impl Plugin for Math {
    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext) {
        if !ctx.query.starts_with(&self.config_prefix) {
            return;
        }

        if self.previous_query.as_ref() != Some(ctx.query) {
            let expression = ctx.query.trim_start_matches(&self.config_prefix);
            let job = self.job_for(expression, ui.available_width());
            self.start_job(ui.ctx(), job);
            self.previous_query = Some(ctx.query.clone());
            if let Some(Page::Graph(page)) = &mut self.page {
                page.close_image_mode();
            }
        }

        if let Some(result) = self.take_finished_result() {
            self.show_result(result);
        }

        let sampling_request = match &mut self.page {
            Some(Page::Graph(page)) => page.show(ui, &self.config_graph, &mut self.last_image_settings),
            Some(Page::Value(page)) => {
                page.show(ui);
                None
            }
            None => None,
        };
        if let Some(request) = sampling_request.filter(|_| self.running_job.is_none()) {
            self.start_job(ui.ctx(), Job::SampleGraph(request));
        }

        ctx.break_flow();
    }

    fn before_search(&mut self, ctx: &mut PluginContext) {
        if ctx.query.starts_with('=') {
            ctx.break_flow();
        }
    }

    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        builder.group("math_plugin", |builder| {
            self.config_prefix = builder.get_or_create("prefix", "=".to_string())?;
            self.config_python_header =
                builder.get_or_create("python_header", "from math import *".to_string())?;
            let x_min = builder.get_or_create("graph_x_min", -10.0)?;
            let x_max = builder.get_or_create("graph_x_max", 10.0)?;
            let y_min = builder.get_or_create("graph_y_min", -10.0)?;
            let y_max = builder.get_or_create("graph_y_max", 10.0)?;
            self.config_graph = GraphConfig {
                x_range: [x_min, x_max],
                y_range: [y_min, y_max],
                samples: builder.get_or_create("graph_samples", 500usize)?.max(2),
                grid_samples: builder.get_or_create("graph_grid_samples", 200usize)?.max(2),
                height: builder.get_or_create("graph_height", 300.0)?,
            };
            Ok(())
        })?;
        self.run_query_again_with_new_config();

        Ok(builder)
    }
}

impl Math {
    fn run_query_again_with_new_config(&mut self) {
        self.previous_query = None;
    }
}
