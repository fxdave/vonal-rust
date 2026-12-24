//! Controls for settings in a list row, for every plugin:
//!
//! ```ignore
//! list.row(|row| {
//!     row.setting_label("Theme");
//!     row.select(&mut theme, &[("Dark", Theme::Dark), ("Light", Theme::Light)]);
//! });
//! list.row(|row| {
//!     row.setting_label("Show");
//!     row.toggles(&mut [("Title", &mut title), ("Grid", &mut grid)]);
//! });
//! list.row(|row| {
//!     if row.filled_action("Save").activated { … }
//! });
//! ```
//!
//! Each option is a column for the keyboard, like any button of a row.

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Pos2, Rect, Response, Rounding, Sense, Shape, Stroke,
    TextStyle, Ui, Vec2,
};

use super::{RowUi, RowUiAction};

pub const CONTROL_HEIGHT: f32 = 24.0;
pub const LABEL_WIDTH: f32 = 90.0;

const ACCENT: Color32 = Color32::from_rgb(52, 112, 186);
const ACCENT_ACTIVE: Color32 = Color32::from_rgb(64, 132, 214);
const PADDING: f32 = 11.0;
const MIN_WIDTH: f32 = 38.0;

impl<'a> RowUi<'a> {
    pub fn setting_label(&mut self, text: &str) {
        self.setting_label_with_width(text, LABEL_WIDTH);
    }

    pub fn setting_label_with_width(&mut self, text: &str, width: f32) {
        let (rect, _) = self
            .ui
            .allocate_exact_size(vec2(width, CONTROL_HEIGHT), Sense::hover());
        self.ui.painter().text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            text,
            TextStyle::Body.resolve(self.ui.style()),
            Color32::from_gray(150),
        );
    }

    /// Returns whether `value` changed
    pub fn select<T: PartialEq + Copy>(&mut self, value: &mut T, options: &[(&str, T)]) -> bool {
        let names: Vec<&str> = options.iter().map(|(name, _)| *name).collect();
        let selected: Vec<bool> = options.iter().map(|(_, option)| option == value).collect();
        match self.segmented(&names, &selected) {
            Some(i) if options[i].1 != *value => {
                *value = options[i].1;
                true
            }
            _ => false,
        }
    }

    /// Returns the index of the clicked option
    pub fn segmented(&mut self, options: &[&str], selected: &[bool]) -> Option<usize> {
        let ui = &mut *self.ui;
        let frame_under_options = ui.painter().add(Shape::Noop);
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut rect = Rect::NOTHING;
        let mut clicked = None;
        for (i, option) in options.iter().enumerate() {
            let focused = self.focused && self.focused_col == self.col;
            self.col += 1;
            let (segment, response) = allocate(ui, option, 0.0);
            rect = rect.union(segment);
            let active = focused || response.hovered();
            let fill = match (selected[i], active) {
                (true, true) => ACCENT_ACTIVE,
                (true, false) => ACCENT,
                (false, true) => Color32::from_white_alpha(18),
                (false, false) => Color32::TRANSPARENT,
            };
            ui.painter().rect_filled(segment.shrink(2.0), Rounding::same(4.0), fill);
            paint_text(ui, option, segment.center(), text_color(selected[i], active));
            if response.clicked() || (focused && self.enter_pressed) {
                clicked = Some(i);
            }
        }
        ui.spacing_mut().item_spacing.x = spacing;
        ui.add_space(spacing);
        ui.painter().set(
            frame_under_options,
            Shape::Vec(vec![
                Shape::rect_filled(rect, Rounding::same(6.0), Color32::from_white_alpha(5)),
                Shape::rect_stroke(
                    rect,
                    Rounding::same(6.0),
                    Stroke::new(1.0_f32, Color32::from_white_alpha(16)),
                ),
            ]),
        );
        clicked
    }

    /// Returns whether one changed
    pub fn toggles(&mut self, options: &mut [(&str, &mut bool)]) -> bool {
        let mut changed = false;
        for (name, on) in options.iter_mut() {
            let focused = self.focused && self.focused_col == self.col;
            self.col += 1;
            let ui = &mut *self.ui;
            let (rect, response) = allocate(ui, name, CHECK_BOX_SIZE + 6.0);
            if response.clicked() || (focused && self.enter_pressed) {
                **on = !**on;
                changed = true;
            }
            let active = focused || response.hovered();
            let border = match (**on, active) {
                (true, _) => ACCENT,
                (false, true) => Color32::from_white_alpha(60),
                (false, false) => Color32::from_white_alpha(16),
            };
            let fill = match active {
                true => Color32::from_white_alpha(14),
                false => Color32::from_white_alpha(5),
            };
            ui.painter().rect(rect, Rounding::same(6.0), fill, Stroke::new(1.0_f32, border));
            let check_box_center = pos2(rect.left() + PADDING + CHECK_BOX_SIZE / 2.0 - 2.0, rect.center().y);
            paint_check_box(ui, check_box_center, **on, Color32::from_gray(120));
            let check_box_right = check_box_center.x + CHECK_BOX_SIZE / 2.0;
            let text_at = pos2((check_box_right + rect.right() - PADDING) / 2.0 + 1.0, rect.center().y);
            paint_text(ui, name, text_at, text_color(**on, active));
        }
        changed
    }

    /// For the main action of a page
    pub fn filled_action(&mut self, name: &str) -> RowUiAction {
        let focused = self.focused && self.focused_col == self.col;
        self.col += 1;
        let ui = &mut *self.ui;
        let (rect, response) = allocate(ui, name, 10.0);
        let active = focused || response.hovered();
        let fill = if active { ACCENT_ACTIVE } else { ACCENT };
        ui.painter().rect_filled(rect, Rounding::same(5.0), fill);
        if focused {
            ui.painter().rect_stroke(
                rect,
                Rounding::same(5.0),
                Stroke::new(1.0_f32, Color32::from_white_alpha(140)),
            );
        }
        paint_text(ui, name, rect.center(), Color32::WHITE);
        RowUiAction {
            activated: response.clicked() || (focused && self.enter_pressed),
            pointed: focused || response.hovered(),
        }
    }
}

pub const CHECK_BOX_SIZE: f32 = 12.0;

pub fn paint_check_box(ui: &Ui, center: Pos2, is_checked: bool, border_color: Color32) {
    let rect = Rect::from_center_size(center, Vec2::splat(CHECK_BOX_SIZE));
    let rounding = Rounding::same(3.0);
    if !is_checked {
        ui.painter().rect_stroke(rect, rounding, Stroke::new(1.0_f32, border_color));
        return;
    }
    ui.painter().rect_filled(rect, rounding, ACCENT_ACTIVE);
    let at = |x: f32, y: f32| rect.left_top() + vec2(x, y) * CHECK_BOX_SIZE;
    let check_mark = vec![at(0.22, 0.52), at(0.42, 0.72), at(0.78, 0.3)];
    ui.painter().add(Shape::line(check_mark, Stroke::new(1.8_f32, Color32::WHITE)));
}

fn allocate(ui: &mut Ui, text: &str, extra_width: f32) -> (Rect, Response) {
    let font = TextStyle::Body.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let width = (galley.size().x + extra_width + 2.0 * PADDING).max(MIN_WIDTH);
    let (rect, response) = ui.allocate_exact_size(vec2(width, CONTROL_HEIGHT), Sense::click());
    (rect, response.on_hover_cursor(CursorIcon::PointingHand))
}

fn paint_text(ui: &Ui, text: &str, center: Pos2, color: Color32) {
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        text,
        TextStyle::Body.resolve(ui.style()),
        color,
    );
}

fn text_color(on: bool, active: bool) -> Color32 {
    match (on, active) {
        (true, _) => Color32::WHITE,
        (false, true) => Color32::from_gray(235),
        (false, false) => Color32::from_gray(165),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press_enter_on(focused_col: i32, mut add_controls: impl FnMut(&mut RowUi)) {
        egui::__run_test_ui(|ui| {
            let mut row = RowUi {
                ui,
                col: 0,
                focused: true,
                focused_col,
                enter_pressed: true,
            };
            add_controls(&mut row);
        });
    }

    #[test]
    fn select_chooses_the_focused_option() {
        let mut value = 1;
        press_enter_on(2, |row| {
            assert!(row.select(&mut value, &[("a", 1), ("b", 2), ("c", 3)]));
            assert_eq!(row.col, 3);
        });
        assert_eq!(value, 3);
        press_enter_on(2, |row| assert!(!row.select(&mut value, &[("a", 1), ("b", 2), ("c", 3)])));
    }

    #[test]
    fn toggles_switch_only_the_focused_one() {
        let (mut title, mut grid) = (false, true);
        press_enter_on(2, |row| {
            row.setting_label("Show");
            assert!(row.filled_action("x").activated == false);
            assert!(row.toggles(&mut [("Title", &mut title), ("Grid", &mut grid)]));
        });
        assert!(!title && !grid);
    }
}
