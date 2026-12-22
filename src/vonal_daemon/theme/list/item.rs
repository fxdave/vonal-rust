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

use egui::{
    pos2, vec2, Color32, CursorIcon, Rect, RichText, Rounding, Sense, Shape, Stroke, TextStyle,
    Ui,
};

use super::{ListUi, RowUi, RowUiAction};

/// How an item stands out
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Emphasis {
    #[default]
    Normal,
    /// e.g. the current one, in blue
    Active,
    /// needs attention, in red
    Urgent,
}

impl Emphasis {
    /// The color of its text
    pub fn color(self, focused: bool) -> Color32 {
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

/// The title of a part of a list, like "Formula"
pub fn section_title(ui: &mut Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .size(15.0)
            .strong()
            .color(Color32::from_gray(170)),
    );
}

impl<'a> ListUi<'a> {
    /// Whether the `index`th row is shown, when only some fit
    pub fn is_row_visible(&self, index: i32) -> bool {
        match self.length {
            Some(length) => {
                let min = (self.list_state.row + 1 - length).max(0);
                index >= min && index < min + length
            }
            None => true,
        }
    }

    /// The index of the next row
    pub fn next_row(&self) -> i32 {
        self.count
    }
}

impl<'a> RowUi<'a> {
    /// The item of a row, like `primary_action` in the color of the
    /// emphasis. Its text starts where other rows' first label starts, so
    /// it's for the start of a row.
    pub fn item_action(&mut self, name: &str, emphasis: Emphasis) -> RowUiAction {
        let focused = self.focused && self.focused_col == self.col;
        self.col += 1;
        let activated = self
            .ui
            .scope(|ui| {
                let padding = ui.spacing().button_padding.x;
                ui.spacing_mut().button_padding.x = 0.0;
                ui.visuals_mut().override_text_color = Some(emphasis.color(focused));
                let button = egui::Button::new(name).fill(Color32::TRANSPARENT);
                let clicked = ui.add(button).clicked();
                // the room of the padding after it
                ui.add_space(padding);
                clicked || (focused && self.enter_pressed)
            })
            .inner;
        RowUiAction { activated, pointed: focused }
    }

    /// Dim text after the item, which tells more about it
    pub fn hint(&mut self, text: &str) {
        self.ui.colored_label(Color32::from_gray(120), text);
    }

    /// An item with a check box before it, which is checked or not. Like
    /// `item_action`, it's for the start of a row.
    pub fn check_action(&mut self, name: &str, checked: bool, emphasis: Emphasis) -> RowUiAction {
        const BOX: f32 = 12.0;
        const GAP: f32 = 7.0;
        let focused = self.focused && self.focused_col == self.col;
        self.col += 1;
        let ui = &mut *self.ui;
        let padding = ui.spacing().button_padding;
        let font = TextStyle::Button.resolve(ui.style());
        let galley = ui
            .painter()
            .layout_no_wrap(name.to_string(), font, emphasis.color(focused));
        let size = vec2(
            BOX + GAP + galley.size().x + padding.x,
            (galley.size().y + 2.0 * padding.y).max(ui.spacing().interact_size.y),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        let active = focused || response.hovered();
        let check = Rect::from_center_size(
            pos2(rect.left() + BOX / 2.0, rect.center().y),
            vec2(BOX, BOX),
        );
        let painter = ui.painter();
        if checked {
            painter.rect_filled(check, Rounding::same(3.0), Color32::from_rgb(64, 132, 214));
            let at = |x: f32, y: f32| check.left_top() + vec2(x, y) * BOX;
            painter.add(Shape::line(
                vec![at(0.22, 0.52), at(0.42, 0.72), at(0.78, 0.3)],
                Stroke::new(1.8_f32, Color32::WHITE),
            ));
        } else {
            let gray = if active { 170 } else { 120 };
            painter.rect_stroke(
                check,
                Rounding::same(3.0),
                Stroke::new(1.0_f32, Color32::from_gray(gray)),
            );
        }
        let text_at = pos2(check.right() + GAP, rect.center().y - galley.size().y / 2.0);
        painter.galley(text_at, galley);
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
