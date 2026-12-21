//! What a menu asks, and what the user answered

use egui::{Key, Modifiers};

/// A menu asked by `vonalc menu`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuRequest {
    /// Asked one after another, or all on one page in a form
    pub questions: Vec<Question>,
    /// Cancels the menu after this many seconds
    pub timeout: Option<u64>,
    /// How many rows are shown at once, instead of the configured number
    pub lines: Option<usize>,
    /// All the questions on one page, like settings
    pub form: Option<Form>,
}

/// The page of a form
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Form {
    /// In the search bar
    pub prompt: String,
    /// Under the search bar
    pub message: String,
    /// The name of the button which answers the form
    pub submit: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum QuestionKind {
    /// Pick one of the options
    #[default]
    Select,
    /// Pick any number of the options
    Multi,
    /// Type some text
    Text,
    /// Type some text, which is masked
    Password,
    /// Yes or no
    Confirm,
    /// Type a number
    Number,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Question {
    pub id: String,
    pub kind: QuestionKind,
    pub prompt: String,
    /// A line under the search bar
    pub message: String,
    /// A picture above the options: a path, or a name of the icon theme
    pub image: Option<String>,
    pub options: Vec<Choice>,
    /// The preselected options, or the prefilled text
    pub defaults: Vec<String>,
    /// The index of the preselected option
    pub selected_row: Option<usize>,
    /// An empty answer is not accepted
    pub required: bool,
    /// Typed text is accepted as well, not only the options
    pub allow_text: bool,
    /// The options are buttons side by side, instead of a list
    pub buttons: bool,
    /// Other ways to answer, each with its own exit code: the nth is
    /// `ACTION_EXIT_CODE + n`. `None` is an unused number.
    pub actions: Vec<Option<MenuAction>>,
}

/// The exit code of the first action
pub const ACTION_EXIT_CODE: u8 = 10;
/// Like rofi's custom keys, 10 to 28
pub const MAX_ACTIONS: usize = 19;

/// Another way to answer, by a button on each item, or by a key
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuAction {
    /// The button, or none
    pub label: String,
    pub shortcut: Option<Shortcut>,
}

/// A key with modifiers, like `Alt+1`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Shortcut {
    /// `Alt+1`, `Ctrl+Shift+d`, `Control+Return`, `F2`, `Delete`…
    /// A letter, a digit or space needs Ctrl or Alt, so it can still be typed.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut shortcut = Shortcut {
            key: Key::Escape,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (key, modifiers) = parts.split_last().filter(|(key, _)| !key.is_empty()).ok_or(format!("\"{text}\" is not a key"))?;
        for modifier in modifiers {
            match modifier.to_lowercase().as_str() {
                "ctrl" | "control" => shortcut.ctrl = true,
                "alt" | "mod1" => shortcut.alt = true,
                "shift" => shortcut.shift = true,
                _ => return Err(format!("unknown modifier \"{modifier}\" in \"{text}\", it can be Ctrl, Alt or Shift")),
            }
        }
        shortcut.key = key_by_name(key).ok_or(format!("unknown key \"{key}\" in \"{text}\""))?;
        // letters and digits are the first 36
        let typed = ALL_KEYS[..36].contains(&shortcut.key)
            || matches!(shortcut.key, Key::Space | Key::Minus | Key::PlusEquals);
        if typed && !shortcut.ctrl && !shortcut.alt {
            return Err(format!("\"{text}\" needs Ctrl or Alt, the key is for typing"));
        }
        Ok(shortcut)
    }

    pub fn matches(&self, key: Key, modifiers: &Modifiers) -> bool {
        self.key == key
            && self.ctrl == modifiers.ctrl
            && self.alt == modifiers.alt
            && self.shift == modifiers.shift
    }
}

impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl+"), (self.alt, "Alt+"), (self.shift, "Shift+")] {
            if on {
                f.write_str(name)?;
            }
        }
        let name = self.key.name();
        // `Alt+D` reads like it needs Shift
        if name.len() == 1 {
            f.write_str(&name.to_lowercase())
        } else {
            f.write_str(name)
        }
    }
}

fn key_by_name(name: &str) -> Option<Key> {
    use Key::*;
    let lower = name.to_lowercase();
    let key = match lower.as_str() {
        "return" | "enter" | "kp_enter" => Enter,
        "tab" => Tab,
        "space" => Space,
        "backspace" => Backspace,
        "delete" | "del" => Delete,
        "insert" | "ins" => Insert,
        "home" => Home,
        "end" => End,
        "pageup" | "page_up" | "prior" => PageUp,
        "pagedown" | "page_down" | "next" => PageDown,
        "up" => ArrowUp,
        "down" => ArrowDown,
        "left" => ArrowLeft,
        "right" => ArrowRight,
        "minus" | "-" => Minus,
        "plus" | "equal" | "=" => PlusEquals,
        _ => {
            let mut chars = lower.chars();
            return match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => {
                    let upper = c.to_ascii_uppercase().to_string();
                    ALL_KEYS.iter().copied().find(|key| key.name() == upper)
                }
                (Some('f'), Some(_)) => {
                    let number: u32 = lower[1..].parse().ok()?;
                    ALL_KEYS
                        .iter()
                        .copied()
                        .find(|key| key.name() == format!("F{number}"))
                }
                _ => None,
            };
        }
    };
    Some(key)
}

/// The keys which can be named by a letter, a digit or `F1`…`F20`
const ALL_KEYS: &[Key] = {
    use Key::*;
    &[
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z, Num0, Num1,
        Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10,
        F11, F12, F13, F14, F15, F16, F17, F18, F19, F20,
    ]
};

/// An option of a question. The label is shown, the value is the answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub value: String,
    /// A name of the icon theme, or a path
    pub icon: Option<String>,
    /// Dim text after the label
    pub description: String,
    /// Hidden words it's found by
    pub meta: String,
    /// Stands out in blue
    pub active: bool,
    /// Stands out in red
    pub urgent: bool,
    /// Shown, but it can't be picked
    pub nonselectable: bool,
    /// Shown whatever is typed
    pub permanent: bool,
    /// The title of the options after it
    pub header: bool,
}

impl Choice {
    /// `label<TAB>value`, or just the text for both. Like in rofi, row
    /// options can follow: `label\0icon\x1ffolder\x1fmeta\x1fhome`.
    pub fn parse(line: &str) -> Self {
        let (text, options) = line.split_once('\0').unwrap_or((line, ""));
        let mut choice = match text.split_once('\t') {
            Some((label, value)) => Self {
                label: label.into(),
                value: value.into(),
                ..Default::default()
            },
            None => Self {
                label: text.into(),
                value: text.into(),
                ..Default::default()
            },
        };
        let mut options = options.split('\x1f');
        while let (Some(key), Some(value)) = (options.next(), options.next()) {
            choice.set(key, value);
        }
        choice
    }

    /// Sets a row option of rofi, or of vonal. Unknown ones are ignored, so
    /// rofi scripts work.
    pub fn set(&mut self, key: &str, value: &str) {
        let yes = value.eq_ignore_ascii_case("true") || value == "1";
        match key {
            "icon" if !value.is_empty() => self.icon = Some(value.into()),
            "display" => self.label = value.into(),
            "description" => self.description = value.into(),
            "meta" => self.meta = value.into(),
            "active" => self.active = yes,
            "urgent" => self.urgent = yes,
            "nonselectable" => self.nonselectable = yes,
            "permanent" => self.permanent = yes,
            "header" => self.header = yes,
            _ => {}
        }
    }

    /// Whether it's the given default, by value or by label
    pub fn is(&self, default: &str) -> bool {
        self.value == default || self.label == default
    }

    /// Whether it can be picked
    pub fn is_selectable(&self) -> bool {
        !self.nonselectable && !self.header
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MenuReply {
    Answered {
        /// One answer for each question, in order. After an action, only
        /// the questions until the action's question.
        answers: Vec<AnswerValue>,
        /// The index of the action, `None` for an ordinary answer
        action: Option<usize>,
        /// The text in the search bar
        query: String,
    },
    /// Escape, hiding the window, or another menu took its place
    Cancelled,
    TimedOut,
}

impl MenuReply {
    /// An ordinary answer
    #[cfg(test)]
    pub fn answered(answers: Vec<AnswerValue>) -> Self {
        Self::Answered {
            answers,
            action: None,
            query: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnswerValue {
    /// The picked options of a select or multi question
    Picked(Vec<Pick>),
    Text(String),
    Bool(bool),
    Number(f64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// The index of the option, or `None` for typed text
    pub index: Option<usize>,
    pub value: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rofi_row_options() {
        let choice = Choice::parse("aap\0icon\x1ffolder,inode-directory\x1finfo\x1ftest\x1fmeta\x1fmonkey");
        assert_eq!(choice.label, "aap");
        assert_eq!(choice.value, "aap");
        assert_eq!(choice.icon.as_deref(), Some("folder,inode-directory"));
        assert_eq!(choice.meta, "monkey");

        let choice = Choice::parse("Home\t/home\0display\x1fMy home\x1fnonselectable\x1ftrue\x1furgent\x1ftrue");
        assert_eq!(choice.label, "My home");
        assert_eq!(choice.value, "/home");
        assert!(choice.nonselectable && choice.urgent && !choice.active);
        assert!(!choice.is_selectable());

        let header = Choice::parse("Recent\0header\x1ftrue");
        assert!(header.header && !header.is_selectable());

        let plain = Choice::parse("a\tb");
        assert_eq!((plain.label.as_str(), plain.value.as_str()), ("a", "b"));
        assert!(plain.is_selectable() && plain.icon.is_none());
        // a key without a value is ignored
        assert_eq!(Choice::parse("x\0icon"), Choice::parse("x"));
    }

    #[test]
    fn shortcuts() {
        let alt1 = Shortcut::parse("Alt+1").unwrap();
        assert_eq!(alt1.key, Key::Num1);
        assert!(alt1.alt && !alt1.ctrl && !alt1.shift);
        assert_eq!(alt1.to_string(), "Alt+1");
        let ctrl = Shortcut::parse("Control+Shift+Return").unwrap();
        assert_eq!((ctrl.key, ctrl.ctrl, ctrl.shift), (Key::Enter, true, true));
        assert_eq!(Shortcut::parse("ctrl+D").unwrap().to_string(), "Ctrl+d");
        assert_eq!(Shortcut::parse("F12").unwrap().key, Key::F12);
        assert_eq!(Shortcut::parse("Delete").unwrap().key, Key::Delete);
        assert!(Shortcut::parse("d").is_err());
        assert!(Shortcut::parse("Shift+space").is_err());
        assert!(Shortcut::parse("minus").is_err());
        assert!(Shortcut::parse("Super+1").is_err());
        assert!(Shortcut::parse("Alt+").is_err());
        assert!(Shortcut::parse("Alt+Nope").is_err());

        let alt = Modifiers {
            alt: true,
            ..Default::default()
        };
        assert!(alt1.matches(Key::Num1, &alt));
        assert!(!alt1.matches(Key::Num1, &Modifiers::default()));
        assert!(!alt1.matches(Key::Num2, &alt));
    }
}
