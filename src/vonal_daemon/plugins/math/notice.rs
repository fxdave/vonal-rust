use std::time::{Duration, Instant};

use egui::{Color32, Ui};

use crate::utils::clipboard::copy_to_clipboard;

const SHOWN_FOR: Duration = Duration::from_secs(2);

/// Tells for a moment what was copied
#[derive(Default)]
pub struct Notice {
    current: Option<(String, Instant)>,
}

impl Notice {
    pub fn set(&mut self, text: String) {
        self.current = Some((text, Instant::now()));
    }

    pub fn copy_and_notify(&mut self, name: &str, text: &str) {
        copy_to_clipboard(text);
        self.set(format!("{name} copied"));
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let Some((text, set_at)) = &self.current else {
            return;
        };
        match SHOWN_FOR.checked_sub(set_at.elapsed()) {
            Some(time_left) => {
                ui.colored_label(Color32::from_white_alpha(100), text);
                ui.ctx().request_repaint_after(time_left);
            }
            None => self.current = None,
        }
    }
}
