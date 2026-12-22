use egui::{Button, Color32, Ui};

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

                let response = ui.add(action_btn);
                (
                    response.clicked() || (focused && self.enter_pressed),
                    focused || response.hovered(),
                )
            })
            .inner;
        let (activated, pointed) = activated;
        RowUiAction { activated, pointed }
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

                let response = ui.add(action_btn);
                (
                    response.clicked() || (focused && self.enter_pressed),
                    focused || response.hovered(),
                )
            })
            .inner;
        let (activated, pointed) = activated;
        RowUiAction { activated, pointed }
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
                let response = ui.add(Button::new(name).fill(bg));
                (
                    response.clicked() || (focused && self.enter_pressed),
                    focused || response.hovered(),
                )
            })
            .inner;
        let (activated, pointed) = activated;
        RowUiAction { activated, pointed }
    }
}

pub struct RowUiAction {
    pub activated: bool,
    /// focused by the keyboard, or under the mouse
    pub pointed: bool,
}

