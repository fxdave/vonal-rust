//! Python samples equations and writes formulas. A task and its answer are
//! JSON, on stdin and stdout.

use std::{
    io::Write,
    process::{Command, Stdio},
};

use serde::{de::DeserializeOwned, Serialize};

use super::{area::Area, equation::Equation};

const LOADER: &str = include_str!("loader.py");
/// In the order they import each other
const MODULES: [(&str, &str); 3] = [
    ("formula", include_str!("formula.py")),
    ("graph", include_str!("graph.py")),
    ("tasks", include_str!("tasks.py")),
];

#[derive(Serialize)]
#[serde(tag = "task", rename_all = "snake_case")]
pub enum Task<'a> {
    WriteFormula {
        expression: &'a str,
    },
    SampleGraph {
        python_header: &'a str,
        equation: &'a Equation,
        area: Area,
        samples: usize,
        grid_cells: usize,
        only_digit_scripts: bool,
    },
}

#[derive(Serialize)]
struct Call<'a> {
    modules: &'a [(&'a str, &'a str)],
    task: Task<'a>,
}

#[derive(Clone, Default)]
pub struct CommandResult {
    pub stdout: String,
    pub stderr: String,
}

/// The error is what python wrote to stderr
pub fn run_task<Answer: DeserializeOwned>(task: Task) -> Result<Answer, String> {
    let call = Call { modules: &MODULES, task };
    let call = serde_json::to_vec(&call).map_err(|error| error.to_string())?;
    let output = run_code(LOADER, &call);
    serde_json::from_str(&output.stdout).map_err(|error| match output.stderr.is_empty() {
        true => error.to_string(),
        false => output.stderr,
    })
}

pub fn run_code(code: &str, stdin: &[u8]) -> CommandResult {
    let output = Command::new("python")
        .args(["-c", code])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut python| {
            if let Some(mut pipe) = python.stdin.take() {
                // fails when python has stopped, then its stderr tells why
                let _ = pipe.write_all(stdin);
            }
            python.wait_with_output()
        });
    match output {
        Ok(output) => CommandResult {
            stdout: String::from_utf8_lossy(&output.stdout).into(),
            stderr: String::from_utf8_lossy(&output.stderr).into(),
        },
        Err(error) => CommandResult {
            stderr: format!("couldn't run python: {error}"),
            ..Default::default()
        },
    }
}
