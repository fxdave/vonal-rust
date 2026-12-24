//! A plugin's part of the window, built while its `search` runs.
//!
//! egui builds a list with closures, `List::with_builder` and
//! `ListUi::row`, but a plugin calls a function for each element. So the
//! frame owns the `Ui`s of the list and its row, and does what the
//! closures do: a row is a horizontal child `Ui`, which is allocated in the
//! list when the next one starts, and the list state is updated at the end.
//! Everything a plugin gives is checked, so it can't make vonal panic.

use egui::{vec2, Align, Color32, Id, Key, Label, Layout, Rect, RichText, Sense, TextEdit, TextureHandle, Ui, Vec2};

use super::convert::{clamp_finite, to_color, to_point, MAX_COORDINATE};
use crate::{
    plugins::plugin_host::bindings::vonal::plugin::ui::{CanvasInput, TextInputResponse, TextStyle, Toggle},
    theme::{
        self,
        list::{self, Emphasis, ListState, RowUi},
    },
};

/// The same as the space on the left of the results
const RIGHT_PADDING: f32 = 15.0;
const MAX_CANVAS_HEIGHT: f32 = 4000.0;

pub struct Frame {
    plugin_name: String,
    root: Ui,
    row: Option<Row>,
    /// `None` until there's a row for the keyboard
    list: Option<ListFrame>,
    start_unselected: bool,
    keyboard_rows: i32,
    pub last_canvas: Option<Rect>,
    has_content: bool,
}

struct Row {
    ui: Ui,
    is_for_keyboard: bool,
    is_focused: bool,
    button_count: i32,
}

struct ListFrame {
    state_before: ListState,
    state: ListState,
    focused_row_length: i32,
}

#[derive(Debug)]
pub struct Built {
    pub keyboard_rows: i32,
}

impl Frame {
    pub fn new(ui: &mut Ui, plugin_name: &str) -> Self {
        let root = ui.child_ui(ui.available_rect_before_wrap(), *ui.layout());
        Self {
            plugin_name: plugin_name.to_string(),
            root,
            row: None,
            list: None,
            start_unselected: false,
            keyboard_rows: 0,
            last_canvas: None,
            has_content: false,
        }
    }

    /// Moves the focus for the pressed keys, like `List` does
    pub fn finish(mut self, ui: &mut Ui) -> Built {
        self.end_row();
        if let Some(list) = &mut self.list {
            list.state.update(
                ui.ctx(),
                self.keyboard_rows as usize,
                list.focused_row_length as usize,
            );
            if list.state != list.state_before {
                ui.ctx().request_repaint();
                list.state.store(ui.ctx());
            }
        }
        if self.has_content {
            ui.allocate_rect(self.root.min_rect(), Sense::hover());
        }
        Built {
            keyboard_rows: self.keyboard_rows,
        }
    }

    pub fn ctx(&self) -> &egui::Context {
        self.root.ctx()
    }

    pub fn painter_at(&self, rect: Rect) -> egui::Painter {
        self.root.painter_at(rect)
    }

    pub fn start_row(&mut self, is_for_keyboard: bool) {
        self.end_row();
        let is_focused = is_for_keyboard && {
            let index = self.keyboard_rows;
            self.keyboard_rows += 1;
            self.list().state.row == index
        };
        // like `Ui::horizontal`
        let height = self.root.spacing().interact_size.y;
        let width = self.root.available_width().max(0.0);
        let rect = Rect::from_min_size(self.root.cursor().min, vec2(width, height));
        let ui = self.root.child_ui(rect, Layout::left_to_right(Align::Center));
        self.row = Some(Row {
            ui,
            is_for_keyboard,
            is_focused,
            button_count: 0,
        });
        self.has_content = true;
    }

    pub fn end_row(&mut self) {
        let Some(row) = self.row.take() else {
            return;
        };
        self.root.allocate_rect(row.ui.min_rect(), Sense::hover());
        if row.is_for_keyboard && row.is_focused {
            if let Some(list) = &mut self.list {
                list.focused_row_length = row.button_count;
            }
        }
    }

    pub fn start_unselected(&mut self) {
        self.start_unselected = true;
    }

    fn list(&mut self) -> &mut ListFrame {
        let initial_row = if self.start_unselected { -1 } else { 0 };
        let ctx = self.root.ctx().clone();
        self.list.get_or_insert_with(|| {
            let state = ListState::load_or_create(&ctx, initial_row);
            ListFrame {
                state_before: state,
                state,
                focused_row_length: 0,
            }
        })
    }

    fn current_ui(&mut self) -> &mut Ui {
        self.has_content = true;
        match &mut self.row {
            Some(row) => &mut row.ui,
            None => &mut self.root,
        }
    }

    fn ui_below_rows(&mut self) -> &mut Ui {
        self.end_row();
        self.has_content = true;
        &mut self.root
    }

    fn with_row_ui<R>(&mut self, add: impl FnOnce(&mut RowUi) -> R) -> R {
        let (focused_col, enter_pressed) = self
            .list
            .as_ref()
            .map_or((-1, false), |list| (list.state.col, list.state.activate));
        self.has_content = true;
        match &mut self.row {
            Some(row) => {
                let mut row_ui = RowUi {
                    ui: &mut row.ui,
                    col: row.button_count,
                    focused: row.is_focused,
                    focused_col,
                    enter_pressed,
                };
                let result = add(&mut row_ui);
                row.button_count = row_ui.col;
                result
            }
            None => add(&mut RowUi {
                ui: &mut self.root,
                col: 0,
                focused: false,
                focused_col: -1,
                enter_pressed: false,
            }),
        }
    }

    pub fn space(&mut self, points: f32) {
        self.ui_below_rows().add_space(clamp_finite(points, 0.0, MAX_CANVAS_HEIGHT));
    }

    pub fn separator(&mut self) {
        self.ui_below_rows().separator();
    }

    pub fn section_title(&mut self, text: &str) {
        list::section_title(self.ui_below_rows(), text);
    }

    pub fn label(&mut self, text: &str) {
        self.with_row_ui(|row| row.label(text));
    }

    pub fn styled_label(&mut self, text: &str, style: &TextStyle) {
        let mut text = RichText::new(text).color(match style.color {
            Some(color) => to_color(color),
            None => Color32::from_gray(200),
        });
        if let Some(size) = style.size {
            text = text.size(clamp_finite(size, 4.0, 200.0));
        }
        if style.monospace {
            text = text.monospace();
        }
        if style.strong {
            text = text.strong();
        }
        self.current_ui().add(Label::new(text).wrap(style.wrap));
    }

    pub fn item(&mut self, title: &str, description: &str, emphasis: Emphasis) -> bool {
        self.with_row_ui(|row| {
            let clicked = row.item_action(title, emphasis).activated;
            if !description.is_empty() {
                row.hint(description);
            }
            clicked
        })
    }

    pub fn check_item(&mut self, title: &str, checked: bool, emphasis: Emphasis) -> bool {
        self.with_row_ui(|row| row.check_action(title, checked, emphasis).activated)
    }

    pub fn hint(&mut self, text: &str) {
        self.with_row_ui(|row| row.hint(text));
    }

    /// An icon of the icon theme. Paths aren't shown: a plugin can't read
    /// the user's files, so it can't have them shown either.
    pub fn icon(&mut self, names: Option<&str>) {
        let names = names.map(|names| {
            names
                .split(',')
                .map(str::trim)
                .filter(|name| !name.contains('/') && !name.starts_with('~'))
                .collect::<Vec<_>>()
                .join(",")
        });
        self.with_row_ui(|row| row.icon(names.as_deref()));
    }

    pub fn primary_action(&mut self, text: &str) -> bool {
        self.with_row_ui(|row| row.primary_action(text).activated)
    }

    pub fn secondary_action(&mut self, text: &str) -> bool {
        self.with_row_ui(|row| row.secondary_action(text).activated)
    }

    pub fn accent_action(&mut self, text: &str) -> bool {
        self.with_row_ui(|row| row.accent_action(text).activated)
    }

    pub fn choice(&mut self, text: &str, selected: bool) -> bool {
        self.with_row_ui(|row| row.choice(text, selected).activated)
    }

    pub fn filled_action(&mut self, text: &str) -> bool {
        self.with_row_ui(|row| row.filled_action(text).activated)
    }

    pub fn setting_label(&mut self, text: &str) {
        self.with_row_ui(|row| row.setting_label(text));
    }

    pub fn select(&mut self, options: &[String], selected: u32) -> Option<u32> {
        let options: Vec<(&str, u32)> = options
            .iter()
            .enumerate()
            .map(|(i, option)| (option.as_str(), i as u32))
            .collect();
        let mut value = selected;
        self.with_row_ui(|row| row.select(&mut value, &options))
            .then_some(value)
    }

    pub fn segmented(&mut self, options: &[String], selected: &[bool]) -> Option<u32> {
        let names: Vec<&str> = options.iter().map(String::as_str).collect();
        let selected: Vec<bool> = (0..names.len())
            .map(|i| selected.get(i).copied().unwrap_or(false))
            .collect();
        self.with_row_ui(|row| row.segmented(&names, &selected))
            .map(|i| i as u32)
    }

    pub fn toggles(&mut self, options: &[Toggle]) -> Option<u32> {
        let mut on: Vec<bool> = options.iter().map(|option| option.on).collect();
        self.with_row_ui(|row| {
            let mut toggles: Vec<(&str, &mut bool)> = options
                .iter()
                .map(|option| option.name.as_str())
                .zip(on.iter_mut())
                .collect();
            row.toggles(&mut toggles)
        });
        options
            .iter()
            .zip(&on)
            .position(|(option, on)| option.on != *on)
            .map(|i| i as u32)
    }

    pub fn text_input(&mut self, id: &str, text: String, hint: &str, width: f32) -> TextInputResponse {
        let edit_id = Id::new(("plugin_text_input", self.plugin_name.as_str(), id));
        let ui = self.current_ui();
        let width = width_in(ui, width);
        let mut text = text;
        let response = ui.add(
            TextEdit::singleline(&mut text)
                .id(edit_id)
                .hint_text(hint)
                .desired_width(width),
        );
        let focused = response.has_focus();
        if focused {
            theme::keep_focus(ui.ctx(), edit_id);
        }
        TextInputResponse {
            text,
            changed: response.changed(),
            submitted: response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter)),
            focused,
        }
    }

    pub fn show_image(&mut self, texture: &TextureHandle, width: f32, height: f32) -> bool {
        let ui = self.current_ui();
        let [pixels_x, pixels_y] = texture.size();
        let natural = vec2(pixels_x.max(1) as f32, pixels_y.max(1) as f32);
        let (width, height) = (clamp_finite(width, 0.0, MAX_COORDINATE), clamp_finite(height, 0.0, MAX_COORDINATE));
        let mut size = match (width > 0.0, height > 0.0) {
            (true, true) => vec2(width, height),
            (true, false) => vec2(width, width * natural.y / natural.x),
            (false, true) => vec2(height * natural.x / natural.y, height),
            (false, false) => natural,
        };
        let available = (ui.available_width() - RIGHT_PADDING).max(1.0);
        if size.x > available {
            size *= available / size.x;
        }
        ui.add(egui::Image::new(texture.id(), size).sense(Sense::click()))
            .clicked()
    }

    pub fn canvas(&mut self, width: f32, height: f32) -> CanvasInput {
        let ui = self.current_ui();
        let width = width_in(ui, width);
        let height = clamp_finite(height, 1.0, MAX_CANVAS_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        let (scroll, zoom) = if response.hovered() {
            ui.input(|input| (input.scroll_delta, input.zoom_delta()))
        } else {
            (Vec2::ZERO, 1.0)
        };
        self.last_canvas = Some(rect);
        CanvasInput {
            size: to_point(rect.size()),
            hover: response.hover_pos().map(|at| to_point(at - rect.min)),
            clicked: response.clicked(),
            double_clicked: response.double_clicked(),
            secondary_clicked: response.secondary_clicked(),
            drag_started: response.drag_started(),
            dragging: response.dragged(),
            drag_stopped: response.drag_released(),
            drag_delta: to_point(response.drag_delta()),
            scroll: to_point(scroll),
            zoom,
        }
    }

}

/// 0 is all of the available width
fn width_in(ui: &Ui, width: f32) -> f32 {
    let available = (ui.available_width() - RIGHT_PADDING).max(1.0);
    if width.is_finite() && width > 0.0 {
        width.min(available)
    } else {
        available
    }
}
