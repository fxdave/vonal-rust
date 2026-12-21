//! What a menu asks, and what the user answered

/// A menu asked by `vonalc menu`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuRequest {
    /// Asked one after another
    pub questions: Vec<Question>,
    /// Cancels the menu after this many seconds
    pub timeout: Option<u64>,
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
    pub options: Vec<Choice>,
    /// The preselected options, or the prefilled text
    pub defaults: Vec<String>,
    /// An empty answer is not accepted
    pub required: bool,
    /// Typed text is accepted as well, not only the options
    pub allow_text: bool,
}

/// An option of a question. The label is shown, the value is the answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub value: String,
}

impl Choice {
    /// `label<TAB>value`, or just the text for both
    pub fn parse(line: &str) -> Self {
        match line.split_once('\t') {
            Some((label, value)) => Self {
                label: label.into(),
                value: value.into(),
            },
            None => Self {
                label: line.into(),
                value: line.into(),
            },
        }
    }

    /// Whether it's the given default, by value or by label
    pub fn is(&self, default: &str) -> bool {
        self.value == default || self.label == default
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MenuReply {
    /// One answer for each question, in order
    Answered(Vec<AnswerValue>),
    /// Escape, hiding the window, or another menu took its place
    Cancelled,
    TimedOut,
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
