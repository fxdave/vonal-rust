//! The look of items in a list, for every plugin:
//!
//! ```ignore
//! list.passive_row(|ui| section_title(ui, "Recent"));
//! list.row(|row| {
//!     row.icon(Some("firefox"));
//!     row.item_action("Firefox", Emphasis::Active);
//!     row.hint("Web browser");
//! });
//! list.row(|row| {
//!     row.check_action("Grid", grid);
//! });
//! ```

use egui::{pos2, vec2, Color32, CursorIcon, RichText, Sense, TextStyle, Ui};

use super::{
    controls::{paint_check_box, CHECK_BOX_SIZE},
    ListUi, RowUi, RowUiAction,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Emphasis {
    #[default]
    Normal,
    /// Like the current one
    Active,
    /// Needs attention
    Urgent,
}

impl Emphasis {
    pub fn text_color(self, focused: bool) -> Color32 {
        match (self, focused) {
            (Emphasis::Normal, false) => Color32::from_gray(200),
            (Emphasis::Normal, true) => Color32::from_gray(255),
            (Emphasis::Active, false) => Color32::from_rgb(110, 170, 240),
            (Emphasis::Active, true) => Color32::from_rgb(160, 205, 255),
            (Emphasis::Urgent, false) => Color32::from_rgb(235, 110, 110),
            (Emphasis::Urgent, true) => Color32::from_rgb(255, 160, 160),
        }
    }
}

pub fn section_title(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .size(15.0)
            .strong()
            .color(Color32::from_gray(170)),
    );
}

impl<'a> ListUi<'a> {
    /// False when it's out of the limit of the list
    pub fn is_row_visible(&self, index: i32) -> bool {
        match self.length {
            Some(length) => {
                let min = (self.list_state.row + 1 - length).max(0);
                index >= min && index < min + length
            }
            None => true,
        }
    }

    pub fn next_row(&self) -> i32 {
        self.count
    }
}

impl<'a> RowUi<'a> {
    /// For the start of a row: it has no padding before its text
    pub fn item_action(&mut self, name: &str, emphasis: Emphasis) -> RowUiAction {
        let focused = self.focused && self.focused_col == self.col;
        self.col += 1;
        let activated = self
            .ui
            .scope(|ui| {
                let padding_after = ui.spacing().button_padding.x;
                ui.spacing_mut().button_padding.x = 0.0;
                ui.visuals_mut().override_text_color = Some(emphasis.text_color(focused));
                let button = egui::Button::new(name).fill(Color32::TRANSPARENT);
                let clicked = ui.add(button).clicked();
                ui.add_space(padding_after);
                clicked || (focused && self.enter_pressed)
            })
            .inner;
        RowUiAction { activated, pointed: focused }
    }

    pub fn hint(&mut self, text: &str) {
        self.ui.colored_label(Color32::from_gray(120), text);
    }

    /// For the start of a row, like `item_action`
    pub fn check_action(&mut self, name: &str, checked: bool, emphasis: Emphasis) -> RowUiAction {
        const GAP: f32 = 7.0;
        let focused = self.focused && self.focused_col == self.col;
        self.col += 1;
        let ui = &mut *self.ui;
        let padding = ui.spacing().button_padding;
        let font = TextStyle::Button.resolve(ui.style());
        let galley = ui
            .painter()
            .layout_no_wrap(name.to_string(), font, emphasis.text_color(focused));
        let size = vec2(
            CHECK_BOX_SIZE + GAP + galley.size().x + padding.x,
            (galley.size().y + 2.0 * padding.y).max(ui.spacing().interact_size.y),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let active = focused || response.hovered();
        let check_box_center = pos2(rect.left() + CHECK_BOX_SIZE / 2.0, rect.center().y);
        let border_color = Color32::from_gray(if active { 170 } else { 120 });
        paint_check_box(ui, check_box_center, checked, border_color);
        let text_at = pos2(rect.left() + CHECK_BOX_SIZE + GAP, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(text_at, galley);
        RowUiAction {
            activated: response.clicked() || (focused && self.enter_pressed),
            pointed: focused || response.hovered(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{List, ListState};
    use super::*;

    #[test]
    fn check_action_is_a_column() {
        egui::__run_test_ui(|ui| {
            let mut row = RowUi {
                ui,
                col: 0,
                focused: true,
                focused_col: 1,
                enter_pressed: true,
            };
            assert!(!row.check_action("a", false, Emphasis::Normal).activated);
            assert!(row.check_action("b", true, Emphasis::Urgent).activated);
            assert!(!row.item_action("c", Emphasis::Active).activated);
            assert_eq!(row.col, 3);
        });
    }

    #[test]
    fn rows_out_of_the_limit_are_not_visible() {
        egui::__run_test_ui(|ui| {
            ListState::new(12).store(ui.ctx());
            ui.add(List::new().with_limit(10).with_builder(|list| {
                assert!(!list.is_row_visible(2));
                assert!(list.is_row_visible(3));
                assert!(list.is_row_visible(12));
                assert!(!list.is_row_visible(13));
                assert_eq!(list.next_row(), 0);
                list.row(|_| {});
                assert_eq!(list.next_row(), 1);
            }));
            ListState::clear(ui.ctx());
        });
    }
}
