use egui::{vec2, Color32, Event, Key, Ui};
use serde_json::{Map, Value};

use super::{
    active_menu::ActiveMenu,
    page::{Button, Component, Field, FieldKind, Row},
};
use crate::theme::list::{icon, section_title, show_picture, Emphasis, List, ListState, ListUi, RowUi, ICON_SIZE, LABEL_WIDTH};

mod fields;

const MAX_PICTURE_HEIGHT: f32 = 160.0;
const SPACE_ABOVE_HEADING: f32 = 8.0;
const LABEL_PADDING: f32 = 16.0;
const ERROR_COLOR: Color32 = Color32::from_rgb(255, 120, 120);

#[derive(Debug, PartialEq)]
pub enum Action {
    Pick(String),
    Toggle(String),
    PickChecked,
}

pub fn show(ui: &mut Ui, menu: &mut ActiveMenu, query: &str, list_length: usize) -> Option<Action> {
    let list_state_before = ListState::load(ui.ctx());
    let mut frame = MenuFrame::new(ui, menu, query);
    ui.add(List::new().with_limit(list_length).with_builder(|list| frame.show_list(list)));

    let MenuFrame { action, field_answers, focus, focusable_count, .. } = frame;
    let focused_row = list_state_before.map(|state| state.row);
    update_focus(ui, menu, focus, focused_row, focusable_count);
    if field_answers != menu.field_answers {
        menu.answer_error = None;
        menu.field_answers = field_answers;
    }
    action
}

struct MenuFrame<'a> {
    menu: &'a ActiveMenu,
    query: &'a str,
    shown_components: Vec<&'a Component>,
    buttons_pressed_by_key: Vec<&'a Button>,
    focusable_count: i32,
    has_shown_rows: bool,
    has_icons: bool,
    label_width: f32,
    action: Option<Action>,
    field_answers: Map<String, Value>,
    focus: FocusChanges,
}

#[derive(Default)]
struct FocusChanges {
    focused_key: Option<String>,
    row_to_restore: Option<i32>,
    clicked_text_field_row: Option<i32>,
    text_field_rows: Vec<i32>,
}

impl<'a> MenuFrame<'a> {
    fn new(ui: &Ui, menu: &'a ActiveMenu, query: &'a str) -> Self {
        let filters_rows = !menu.request.runs_command_for_each_query() && !menu.has_text_fields();
        let shown_components = filter_components(&menu.components, if filters_rows { query } else { "" });
        let buttons_pressed_by_key = menu.buttons_pressed_by_key(ui.ctx());
        let has_icons = menu
            .components
            .iter()
            .any(|c| matches!(c, Component::Row(row) if row.icon_name_or_path.is_some()));
        Self {
            menu,
            query,
            focusable_count: shown_components.iter().filter(|component| is_focusable(component)).count() as i32,
            has_shown_rows: shown_components.iter().any(|component| matches!(component, Component::Row(_))),
            has_icons,
            label_width: widest_label(ui, &menu.components),
            action: action_of_global_shortcuts(ui, menu, &buttons_pressed_by_key),
            field_answers: menu.field_answers.clone(),
            focus: FocusChanges::default(),
            shown_components,
            buttons_pressed_by_key,
        }
    }

    fn show_list(&mut self, list: &mut ListUi) {
        if let Some(error) = &self.menu.answer_error {
            list.passive_row(|ui| {
                ui.colored_label(ERROR_COLOR, error);
            });
        }
        for (index, component) in std::mem::take(&mut self.shown_components).into_iter().enumerate() {
            if is_focusable(component) {
                self.show_focusable(list, component);
            } else {
                let row_it_scrolls_with = list.next_row().min(self.focusable_count - 1).max(0);
                if list.is_row_visible(row_it_scrolls_with) {
                    list.passive_row(|ui| show_passive(ui, component, self.has_icons, index == 0));
                }
            }
        }
        if self.menu.request.accepts_typed_text && (!self.query.is_empty() || !self.has_shown_rows) {
            self.show_typed_text_row(list);
        } else if self.menu.request.multi {
            self.show_done_row(list);
        }
        self.show_note_when_empty(list);
    }

    fn show_focusable(&mut self, list: &mut ListUi, component: &Component) {
        let row_index = list.next_row();
        let key = focus_key(component);
        if self.menu.should_restore_focus && self.menu.focused_key.as_ref() == Some(&key) {
            self.focus.row_to_restore = Some(row_index);
        }
        list.row(|row| {
            if row.focused {
                self.focus.focused_key = Some(key);
            }
            match component {
                Component::Row(item) => self.show_item(row, item),
                Component::ButtonsInOneRow(buttons) => self.show_buttons(row, buttons),
                Component::Field(field) => {
                    let answer = self.field_answers.entry(&field.name).or_insert(Value::Null);
                    if fields::show_field(row, field, answer, self.label_width).was_text_field_clicked {
                        self.focus.clicked_text_field_row = Some(row_index);
                    }
                    if is_text_field(field) {
                        self.focus.text_field_rows.push(row_index);
                    }
                }
                _ => {}
            }
        });
    }

    fn show_item(&mut self, row: &mut RowUi, item: &Row) {
        if self.has_icons {
            row.icon(item.icon_name_or_path.as_deref());
        }
        if self.menu.request.multi {
            let is_checked = self.menu.checked_values.contains(&item.value);
            if row.check_action(&item.label, is_checked, emphasis(item)).activated {
                self.action = Some(Action::Toggle(item.value.clone()));
            }
        } else if row.item_action(&item.label, emphasis(item)).activated {
            self.action = Some(Action::Pick(item.value.clone()));
        }
        if !item.description.is_empty() {
            row.hint(&item.description);
        }
        for button in &item.buttons {
            let is_pressed_by_key = row.focused && self.buttons_pressed_by_key.contains(&button);
            if row.secondary_action(&button_text(button, row.focused)).activated || is_pressed_by_key {
                self.action = Some(Action::Pick(button.value.clone()));
            }
        }
    }

    fn show_buttons(&mut self, row: &mut RowUi, buttons: &[Button]) {
        for (index, button) in buttons.iter().enumerate() {
            let text = button_text(button, row.focused);
            let response = match index {
                0 => row.filled_action(&text),
                _ => row.secondary_action(&text),
            };
            if response.activated {
                self.action = Some(Action::Pick(button.value.clone()));
            }
        }
    }

    fn show_typed_text_row(&mut self, list: &mut ListUi) {
        let query = self.query;
        let is_label_of_row = |c: &Component| matches!(c, Component::Row(row) if row.label == query);
        if self.menu.components.iter().any(is_label_of_row) {
            return;
        }
        list.row(|row| {
            let text = match self.menu.request.password || query.is_empty() {
                true => "Submit (Enter)".to_string(),
                false => format!("Use \"{query}\""),
            };
            if row.secondary_action(&text).activated {
                self.action = Some(Action::Pick(query.to_string()));
            }
        });
    }

    fn show_done_row(&mut self, list: &mut ListUi) {
        list.row(|row| {
            let text = format!("Done, {} picked (Ctrl+Enter)", self.menu.checked_values.len());
            if row.secondary_action(&text).activated {
                self.action = Some(Action::PickChecked);
            }
        });
    }

    fn show_note_when_empty(&self, list: &mut ListUi) {
        let request = &self.menu.request;
        if self.has_shown_rows || request.template.is_some() {
            return;
        }
        let note = match self.menu.data.loading {
            true => "Loading…",
            false if request.accepts_typed_text || self.menu.has_text_fields() => return,
            false => "No match",
        };
        list.passive_row(|ui| {
            ui.colored_label(Color32::from_gray(140), note);
        });
    }
}

fn action_of_global_shortcuts(ui: &Ui, menu: &ActiveMenu, buttons_pressed_by_key: &[&Button]) -> Option<Action> {
    let is_standalone = |button: &Button| {
        let mut components = menu.components.iter();
        components.any(|c| matches!(c, Component::ButtonsInOneRow(buttons) if buttons.contains(button)))
    };
    if let Some(button) = buttons_pressed_by_key.iter().rfind(|button| is_standalone(button)) {
        return Some(Action::Pick(button.value.clone()));
    }
    let is_ctrl_enter = |event: &Event| matches!(event, Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.command);
    let is_ctrl_enter_pressed = ui.input(|i| i.events.iter().any(is_ctrl_enter));
    (menu.request.multi && is_ctrl_enter_pressed).then_some(Action::PickChecked)
}

fn update_focus(ui: &Ui, menu: &mut ActiveMenu, changes: FocusChanges, focused_row: Option<i32>, focusable_count: i32) {
    let FocusChanges { mut focused_key, row_to_restore, clicked_text_field_row, text_field_rows } = changes;
    let is_enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
    let submitted_text_field_row = focused_row.filter(|row| is_enter_pressed && text_field_rows.contains(row));
    if let Some(row) = clicked_text_field_row {
        ListState::reset(ui.ctx(), row);
    } else if let Some(row) = submitted_text_field_row {
        ListState::reset(ui.ctx(), row + 1);
        ui.ctx().request_repaint();
    } else {
        let should_restore = std::mem::take(&mut menu.should_restore_focus);
        let is_nothing_focused = focused_row.is_none_or(|row| row < 0);
        let next_row = row_to_restore
            .filter(|_| should_restore)
            .or((is_nothing_focused && focusable_count > 0).then_some(0));
        if let Some(next_row) = next_row.filter(|row| Some(*row) != focused_row) {
            ListState::reset(ui.ctx(), next_row);
            ui.ctx().request_repaint();
            focused_key = None;
        }
    }
    if focused_key.is_some() {
        menu.is_focus_untouched &= focused_row == Some(0);
        menu.focused_key = focused_key;
    }
}

/// Keeps the headings of the matching rows, and everything that isn't a row
fn filter_components<'a>(components: &'a [Component], query: &str) -> Vec<&'a Component> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return components.iter().collect();
    }
    let mut shown = Vec::new();
    let mut heading_of_next_match = None;
    for component in components {
        match component {
            Component::Heading(_) => heading_of_next_match = Some(component),
            Component::Row(row) => {
                let text = format!("{} {}", row.label, row.description).to_lowercase();
                if words.iter().all(|word| text.contains(word)) {
                    shown.extend(heading_of_next_match.take());
                    shown.push(component);
                }
            }
            _ => shown.push(component),
        }
    }
    shown
}

fn is_focusable(component: &Component) -> bool {
    match component {
        Component::Row(row) => !row.disabled,
        Component::ButtonsInOneRow(_) | Component::Field(_) => true,
        _ => false,
    }
}

fn is_text_field(field: &Field) -> bool {
    matches!(field.kind, FieldKind::Input { .. })
}

/// Finds the focused row again after the rows change
fn focus_key(component: &Component) -> String {
    match component {
        Component::Row(row) => row.value.clone(),
        Component::ButtonsInOneRow(buttons) => format!("\0buttons {}", buttons[0].value),
        Component::Field(field) => format!("\0field {}", field.name),
        _ => String::new(),
    }
}

fn emphasis(row: &Row) -> Emphasis {
    match (row.urgent, row.active) {
        (true, _) => Emphasis::Urgent,
        (false, true) => Emphasis::Active,
        _ => Emphasis::Normal,
    }
}

fn button_text(button: &Button, is_row_focused: bool) -> String {
    match (is_row_focused, button.key) {
        (true, Some(key)) => format!("{} ({key})", button.label),
        _ => button.label.clone(),
    }
}

fn widest_label(ui: &Ui, components: &[Component]) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.fonts(|fonts| {
        components
            .iter()
            .filter_map(|component| match component {
                Component::Field(field) => {
                    let text = fonts.layout_no_wrap(field.label.clone(), font.clone(), Color32::WHITE);
                    Some(text.size().x + LABEL_PADDING)
                }
                _ => None,
            })
            .fold(LABEL_WIDTH, f32::max)
    })
}

fn show_passive(ui: &mut Ui, component: &Component, has_icons: bool, is_first: bool) {
    match component {
        Component::Heading(text) => {
            if !is_first {
                ui.add_space(SPACE_ABOVE_HEADING);
            }
            section_title(ui, text);
        }
        Component::Text(text) => {
            ui.colored_label(Color32::from_gray(160), text);
        }
        Component::Error(text) => {
            ui.colored_label(ERROR_COLOR, text);
        }
        Component::Image(source) => {
            let max_size = vec2(ui.available_width(), MAX_PICTURE_HEIGHT);
            if !show_picture(ui, source, max_size) {
                ui.colored_label(Color32::from_gray(120), format!("No picture at {source}"));
            }
        }
        Component::Row(row) => {
            ui.horizontal(|ui| {
                if has_icons {
                    icon(ui, row.icon_name_or_path.as_deref(), ICON_SIZE);
                }
                ui.colored_label(Color32::from_gray(130), &row.label);
                if !row.description.is_empty() {
                    ui.colored_label(Color32::from_gray(100), &row.description);
                }
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{super::active_menu::tests::menu, *};

    #[test]
    fn filters_rows_and_keeps_their_headings() {
        let template = "<Heading>Fruit</Heading><Row description=\"red and sweet\">apple</Row><Row>pear</Row>\
                        <Heading>Tools</Heading><Row>hammer</Row><Text>note</Text>";
        let (menu, _client) = menu(&["--template", template, "x"]);
        let all: Vec<&Component> = menu.components.iter().collect();
        let shown = |query: &str| filter_components(&menu.components, query);
        assert_eq!(shown(""), all);
        assert_eq!(shown("SWEET"), [all[0], all[1], all[5]]);
        assert_eq!(shown("ham"), [all[3], all[4], all[5]]);
        assert_eq!(shown("plum"), [all[5]]);
    }
}
