use egui::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl Shortcut {
    /// Like `Alt+1`, `Ctrl+Shift+d` or `F2`
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut modifiers = Modifiers::NONE;
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let name = parts.pop().unwrap_or_default();
        for part in parts {
            match part.to_lowercase().as_str() {
                "ctrl" | "control" => modifiers.ctrl = true,
                "alt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                _ => return Err(format!("unknown modifier \"{part}\" in \"{text}\", it can be Ctrl, Alt or Shift")),
            }
        }
        let name = if name.eq_ignore_ascii_case("return") { "enter" } else { name };
        let key = KEYS
            .iter()
            .copied()
            .find(|key| key.name().eq_ignore_ascii_case(name))
            .ok_or(format!("unknown key \"{name}\" in \"{text}\""))?;
        let is_for_typing = key.name().len() == 1 || key == Key::Space;
        if is_for_typing && !modifiers.ctrl && !modifiers.alt {
            return Err(format!("\"{text}\" needs Ctrl or Alt, the key is for typing"));
        }
        Ok(Self { key, modifiers })
    }

    pub fn matches(&self, key: Key, modifiers: &Modifiers) -> bool {
        self.key == key
            && (self.modifiers.ctrl, self.modifiers.alt, self.modifiers.shift)
                == (modifiers.ctrl, modifiers.alt, modifiers.shift)
    }
}

impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = self.modifiers;
        for (on, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
            if on {
                f.write_str(name)?;
            }
        }
        // `Alt+T` reads like it needs Shift
        f.write_str(&self.key.name().to_lowercase())
    }
}

const KEYS: &[Key] = {
    use Key::*;
    &[
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z, Num0, Num1,
        Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10,
        F11, F12, Enter, Tab, Space, Backspace, Delete, Insert, Home, End, PageUp, PageDown, ArrowUp,
        ArrowDown, ArrowLeft, ArrowRight,
    ]
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts() {
        let alt = Shortcut::parse("Alt+1").unwrap();
        assert!(alt.matches(Key::Num1, &Modifiers::ALT));
        assert!(!alt.matches(Key::Num1, &Modifiers::NONE));
        assert_eq!(Shortcut::parse("control+shift+Return").unwrap().to_string(), "Ctrl+Shift+enter");
        assert_eq!(Shortcut::parse("F2").unwrap().key, Key::F2);
        assert!(Shortcut::parse("Super+1").is_err());
        assert!(Shortcut::parse("Alt+Nope").is_err());
        assert!(Shortcut::parse("Shift+space").is_err());
    }
}
