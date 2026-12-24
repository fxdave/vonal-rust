pub mod list;

use std::sync::OnceLock;

const SYSTEM_FONT_NAME: &str = "system-fallback";

/// The fonts of egui don't have these
const CHARS_OF_FORMULAS: &str = "ⁱⁿᵃᵇᶜᵈᵉᶠᵍʰʲᵏˡᵐᵒᵖʳˢᵗᵘᵛʷˣʸᶻᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵅᵝᵞᵟᵋᶿᶥᵠᵡ⁺⁻⁼⁽⁾ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ₊₋₌₍₎";

/// The fallbacks are egui's monospace font, for symbols like ∈, ∧ and ⌊, and a
/// system font for `CHARS_OF_FORMULAS`, if there is one
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut fallbacks: Vec<String> = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .and_then(|f| f.first())
        .cloned()
        .into_iter()
        .collect();
    if let Some(data) = system_font_for_formulas() {
        fonts
            .font_data
            .insert(SYSTEM_FONT_NAME.to_string(), egui::FontData::from_static(data));
        fallbacks.push(SYSTEM_FONT_NAME.to_string());
    }
    if let Some(proportional) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        for font in fallbacks {
            if !proportional.contains(&font) {
                proportional.push(font);
            }
        }
    }
    fonts
}

/// Leaked, because every drawn image needs it for its own egui context
fn system_font_for_formulas() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    *FONT.get_or_init(|| {
        let charset: Vec<String> = CHARS_OF_FORMULAS.chars().map(|c| format!("{:x}", c as u32)).collect();
        let pattern = format!("sans-serif:charset={}", charset.join(" "));
        let output = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", &pattern])
            .output()
            .ok()?;
        let path = String::from_utf8(output.stdout).ok()?;
        let data = std::fs::read(path.trim()).ok()?;
        is_ttf_or_otf(&data).then(|| &*Box::leak(data.into_boxed_slice()))
    })
}

/// egui can't read others, like pcf
fn is_ttf_or_otf(font: &[u8]) -> bool {
    font.starts_with(&[0, 1, 0, 0]) || font.starts_with(b"OTTO") || font.starts_with(b"true")
}

/// Like the `ⁱ` of `xⁱ`
pub fn has_superscript_letters() -> bool {
    system_font_for_formulas().is_some()
}

const FOCUSED_TEXT_FIELD_ID: &str = "#text_field_with_focus";

/// The search bar doesn't take the keyboard from this text field. It has to be
/// called in every frame.
#[cfg_attr(not(any(feature = "plugin_host", feature = "menu_plugin")), allow(dead_code))]
pub fn keep_focus(ctx: &egui::Context, id: egui::Id) {
    let frame = ctx.frame_nr();
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(FOCUSED_TEXT_FIELD_ID), (id, frame)));
}

pub fn is_focus_kept(ctx: &egui::Context) -> bool {
    let frame = ctx.frame_nr();
    let kept: Option<(egui::Id, u64)> = ctx.data(|data| data.get_temp(egui::Id::new(FOCUSED_TEXT_FIELD_ID)));
    kept.is_some_and(|(id, kept_in)| kept_in + 1 >= frame && ctx.memory(|memory| memory.has_focus(id)))
}
