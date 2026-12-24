use std::thread;

use super::{
    area::Area,
    equation::{Equation, EquationKind},
    formula::Formulas,
    python::{self, CommandResult, Task},
    samples::{Graph, SamplingAnswer},
    GraphConfig,
};

pub enum Job {
    Evaluate(String),
    SampleGraph(SamplingRequest),
}

pub struct SamplingRequest {
    pub equation: Equation,
    pub area: Area,
    pub purpose: SamplingPurpose,
}

#[derive(Clone, Copy, PartialEq)]
pub enum SamplingPurpose {
    NewEquation,
    MovedView { home_area: Area },
}

pub enum MathResult {
    Value {
        expression: String,
        output: CommandResult,
        formulas: Option<Formulas>,
    },
    Graph(GraphResult),
}

pub struct GraphResult {
    pub equation: Equation,
    pub graphs: Vec<Graph>,
    pub sampled_area: Area,
    pub home_area: Area,
    pub error: Option<String>,
    pub purpose: SamplingPurpose,
    pub formulas: Option<Formulas>,
}

impl GraphResult {
    pub fn kinds(&self) -> Vec<EquationKind> {
        match self.equation.kind {
            EquationKind::List if !self.graphs.is_empty() => self.graphs.iter().map(|graph| graph.kind).collect(),
            kind => vec![kind],
        }
    }
}

impl Job {
    pub fn run(self, python_header: &str, config: &GraphConfig) -> MathResult {
        match self {
            Job::Evaluate(expression) => evaluate(&expression, python_header),
            Job::SampleGraph(request) => sample_graph(request, python_header, config),
        }
    }
}

fn evaluate(expression: &str, python_header: &str) -> MathResult {
    thread::scope(|scope| {
        let formulas = scope.spawn(|| Formulas::write(expression));
        let output = python::run_code(&format!("{python_header}\nprint({expression})"), &[]);
        MathResult::Value {
            output,
            expression: expression.to_string(),
            formulas: formulas.join().ok().flatten(),
        }
    })
}

fn sample_graph(request: SamplingRequest, python_header: &str, config: &GraphConfig) -> MathResult {
    let SamplingRequest { equation, area, purpose } = request;
    let answer = python::run_task(Task::SampleGraph {
        python_header,
        equation: &equation,
        area,
        samples: config.samples,
        grid_cells: config.grid_samples,
        only_digit_scripts: !crate::theme::has_superscript_letters(),
    });
    let (graphs, error) = match (answer, purpose) {
        (Ok(SamplingAnswer::Sampled { graphs, error }), _) => {
            (graphs.into_iter().map(Graph::from).collect::<Vec<_>>(), error)
        }
        (Ok(SamplingAnswer::NotEquations), _) => return evaluate(&equation.text, python_header),
        (Ok(SamplingAnswer::Failed { error }) | Err(error), SamplingPurpose::NewEquation) => {
            return MathResult::Value {
                expression: equation.text,
                output: CommandResult { stderr: error, ..Default::default() },
                formulas: None,
            };
        }
        (Ok(SamplingAnswer::Failed { error }) | Err(error), SamplingPurpose::MovedView { .. }) => {
            let last_line = error.lines().last().unwrap_or("Couldn't draw this area").to_string();
            (Vec::new(), Some(last_line))
        }
    };
    let (home_area, formulas) = match purpose {
        SamplingPurpose::NewEquation => (area.fitted_to_values(&graphs), Formulas::write(&equation.text)),
        SamplingPurpose::MovedView { home_area } => (home_area, None),
    };
    MathResult::Graph(GraphResult {
        equation,
        graphs,
        sampled_area: area,
        home_area,
        error,
        purpose,
        formulas,
    })
}
