use egui::{Color32, RichText, Ui};

use super::{
    formula::Formulas,
    formula_section::{show_formula_section, show_title_of_next_section, FORMULA_TEXT_SIZE},
    notice::Notice,
    python::CommandResult,
};
use crate::theme::list::List;

pub struct ValuePage {
    expression: String,
    output: CommandResult,
    formulas: Option<Formulas>,
    notice: Notice,
}

impl ValuePage {
    pub fn new(expression: String, output: CommandResult, formulas: Option<Formulas>) -> Self {
        let tells_more_than_value =
            |formulas: &Formulas| formulas.is_all_math && formulas.displayable().trim() != output.stdout.trim();
        Self {
            expression: expression.trim().to_string(),
            formulas: formulas.filter(tells_more_than_value),
            output,
            notice: Notice::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let Self { expression, output, formulas, notice } = self;
        ui.add(
            List::new()
                .with_initally_selected_row(-1)
                .with_builder(|list| {
                    if formulas.is_some() {
                        show_formula_section(list, formulas.as_ref(), expression, notice);
                        show_title_of_next_section(list, "Result");
                    }
                    list.passive_row(|ui| show_output(ui, output, formulas.is_some()));
                    list.row(|row| {
                        if row.secondary_action("Copy").activated {
                            notice.copy_and_notify("Result", &output.stdout);
                        }
                    });
                }),
        );
        notice.show(ui);
    }
}

fn show_output(ui: &mut Ui, output: &CommandResult, is_next_to_formula: bool) {
    if !output.stdout.is_empty() {
        let mut value = RichText::new(shorten(&output.stdout)).color(Color32::WHITE);
        if is_next_to_formula {
            value = value.size(FORMULA_TEXT_SIZE);
        }
        ui.label(value);
    }
    if !output.stderr.is_empty() {
        ui.colored_label(Color32::from_white_alpha(64), shorten(&output.stderr));
    }
}

/// A long result would make the window huge
fn shorten(text: &str) -> String {
    const MAX_CHARS: usize = 1000;
    const MAX_LINES: usize = 20;
    let mut short: String = text.lines().take(MAX_LINES).collect::<Vec<_>>().join("\n");
    if let Some((end, _)) = short.char_indices().nth(MAX_CHARS) {
        short.truncate(end);
    }
    if short.len() < text.trim_end().len() {
        short.push_str(" …");
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorten_keeps_short_results() {
        assert_eq!(shorten("42"), "42");
        assert_eq!(shorten("a\nb\n"), "a\nb");
    }

    #[test]
    fn shorten_cuts_long_results() {
        let long = "x".repeat(100_000);
        let short = shorten(&long);
        assert!(short.chars().count() < 1010 && short.ends_with('…'));
        let many_lines = "line\n".repeat(1000);
        assert_eq!(shorten(&many_lines).lines().count(), 20);
    }
}
