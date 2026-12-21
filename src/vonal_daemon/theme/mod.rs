pub mod list;

/// Where the text field which has the keyboard is remembered
const TEXT_FIELD_ID: &str = "#text_field_with_focus";

/// A text field other than the search bar has the keyboard in this frame,
/// e.g. a plugin's, so the search bar doesn't take it back
#[cfg_attr(not(feature = "plugin_host"), allow(dead_code))]
pub fn keep_focus(ctx: &egui::Context, id: egui::Id) {
    let frame = ctx.frame_nr();
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(TEXT_FIELD_ID), (id, frame)));
}

/// Whether a text field kept the keyboard in the last frame, and still has it
pub fn is_focus_kept(ctx: &egui::Context) -> bool {
    let frame = ctx.frame_nr();
    let kept: Option<(egui::Id, u64)> = ctx.data(|data| data.get_temp(egui::Id::new(TEXT_FIELD_ID)));
    kept.is_some_and(|(id, kept_in)| kept_in + 1 >= frame && ctx.memory(|memory| memory.has_focus(id)))
}
