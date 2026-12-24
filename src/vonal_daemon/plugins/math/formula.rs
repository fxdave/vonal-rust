use serde::Deserialize;

use super::python::{self, Task};

#[derive(Clone, Debug, Deserialize)]
pub struct Formulas {
    pub latex: String,
    pub unicode: String,
    /// Has `x^i` instead of `xⁱ`
    unicode_with_digit_scripts: String,
    /// False when some of it is left as code
    pub is_all_math: bool,
}

impl Formulas {
    pub fn write(expression: &str) -> Option<Self> {
        python::run_task(Task::WriteFormula { expression }).ok().flatten()
    }

    pub fn displayable(&self) -> &str {
        if crate::theme::has_superscript_letters() {
            &self.unicode
        } else {
            &self.unicode_with_digit_scripts
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_after_a_letter_is_spaced() {
        if std::process::Command::new("python").arg("--version").output().is_err() {
            eprintln!("skipped: no python");
            return;
        }
        let unicode = |expression| Formulas::write(expression).unwrap().unicode;
        // "isin(x)" would read like one function
        assert_eq!(unicode("i * sin(x)"), "i sin(x)");
        assert_eq!(unicode("x**2 * sin(x)"), "x² sin(x)");
        assert_eq!(unicode("2 * sin(x)"), "2sin(x)");
        assert_eq!(unicode("x * y"), "xy");
    }
}
