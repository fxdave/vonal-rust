pub mod list;

/// egui's fonts, with its monospace font as the last fallback of the normal
/// one: it has math symbols like ∈, ∧ and ⌊ which the normal font hasn't
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let monospace = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .and_then(|f| f.first())
        .cloned();
    if let (Some(monospace), Some(proportional)) = (
        monospace,
        fonts.families.get_mut(&egui::FontFamily::Proportional),
    ) {
        if !proportional.contains(&monospace) {
            proportional.push(monospace);
        }
    }
    fonts
}
