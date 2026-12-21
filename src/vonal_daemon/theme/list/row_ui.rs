use egui::{vec2, Button, Color32, CursorIcon, Rounding, Sense, Shape, Stroke, TextStyle, Ui};

pub struct RowUi<'a> {
    pub ui: &'a mut Ui,
    pub col: i32,
    pub focused: bool,
    pub focused_col: i32,
    pub enter_pressed: bool,
}

impl<'a> RowUi<'a> {
    #[allow(dead_code)]
    pub fn passive(&mut self, callback: impl FnOnce(&mut Ui)) {
        callback(self.ui)
    }
    pub fn label(&mut self, name: &str) {
        self.ui.colored_label(Color32::from_gray(200), name);
    }
    pub fn primary_action(&mut self, name: &str) -> RowUiAction {
        let focused = self.focused && self.focused_col == self.col;
        let bg = Color32::from_black_alpha(0);
        let fg = match focused {
            true => Color32::from_gray(255),
            false => Color32::from_gray(200),
        };
        self.col += 1;
        let activated = self
            .ui
            .scope(|ui| {
                ui.visuals_mut().override_text_color = Some(fg);
                let action_btn = Button::new(name).fill(bg);

                ui.add(action_btn).clicked() || (focused && self.enter_pressed)
            })
            .inner;

        RowUiAction { activated }
    }
    pub fn secondary_action(&mut self, name: &str) -> RowUiAction {
        let focused = self.focused && self.focused_col == self.col;
        let bg = match focused {
            true => Color32::from_white_alpha(16),
            false => Color32::from_white_alpha(8),
        };
        let fg = match focused {
            true => Color32::from_gray(255),
            false => Color32::from_gray(200),
        };
        self.col += 1;

        let activated = self
            .ui
            .scope(|ui| {
                ui.visuals_mut().override_text_color = Some(fg);
                let action_btn = Button::new(name).fill(bg);

                ui.add(action_btn).clicked() || (focused && self.enter_pressed)
            })
            .inner;
        RowUiAction { activated }
    }
}

impl<'a> RowUi<'a> {
    /// The main action of a group, it stands out like a selected choice
    pub fn accent_action(&mut self, name: &str) -> RowUiAction {
        self.choice(name, true)
    }

    /// A button of a choice, like a radio button: the selected one stands out
    pub fn choice(&mut self, name: &str, selected: bool) -> RowUiAction {
        let focused = self.focused && self.focused_col == self.col;
        let bg = match (selected, focused) {
            (true, true) => Color32::from_rgba_unmultiplied(100, 180, 255, 110),
            (true, false) => Color32::from_rgba_unmultiplied(100, 180, 255, 70),
            (false, true) => Color32::from_white_alpha(16),
            (false, false) => Color32::from_white_alpha(8),
        };
        let fg = match selected || focused {
            true => Color32::from_gray(255),
            false => Color32::from_gray(170),
        };
        self.col += 1;
        let activated = self
            .ui
            .scope(|ui| {
                ui.visuals_mut().override_text_color = Some(fg);
                ui.add(Button::new(name).fill(bg)).clicked() || (focused && self.enter_pressed)
            })
            .inner;
        RowUiAction { activated }
    }
}

/// Segmented controls, like on a settings page
impl<'a> RowUi<'a> {
    /// Options side by side in one frame: the selected ones are filled.
    /// Each option is a column for the keyboard. Gives the clicked one.
    pub fn segmented(&mut self, options: &[&str], selected: &[bool]) -> Option<usize> {
        const HEIGHT: f32 = 24.0;
        const PADDING: f32 = 11.0;
        const MIN_WIDTH: f32 = 38.0;
        let (row_focused, focused_col, enter) = (self.focused, self.focused_col, self.enter_pressed);
        let first_col = self.col;
        self.col += options.len() as i32;
        let ui = &mut *self.ui;
        // the frame goes under the options, when their size is known
        let frame = ui.painter().add(Shape::Noop);
        let font = TextStyle::Body.resolve(ui.style());
        let mut clicked = None;
        // straight in the row, so they line up with what's next to them
        let spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut rect = egui::Rect::NOTHING;
        for (i, option) in options.iter().enumerate() {
            let focused = row_focused && focused_col == first_col + i as i32;
            let is_selected = selected[i];
            let probe = ui.painter().layout_no_wrap(option.to_string(), font.clone(), Color32::WHITE);
            let width = (probe.size().x + 2.0 * PADDING).max(MIN_WIDTH);
            let (segment, response) = ui.allocate_exact_size(vec2(width, HEIGHT), Sense::click());
            rect = rect.union(segment);
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            let active = focused || response.hovered();
            let fill = match (is_selected, active) {
                (true, true) => Color32::from_rgb(64, 132, 214),
                (true, false) => Color32::from_rgb(52, 112, 186),
                (false, true) => Color32::from_white_alpha(18),
                (false, false) => Color32::TRANSPARENT,
            };
            let color = match (is_selected, active) {
                (true, _) => Color32::WHITE,
                (false, true) => Color32::from_gray(235),
                (false, false) => Color32::from_gray(165),
            };
            ui.painter().rect_filled(segment.shrink(2.0), Rounding::same(4.0), fill);
            let galley = ui.painter().layout_no_wrap(option.to_string(), font.clone(), color);
            let at = segment.center() - galley.size() / 2.0;
            ui.painter().galley(at, galley);
            if response.clicked() || (focused && enter) {
                clicked = Some(i);
            }
        }
        ui.spacing_mut().item_spacing.x = spacing;
        ui.add_space(spacing);
        ui.painter().set(
            frame,
            Shape::Vec(vec![
                Shape::rect_filled(rect, Rounding::same(6.0), Color32::from_white_alpha(5)),
                Shape::rect_stroke(rect, Rounding::same(6.0), Stroke::new(1.0, Color32::from_white_alpha(16))),
            ]),
        );
        clicked
    }

    /// The one action a page is for, filled with the accent color
    pub fn filled_action(&mut self, name: &str) -> RowUiAction {
        let focused = self.focused && self.focused_col == self.col;
        self.col += 1;
        let activated = self
            .ui
            .scope(|ui| {
                let fill = match focused {
                    true => Color32::from_rgb(64, 132, 214),
                    false => Color32::from_rgb(52, 112, 186),
                };
                ui.visuals_mut().override_text_color = Some(Color32::WHITE);
                ui.spacing_mut().button_padding = vec2(16.0, 5.0);
                let rounding = Rounding::same(5.0);
                let visuals = &mut ui.visuals_mut().widgets;
                for state in [&mut visuals.inactive, &mut visuals.hovered, &mut visuals.active] {
                    state.rounding = rounding;
                }
                visuals.hovered.bg_stroke = Stroke::NONE;
                let response = ui
                    .add(Button::new(name).fill(fill).stroke(match focused {
                        true => Stroke::new(1.0, Color32::from_white_alpha(120)),
                        false => Stroke::NONE,
                    }))
                    .on_hover_cursor(CursorIcon::PointingHand);
                response.clicked() || (focused && self.enter_pressed)
            })
            .inner;
        RowUiAction { activated }
    }
}

pub struct RowUiAction {
    pub activated: bool,
}

