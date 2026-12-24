use egui::{vec2, Color32, Id, Key, Rounding, Stroke, TextEdit};
use serde_json::{json, Value};

use crate::{
    plugins::menu::page::{Field, FieldKind},
    theme::{
        self,
        list::{RowUi, CONTROL_HEIGHT},
    },
};

const TEXT_FIELD_WIDTH: f32 = 280.0;

pub struct FieldResponse {
    pub was_text_field_clicked: bool,
}

pub fn show_field(row: &mut RowUi, field: &Field, answer: &mut Value, label_width: f32) -> FieldResponse {
    row.setting_label_with_width(&field.label, label_width);
    let mut was_text_field_clicked = false;
    match &field.kind {
        FieldKind::Select { options, multiple: false } => show_select(row, options, answer),
        FieldKind::Select { options, multiple: true } => show_multi_select(row, options, answer),
        FieldKind::Checkbox => {
            let mut is_checked = answer.as_bool().unwrap_or(false);
            if row.toggles(&mut [("", &mut is_checked)]) {
                *answer = is_checked.into();
            }
        }
        FieldKind::Input { placeholder, password, .. } => {
            let mut text = answer.as_str().unwrap_or_default().to_string();
            let id = Id::new(("menu_field", &field.name));
            was_text_field_clicked = show_text_field(row, id, &mut text, placeholder, *password).clicked_by_mouse;
            *answer = text.into();
        }
    }
    FieldResponse { was_text_field_clicked }
}

fn show_select(row: &mut RowUi, options: &[String], answer: &mut Value) {
    let names: Vec<&str> = options.iter().map(String::as_str).collect();
    let selected: Vec<bool> = options.iter().map(|option| answer.as_str() == Some(option)).collect();
    if let Some(clicked) = row.segmented(&names, &selected) {
        *answer = options[clicked].clone().into();
    }
}

fn show_multi_select(row: &mut RowUi, options: &[String], answer: &mut Value) {
    let chosen: Vec<String> = serde_json::from_value(answer.clone()).unwrap_or_default();
    let mut is_chosen: Vec<bool> = options.iter().map(|option| chosen.contains(option)).collect();
    let mut toggles: Vec<(&str, &mut bool)> = options.iter().map(String::as_str).zip(is_chosen.iter_mut()).collect();
    if row.toggles(&mut toggles) {
        let chosen: Vec<&String> = options.iter().zip(is_chosen).filter(|(_, is_chosen)| *is_chosen).map(|(option, _)| option).collect();
        *answer = json!(chosen);
    }
}

struct TextFieldResponse {
    clicked_by_mouse: bool,
}

/// Has the keyboard while its row is focused
fn show_text_field(row: &mut RowUi, id: Id, text: &mut String, placeholder: &str, password: bool) -> TextFieldResponse {
    let is_focused = row.focused && row.focused_col == row.col;
    row.col += 1;
    let ui = &mut *row.ui;
    let response = ui.add_sized(
        vec2(TEXT_FIELD_WIDTH.min(ui.available_width()), CONTROL_HEIGHT),
        TextEdit::singleline(text)
            .id(id)
            .hint_text(placeholder)
            .password(password)
            .vertical_align(egui::Align::Center),
    );
    let border_color = match is_focused {
        true => Color32::from_white_alpha(70),
        false => Color32::from_white_alpha(16),
    };
    ui.painter()
        .rect_stroke(response.rect, Rounding::same(6.0), Stroke::new(1.0_f32, border_color));
    // egui reports a click for Enter on a focused widget too
    let clicked_by_mouse = response.clicked() && ui.input(|i| i.pointer.any_click());
    if is_focused && !response.has_focus() && !ui.input(|i| i.key_pressed(Key::Enter)) {
        response.request_focus();
        ui.ctx().request_repaint();
    }
    if is_focused || clicked_by_mouse {
        theme::keep_focus(ui.ctx(), id);
    } else if response.has_focus() {
        response.surrender_focus();
        ui.ctx().request_repaint();
    }
    TextFieldResponse { clicked_by_mouse }
}
