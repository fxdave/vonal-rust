use egui::{Color32, Id, Label, RichText, TextStyle};

use super::{formula::Formulas, notice::Notice};
use crate::theme::list::{section_title, ListUi, RowUi};

pub const FORMULA_TEXT_SIZE: f32 = 22.0;
const SPACE_BETWEEN_SECTIONS: f32 = 14.0;
const MAX_SHOWN_CHARS: usize = 120;
/// The monospace font looks bigger than the others at the same size
const MONOSPACE_SCALE: f32 = 0.82;

struct CopyFormat<'a> {
    name: &'static str,
    text: &'a str,
    is_code: bool,
}

pub fn show_formula_section(list: &mut ListUi, formulas: Option<&Formulas>, python: &str, notice: &mut Notice) {
    let mut formats = Vec::new();
    if let Some(formulas) = formulas {
        formats.push(CopyFormat { name: "Unicode", text: &formulas.unicode, is_code: false });
        formats.push(CopyFormat { name: "LaTeX", text: &formulas.latex, is_code: true });
    }
    formats.push(CopyFormat { name: "Python", text: python, is_code: true });

    list.passive_row(|ui| section_title(ui, "Formula"));
    list.passive_row(|ui| {
        let formula = formulas.map_or(python, Formulas::displayable);
        ui.label(
            RichText::new(shorten_to_one_line(formula))
                .size(FORMULA_TEXT_SIZE)
                .color(Color32::from_gray(235)),
        );
        ui.add_space(4.0);
    });
    list.row(|row| show_copy_buttons(row, &formats, notice));
}

pub fn show_title_of_next_section(list: &mut ListUi, title: &str) {
    list.passive_row(|ui| {
        ui.add_space(SPACE_BETWEEN_SECTIONS);
        section_title(ui, title);
    });
}

/// The buttons, and a preview of what the last pointed one copies
fn show_copy_buttons(row: &mut RowUi, formats: &[CopyFormat], notice: &mut Notice) {
    let previewed_id = Id::new("math_previewed_copy_format");
    let ctx = row.ui.ctx().clone();
    let mut previewed: usize = ctx.data(|data| data.get_temp(previewed_id)).unwrap_or(0);
    previewed = previewed.min(formats.len() - 1);

    row.setting_label("Copy as");
    for (index, format) in formats.iter().enumerate() {
        let action = row.choice(format.name, index == previewed);
        if action.activated {
            notice.copy_and_notify(format.name, format.text);
        }
        if action.pointed {
            previewed = index;
        }
    }
    row.ui.add_space(6.0);
    show_preview(row, &formats[previewed]);
    ctx.data_mut(|data| data.insert_temp(previewed_id, previewed));
}

fn show_preview(row: &mut RowUi, format: &CopyFormat) {
    let mut preview = RichText::new(shorten_to_one_line(format.text)).color(Color32::from_gray(200));
    if format.is_code {
        let body_size = TextStyle::Body.resolve(row.ui.style()).size;
        preview = preview.monospace().size(body_size * MONOSPACE_SCALE);
    }
    row.ui.add(Label::new(preview).wrap(false));
}

fn shorten_to_one_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.char_indices().nth(MAX_SHOWN_CHARS) {
        Some((end, _)) => format!("{} …", &line[..end]),
        None if text.lines().count() > 1 => format!("{line} …"),
        None => line.to_string(),
    }
}
