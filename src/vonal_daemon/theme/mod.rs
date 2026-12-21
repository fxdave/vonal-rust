pub mod list;

use std::sync::OnceLock;

/// Name of the system font in egui's font definitions
const SYSTEM_FONT: &str = "system-fallback";

/// Characters which egui's fonts haven't, but formulas use, like the
/// superscript letters of `xⁱ`
const FALLBACK_CHARS: &str = "ⁱⁿᵃᵇᶜᵈᵉᶠᵍʰʲᵏˡᵐᵒᵖʳˢᵗᵘᵛʷˣʸᶻᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵅᵝᵞᵟᵋᶿᶥᵠᵡ⁺⁻⁼⁽⁾ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓ₊₋₌₍₎";

/// egui's fonts, with fallbacks for characters they haven't:
/// - egui's monospace font, for math symbols like ∈, ∧ and ⌊
/// - a system font with superscript letters, found by fontconfig, if there is one
pub fn fonts() -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    let mut fallbacks: Vec<String> = fonts
        .families
        .get(&egui::FontFamily::Monospace)
        .and_then(|f| f.first())
        .cloned()
        .into_iter()
        .collect();
    if let Some(data) = system_font() {
        fonts
            .font_data
            .insert(SYSTEM_FONT.to_string(), egui::FontData::from_static(data));
        fallbacks.push(SYSTEM_FONT.to_string());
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

/// Read once, and kept for the images which are drawn with their own egui context
fn system_font() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    *FONT.get_or_init(|| {
        let charset: Vec<String> = FALLBACK_CHARS.chars().map(|c| format!("{:x}", c as u32)).collect();
        let pattern = format!("sans-serif:charset={}", charset.join(" "));
        let output = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", &pattern])
            .output()
            .ok()?;
        let path = String::from_utf8(output.stdout).ok()?;
        let data = std::fs::read(path.trim()).ok()?;
        // ttf and otf files only, egui can't read others like pcf
        if !(data.starts_with(&[0, 1, 0, 0]) || data.starts_with(b"OTTO") || data.starts_with(b"true")) {
            return None;
        }
        Some(&*Box::leak(data.into_boxed_slice()))
    })
}

/// Whether superscript letters, like the `ⁱ` of `xⁱ`, can be shown
pub fn has_superscript_letters() -> bool {
    system_font().is_some()
}
