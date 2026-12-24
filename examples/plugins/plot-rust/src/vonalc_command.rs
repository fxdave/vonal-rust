use crate::{
    expr::{self, Expr},
    vonal::plugin::{
        client::{self, Output},
        host, query,
    },
    Plot,
};

const USAGE: &str = "Usage: vonalc plot FORMULA [X ...]
Prints the value of FORMULA at each X, one per line. With - as X, the x
values are read from stdin, one per line.
Without X, it shows the plot, and prints the point the user clicks: x and y.
Exit status: 0 done, 1 cancelled (the window was hidden), 2 error.
";
pub const EXIT_CANCELLED: u8 = 1;
const EXIT_ERROR: u8 = 2;

pub fn reply(exit_code: u8, stdout: &str, stderr: &str) {
    client::reply(&Output {
        stdout: stdout.into(),
        stderr: stderr.into(),
        exit_code,
    });
}

fn values_in_lines(expr: &Expr, args: &[String], stdin: Option<&str>) -> Result<String, String> {
    let mut out = String::new();
    for arg in args {
        let xs: Vec<&str> = match arg.as_str() {
            "-" => stdin.unwrap_or_default().lines().filter(|l| !l.trim().is_empty()).collect(),
            arg => vec![arg],
        };
        for x in xs {
            let x: f64 = x.trim().parse().map_err(|_| format!("\"{x}\" isn't a number"))?;
            out.push_str(&format!("{}\n", expr.eval(x)));
        }
    }
    Ok(out)
}

impl Plot {
    pub fn run_command(&mut self, args: Vec<String>, stdin: Option<String>) {
        let Some((formula, xs)) = args.split_first() else {
            return reply(EXIT_ERROR, "", USAGE);
        };
        if formula == "--help" || formula == "-h" {
            return reply(0, USAGE, "");
        }
        let expr = match expr::parse(formula) {
            Ok(expr) => expr,
            Err(error) => return reply(EXIT_ERROR, "", &format!("vonalc plot: {error}\n")),
        };
        if xs.iter().any(|x| x == "-") && stdin.is_none() {
            // vonal calls `run` again with it
            return client::ask_for_stdin();
        }
        if !xs.is_empty() {
            return match values_in_lines(&expr, xs, stdin.as_deref()) {
                Ok(values) => reply(0, &values, ""),
                Err(error) => reply(EXIT_ERROR, "", &format!("vonalc plot: {error}\n")),
            };
        }
        self.let_user_pick_a_point(formula);
    }

    fn let_user_pick_a_point(&mut self, formula: &str) {
        query::set(&format!("{}{formula}", self.prefix));
        query::move_cursor_to_end();
        host::show_window();
        self.is_picking_for_command = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_of_arguments_and_stdin() {
        let expr = expr::parse("x^2").unwrap();
        let args = ["2".to_string(), "-".to_string()];
        assert_eq!(values_in_lines(&expr, &args, Some("3\n\n0.5\n")).unwrap(), "4\n9\n0.25\n");
        assert!(values_in_lines(&expr, &["a".to_string()], None).unwrap_err().contains("\"a\""));
    }
}
