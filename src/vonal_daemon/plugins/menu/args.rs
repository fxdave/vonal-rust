//! The arguments of `vonalc menu`, and what it prints

use serde_json::{Map, Number, Value};

use super::request::{
    AnswerValue, Choice, Form, MenuAction, MenuReply, MenuRequest, Question, QuestionKind,
    Shortcut, ACTION_EXIT_CODE, MAX_ACTIONS,
};
use crate::common::PluginOutput;

pub const USAGE: &str = "\
Usage: vonalc menu [OPTIONS] [ITEM ...]
       vonalc menu --json < questions.json

Asks the user in vonal's window and prints the answer.
Items are read from stdin (one per line), or given as arguments.
Write `label<TAB>value` to show the label and print the value.

Options:
  -p, --prompt TEXT     the question, shown in the search bar
  --multi               pick several items, printed one per line
  --text                typed text is accepted too, not only the items
                        (without items, it simply asks for some text)
  --password            ask for text, masked
  --number              ask for a number
  --confirm QUESTION    ask yes or no, the answer is the exit code
  --default VALUE       preselected item, or prefilled text
                        (give it more times with --multi)
  --selected-row N      preselect the Nth item, counted from 0
  --required            an empty answer is not accepted
  --index               print the index of the item instead (-1 for typed text)
  --format FORMAT       what is printed for an item: s its value, i its index,
                        d its index from 1, q its value quoted for the shell,
                        f the typed text, F that quoted. E.g. 'i s'
  --timeout SECONDS     cancel the menu after this many seconds
  --json                read a list of questions as JSON from stdin,
                        print the answers as a JSON object (see below)
  --                    the rest are items, even if they start with -
  -h, --help            show this help

Looks, all optional:
  --message TEXT        a line under the search bar
  --image PATH|ICON     a picture above the items
  --active ROWS         items in blue. ROWS are indexes and ranges like
                        rofi's: 0,2 or 5: or -1 (the last) or 2:4
  --urgent ROWS         items in red
  --buttons             the items are buttons side by side, like a dialog's
  --lines N             how many items are shown at once
  --markup              items have Pango markup like <b>, which is removed
  --separator TEXT      items on stdin are split by TEXT, not by lines

Actions, other ways to pick an item:
  --action LABEL[=KEY]  a button on each item, and a key like Alt+d.
                        The first action exits with 10, the second with 11…
  --action =KEY         only a key, without a button

Row options, after an item, like rofi's (`printf` makes \\0 and \\x1f):
  printf 'Music\\0icon\\x1ffolder-music\\x1fdescription\\x1f~/Music\\n'
  icon NAME|PATH        a name of the icon theme, or an SVG or PNG file.
                        Fallbacks are separated by commas.
  description TEXT      dim text after the item, which is searched too
  meta WORDS            hidden words which find the item
  display TEXT          shown instead of the item, which is still printed
  active, urgent true   the item is blue, or red
  nonselectable true    shown, but it can't be picked
  header true           a section title over the items after it
  permanent true        shown whatever is typed
  A line `\\0prompt\\x1fTEXT` sets the prompt, and so do message, active
  and urgent lines.

rofi's dmenu options work too, so rofi scripts can switch to vonal:
  -dmenu -p -mesg -a -u -l -i -sep -format -selected-row -select
  -multi-select -password -markup-rows -no-custom -only-match
  -kb-custom-1 … -kb-custom-19 (exit 10 … 28). Theme and window options
  like -theme-str are refused: vonal's looks are set in its config.

--json reads a list of questions, or an object with them:
  {\"questions\": [...], \"timeout\": 30, \"lines\": 8,
   \"form\": true, \"prompt\": \"Image\", \"message\": \"…\", \"submit\": \"Save\"}
  form: every question on one page as settings, then a submit button.
        Only select, multi and confirm questions.
  question: id, type (select multi text password confirm number), prompt,
        message, image, options, default (a list for multi), selected_row,
        required, text (typed text is accepted too), buttons,
        actions ([\"Edit\", {\"label\": \"Delete\", \"key\": \"Alt+d\"}])
  option: a string like an item, or {\"label\", \"value\", \"icon\",
        \"description\", \"meta\", \"active\", \"urgent\", \"nonselectable\",
        \"permanent\"}, or {\"header\": \"Title\"}
  The answers: {\"id\": answer, ...}, a string, a list of strings for multi,
  a number, or true/false for confirm.

Exit status:
  0      answered (or `yes` to --confirm)
  1      cancelled: Escape, hidden, timed out, replaced by another menu,
         or `no` to --confirm
  2      error, e.g. the daemon is not running or the arguments are wrong
  10-28  picked by an action: the first is 10

Examples:
  printf 'red\\ngreen\\nblue\\n' | vonalc menu --prompt 'Color?'
  vonalc menu -- yes no
  vonalc menu --confirm 'Shut down?' && systemctl poweroff
  name=$(vonalc menu --text --prompt 'Your name?')
  printf 'Files\\0icon\\x1fsystem-file-manager\\n' | vonalc menu
  ls | vonalc menu --action 'Delete=Alt+d' --message 'Alt+d deletes'
";

#[derive(Debug, Default, PartialEq)]
pub struct MenuArgs {
    pub request: MenuRequest,
    /// print the indexes of the picked items
    pub index: bool,
    /// what is printed for each picked item, like rofi's -format
    pub format: Option<String>,
    /// the questions are on stdin, the answers are printed as JSON
    pub json: bool,
    /// `-` was given: the items are the lines of stdin
    pub stdin_items: bool,
    /// splits the items of stdin instead of new lines
    pub separator: Option<String>,
    /// the items have Pango markup, which is removed
    pub markup: bool,
    /// the items in blue
    pub active: Vec<Rows>,
    /// the items in red
    pub urgent: Vec<Rows>,
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Menu(MenuArgs),
    Help,
    /// The items or the questions are on stdin, which wasn't sent yet
    NeedsStdin,
}

/// Parses the arguments after `menu` and stdin, if it was sent.
/// The error is the whole message for stderr.
pub fn parse(args: &[&str], stdin: Option<&str>) -> Result<Parsed, String> {
    let mut menu = match parse_args(args) {
        Ok(Parsed::Menu(menu)) => menu,
        Ok(other) => return Ok(other),
        Err(error) => return Err(format!("vonalc menu: {error}")),
    };

    if menu.json || wants_stdin_items(&menu) {
        let Some(input) = stdin else {
            return Ok(Parsed::NeedsStdin);
        };
        if !menu.json {
            add_stdin_items(&mut menu, input).map_err(|error| format!("vonalc menu: {error}"))?;
        } else if !input.trim().is_empty() {
            let request =
                parse_json(input).map_err(|error| format!("vonalc menu --json: {error}"))?;
            menu.request.questions = request.questions;
            menu.request.timeout = request.timeout.or(menu.request.timeout);
            menu.request.lines = request.lines.or(menu.request.lines);
            menu.request.form = request.form;
        }
    }
    if !menu.json {
        finish_items(&mut menu);
    }

    validate(&menu.request).map_err(|error| format!("vonalc menu: {error}"))?;
    Ok(Parsed::Menu(menu))
}

/// Options of rofi which vonal does anyway: vonal's search ignores case,
/// only the items can be picked without --text, icons are always shown,
/// and stdin is always read to the end
const ALREADY_DONE: &[&str] = &[
    "-dmenu",
    "-i",
    "-case-insensitive",
    "-no-custom",
    "-only-match",
    "-show-icons",
    "-sync",
];
/// Options of rofi about its looks and window. vonal doesn't do them,
/// so they're refused rather than silently dropped.
const LOOKS: &[&str] = &[
    "-theme",
    "-theme-str",
    "-window-title",
    "-w",
    "-config",
    "-no-config",
    "-matching",
    "-ellipsize-mode",
    "-display-columns",
    "-display-column-separator",
    "-ballot-selected-str",
    "-ballot-unselected-str",
    "-font",
    "-location",
    "-width",
    "-icon-theme",
    "-monitor",
    "-m",
    "-no-fixed-num-lines",
    "-keep-right",
    "-normal-window",
];

/// Parses the arguments after `menu`
fn parse_args(args: &[&str]) -> Result<Parsed, String> {
    let mut menu = MenuArgs::default();
    let mut question = Question::default();
    let mut kinds = Vec::new();
    let mut items = Vec::new();
    let mut args = args.iter();

    while let Some(&arg) = args.next() {
        let (name, inline_value) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (arg, None),
        };
        let mut value = || -> Result<String, String> {
            match inline_value {
                Some(value) => Ok(value.to_string()),
                None => args
                    .next()
                    .map(|value| value.to_string())
                    .ok_or(format!("{name} needs a value")),
            }
        };
        let number = |name: &str, value: String| -> Result<usize, String> {
            value
                .trim()
                .parse()
                .map_err(|_| format!("{name} needs a whole number, not \"{value}\""))
        };

        match name {
            "--" => {
                items.extend(args.by_ref().map(|item| item.to_string()));
            }
            "-h" | "--help" => return Ok(Parsed::Help),
            "-p" | "--prompt" => question.prompt = value()?,
            "--multi" | "-multi-select" => kinds.push(QuestionKind::Multi),
            "--text" => question.allow_text = true,
            "--password" | "-password" => kinds.push(QuestionKind::Password),
            "--number" => kinds.push(QuestionKind::Number),
            "--confirm" => {
                kinds.push(QuestionKind::Confirm);
                question.prompt = value()?;
            }
            "--default" | "-select" => question.defaults.push(value()?),
            "--selected-row" | "-selected-row" => {
                question.selected_row = Some(number(name, value()?)?)
            }
            "--required" => question.required = true,
            "--index" => menu.index = true,
            "--format" | "-format" => menu.format = Some(value()?),
            "--json" => menu.json = true,
            "--timeout" => {
                let seconds = value()?;
                menu.request.timeout =
                    Some(seconds.parse().map_err(|_| {
                        format!("--timeout needs whole seconds, not \"{seconds}\"")
                    })?);
            }
            "--message" | "-mesg" => question.message = value()?,
            "--image" => question.image = Some(value()?),
            "--active" | "-a" => menu.active.push(Rows::parse(&value()?)?),
            "--urgent" | "-u" => menu.urgent.push(Rows::parse(&value()?)?),
            "--buttons" => question.buttons = true,
            "--lines" | "-l" => menu.request.lines = Some(number(name, value()?)?.max(1)),
            "--markup" | "-markup-rows" => menu.markup = true,
            "--separator" | "-sep" => menu.separator = Some(value()?).filter(|sep| !sep.is_empty()),
            "--action" => {
                let action = parse_action(&value()?)?;
                let slot = question.actions.len();
                set_action(&mut question.actions, slot, action)?;
            }
            option if option.starts_with("-kb-custom-") => {
                let slot = option["-kb-custom-".len()..]
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=MAX_ACTIONS).contains(n))
                    .ok_or(format!("{option}: the number can be 1 to {MAX_ACTIONS}"))?;
                // rofi's key names, like `Alt+1` or `Control+Return`
                let shortcut = Shortcut::parse(&value()?)?;
                let action = MenuAction {
                    label: String::new(),
                    shortcut: Some(shortcut),
                };
                set_action(&mut question.actions, slot - 1, action)?;
            }
            option if ALREADY_DONE.contains(&option) => {}
            option if LOOKS.contains(&option) => {
                return Err(format!(
                    "{option} is a rofi option vonal doesn't support. \
                     vonal's looks are set in ~/.config/vonal/config.toml"
                ));
            }
            option if option.starts_with('-') && option.len() > 1 => {
                return Err(format!("unknown option {option}, see `vonalc menu --help`"));
            }
            "-" => menu.stdin_items = true,
            item => items.push(item.to_string()),
        }
    }

    kinds.dedup();
    if kinds.len() > 1 {
        return Err("--multi, --password, --number and --confirm can't be used together".into());
    }
    question.kind = match kinds.first() {
        Some(kind) => *kind,
        None if question.allow_text && items.is_empty() && !menu.stdin_items => QuestionKind::Text,
        None => QuestionKind::Select,
    };
    if question.kind == QuestionKind::Confirm {
        // only Yes or No can answer it, so `--confirm … && rm` is safe
        if question.allow_text || !items.is_empty() || menu.stdin_items {
            return Err("--confirm takes no items and no --text".into());
        }
        question.options = confirm_options();
    }
    question
        .options
        .extend(items.iter().map(|item| Choice::parse(item)));

    if menu.json {
        if question != Question::default() || has_looks(&menu) {
            return Err(
                "--json takes the questions from stdin, only --timeout and --lines can be added"
                    .into(),
            );
        }
    } else {
        menu.request.questions.push(question);
    }
    Ok(Parsed::Menu(menu))
}

fn has_looks(menu: &MenuArgs) -> bool {
    menu.index
        || menu.format.is_some()
        || menu.markup
        || menu.separator.is_some()
        || !menu.active.is_empty()
        || !menu.urgent.is_empty()
}

fn confirm_options() -> Vec<Choice> {
    vec![Choice::parse("Yes\tyes"), Choice::parse("No\tno")]
}

/// `LABEL`, `LABEL=KEY` or `=KEY`
fn parse_action(text: &str) -> Result<MenuAction, String> {
    let (label, key) = match text.rsplit_once('=') {
        Some((label, key)) => (label, Some(key)),
        None => (text, None),
    };
    let shortcut = key.map(Shortcut::parse).transpose()?;
    if label.is_empty() && shortcut.is_none() {
        return Err("--action needs a label, a key, or both: LABEL=KEY".into());
    }
    Ok(MenuAction {
        label: label.into(),
        shortcut,
    })
}

fn set_action(
    actions: &mut Vec<Option<MenuAction>>,
    slot: usize,
    action: MenuAction,
) -> Result<(), String> {
    if slot >= MAX_ACTIONS {
        return Err(format!("there can be at most {MAX_ACTIONS} actions"));
    }
    if actions.len() <= slot {
        actions.resize(slot + 1, None);
    }
    actions[slot] = Some(action);
    Ok(())
}

/// Indexes and ranges of rows, like rofi's `-a`: `5`, `-1` (the last),
/// `2:4` (2 and 3), `-3:` (the last 3), `7-10` (7 to 10), separated by
/// commas
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rows(Vec<(Option<i64>, Option<i64>)>);

impl Rows {
    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = || format!("\"{text}\" is not a list of rows like 0,2 or 5: or -1");
        let number = |text: &str| -> Result<Option<i64>, String> {
            match text.trim() {
                "" => Ok(None),
                text => text.parse().map(Some).map_err(|_| bad()),
            }
        };
        let mut ranges = Vec::new();
        for part in text.split(',').map(str::trim).filter(|part| !part.is_empty()) {
            let range = if let Some((start, end)) = part.split_once(':') {
                (number(start)?, number(end)?)
            } else if let Some((start, end)) = part
                .split_once('-')
                .filter(|(start, end)| !start.is_empty() && !end.is_empty())
            {
                // the old notation, the end is in it
                let (start, end) = (number(start)?.ok_or_else(bad)?, number(end)?.ok_or_else(bad)?);
                (Some(start), Some(end + 1))
            } else {
                let index = number(part)?.ok_or_else(bad)?;
                // `-1` is up to the end
                (Some(index), Some(if index == -1 { i64::MAX } else { index + 1 }))
            };
            ranges.push(range);
        }
        if ranges.is_empty() {
            return Err(bad());
        }
        Ok(Self(ranges))
    }

    /// Whether the `index`th of `count` rows is in it
    pub fn contains(&self, index: usize, count: usize) -> bool {
        let count = count as i64;
        let resolve = |at: i64| if at < 0 { count + at } else { at.min(count) };
        self.0.iter().any(|(start, end)| {
            let start = resolve(start.unwrap_or(0));
            let end = resolve(end.unwrap_or(count));
            (start..end).contains(&(index as i64))
        })
    }
}

/// Whether the items of the question are still to be read from stdin
/// Only a select without items reads them from stdin, like dmenu, or any
/// question given `-`. So `--text` in a `while read` loop doesn't take the
/// loop's input.
fn wants_stdin_items(args: &MenuArgs) -> bool {
    match args.request.questions.as_slice() {
        [question] => {
            args.stdin_items
                || (question.options.is_empty()
                    && matches!(question.kind, QuestionKind::Select | QuestionKind::Multi))
        }
        _ => false,
    }
}

/// Adds the lines of stdin as items. Lines like rofi's `\0prompt\x1fText`
/// set the question instead.
fn add_stdin_items(args: &mut MenuArgs, input: &str) -> Result<(), String> {
    let separator = args.separator.clone();
    let Some(question) = args.request.questions.first_mut() else {
        return Ok(());
    };
    let items: Vec<&str> = match &separator {
        Some(separator) => input
            .trim_end_matches(['\n', '\r'])
            .split(separator.as_str())
            .collect(),
        None => input.lines().map(|line| line.trim_end_matches('\r')).collect(),
    };
    for item in items.into_iter().filter(|item| !item.is_empty()) {
        match item.strip_prefix('\0') {
            Some(option) => {
                let (key, value) = option.split_once('\x1f').unwrap_or((option, ""));
                match key {
                    "prompt" => question.prompt = value.into(),
                    "message" => question.message = value.into(),
                    "active" => args.active.push(Rows::parse(value)?),
                    "urgent" => args.urgent.push(Rows::parse(value)?),
                    "markup-rows" => args.markup = value == "true",
                    // the rest are about rofi's script mode or its looks
                    _ => {}
                }
            }
            None => question.options.push(Choice::parse(item)),
        }
    }
    // `--text` with items piped in is a select that accepts typed text
    if question.kind == QuestionKind::Text && !question.options.is_empty() {
        question.kind = QuestionKind::Select;
    }
    Ok(())
}

/// Marks the active and urgent items, and removes their markup
fn finish_items(args: &mut MenuArgs) {
    let Some(question) = args.request.questions.first_mut() else {
        return;
    };
    let count = question.options.len();
    for (index, option) in question.options.iter_mut().enumerate() {
        if args.active.iter().any(|rows| rows.contains(index, count)) {
            option.active = true;
        }
        if args.urgent.iter().any(|rows| rows.contains(index, count)) {
            option.urgent = true;
        }
        if args.markup {
            option.label = strip_markup(&option.label);
            option.description = strip_markup(&option.description);
        }
    }
}

/// The text of Pango markup, without its tags
pub fn strip_markup(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => plain.push(c),
            _ => {}
        }
    }
    plain
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Checks the request before it's asked
fn validate(request: &MenuRequest) -> Result<(), String> {
    if request.questions.is_empty() {
        return Err("there's no question to ask".into());
    }
    for question in &request.questions {
        let needs_options = matches!(question.kind, QuestionKind::Select | QuestionKind::Multi);
        let selectable = question.options.iter().any(Choice::is_selectable);
        if needs_options && !selectable && !question.allow_text {
            return Err(format!(
                "{}has no items. Give them on stdin or as arguments, or use --text",
                describe(question)
            ));
        }
        let choices = matches!(
            question.kind,
            QuestionKind::Select | QuestionKind::Multi | QuestionKind::Confirm
        );
        if question.buttons || request.form.is_some() {
            let what = match request.form {
                Some(_) => "in a form",
                None => "with --buttons",
            };
            if !choices {
                return Err(format!(
                    "{}can't be {what}, only select, multi and confirm questions",
                    describe(question)
                ));
            }
            if question.allow_text {
                return Err(format!("{}can't accept typed text {what}", describe(question)));
            }
        }
        if question.actions.iter().any(Option::is_some) {
            if question.kind == QuestionKind::Confirm {
                return Err(format!("{}is a confirm, it can't have actions", describe(question)));
            }
            if question.buttons || request.form.is_some() {
                return Err(format!(
                    "{}can't have actions with buttons or in a form",
                    describe(question)
                ));
            }
        }
    }
    Ok(())
}

fn describe(question: &Question) -> String {
    if question.id.is_empty() {
        "the menu ".into()
    } else {
        format!("question \"{}\" ", question.id)
    }
}

/// Reads the questions of `--json`.
///
/// Either a list of questions, or `{"timeout": 30, "questions": [...]}`.
fn parse_json(text: &str) -> Result<MenuRequest, String> {
    let spec: Value =
        serde_json::from_str(text).map_err(|error| format!("invalid JSON: {error}"))?;
    let empty = Map::new();
    let (questions, object) = match &spec {
        Value::Array(questions) => (questions, &empty),
        Value::Object(object) => (
            object
                .get("questions")
                .and_then(Value::as_array)
                .ok_or("the object needs a \"questions\" list")?,
            object,
        ),
        _ => return Err("expected a list of questions".into()),
    };
    let string = |field: &str| -> Result<String, String> {
        match object.get(field) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(text)) => Ok(text.clone()),
            Some(_) => Err(format!("\"{field}\" must be a string")),
        }
    };
    let whole = |field: &str| -> Result<Option<u64>, String> {
        match object.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => Ok(Some(
                value
                    .as_u64()
                    .ok_or(format!("\"{field}\" must be a whole number"))?,
            )),
        }
    };

    let form = match object.get("form") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => None,
        Some(Value::Bool(true)) => Some(Form {
            prompt: string("prompt")?,
            message: string("message")?,
            submit: Some(string("submit")?)
                .filter(|submit| !submit.is_empty())
                .unwrap_or_else(|| "Done".into()),
        }),
        Some(_) => return Err("\"form\" must be true or false".into()),
    };

    let mut ids = Vec::new();
    let questions = questions
        .iter()
        .enumerate()
        .map(|(index, question)| {
            let question = parse_json_question(index, question)?;
            if ids.contains(&question.id) {
                return Err(format!("the id \"{}\" is used twice", question.id));
            }
            ids.push(question.id.clone());
            Ok(question)
        })
        .collect::<Result<Vec<_>, String>>()?;

    Ok(MenuRequest {
        questions,
        timeout: whole("timeout")?,
        lines: whole("lines")?.map(|lines| (lines as usize).max(1)),
        form,
    })
}

fn parse_json_question(index: usize, spec: &Value) -> Result<Question, String> {
    let object = spec
        .as_object()
        .ok_or(format!("question {index} must be an object"))?;
    let at = |field: &str| format!("question {index}: \"{field}\"");
    let string = |field: &str| -> Result<Option<String>, String> {
        match object.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.clone())),
            Some(_) => Err(format!("{} must be a string", at(field))),
        }
    };
    let boolean = |field: &str| -> Result<bool, String> {
        match object.get(field) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(value)) => Ok(*value),
            Some(_) => Err(format!("{} must be true or false", at(field))),
        }
    };

    let options = match object.get("options") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(options)) => options
            .iter()
            .map(|option| match option {
                Value::String(text) => Ok(Choice::parse(text)),
                Value::Object(option) => json_option(option)
                    .map_err(|error| format!("{}: {error}", at("options"))),
                other => Ok(Choice::parse(&plain_text(other))),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(format!("{} must be a list", at("options"))),
    };

    let kind = match string("type")?.as_deref() {
        None if options.is_empty() => QuestionKind::Text,
        None | Some("select") => QuestionKind::Select,
        Some("multi") => QuestionKind::Multi,
        Some("text") => QuestionKind::Text,
        Some("password") => QuestionKind::Password,
        Some("confirm") => QuestionKind::Confirm,
        Some("number") => QuestionKind::Number,
        Some(other) => {
            return Err(format!(
                "{} is \"{other}\", it can be select, multi, text, password, confirm or number",
                at("type")
            ))
        }
    };

    let defaults = match object.get("default") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(values)) => values.iter().map(plain_text).collect(),
        Some(Value::Bool(value)) => vec![if *value { "yes" } else { "no" }.into()],
        Some(value) => vec![plain_text(value)],
    };

    let mut actions = Vec::new();
    match object.get("actions") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for (slot, action) in list.iter().enumerate() {
                let action = match action {
                    Value::String(label) => MenuAction {
                        label: label.clone(),
                        shortcut: None,
                    },
                    Value::Object(action) => {
                        let text = |field| action.get(field).and_then(Value::as_str);
                        MenuAction {
                            label: text("label").unwrap_or_default().into(),
                            shortcut: text("key")
                                .map(Shortcut::parse)
                                .transpose()
                                .map_err(|error| format!("{}: {error}", at("actions")))?,
                        }
                    }
                    _ => return Err(format!("{} must be strings or objects", at("actions"))),
                };
                if action.label.is_empty() && action.shortcut.is_none() {
                    return Err(format!("{} need a \"label\" or a \"key\"", at("actions")));
                }
                set_action(&mut actions, slot, action)
                    .map_err(|error| format!("{}: {error}", at("actions")))?;
            }
        }
        Some(_) => return Err(format!("{} must be a list", at("actions"))),
    }

    let selected_row = match object.get("selected_row") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .ok_or(format!("{} must be a whole number", at("selected_row")))?
                as usize,
        ),
    };

    let allow_text = boolean("text")?;
    // only Yes or No can answer it
    if kind == QuestionKind::Confirm && allow_text {
        return Err(format!("{} can't be used with a confirm question", at("text")));
    }
    Ok(Question {
        id: string("id")?.unwrap_or_else(|| index.to_string()),
        prompt: string("prompt")?.unwrap_or_default(),
        message: string("message")?.unwrap_or_default(),
        image: string("image")?.filter(|image| !image.is_empty()),
        options: if kind == QuestionKind::Confirm {
            confirm_options()
        } else {
            options
        },
        kind,
        defaults,
        selected_row,
        required: boolean("required")?,
        allow_text,
        buttons: boolean("buttons")?,
        actions,
    })
}

/// An option given as an object
fn json_option(option: &Map<String, Value>) -> Result<Choice, String> {
    let text = |field| option.get(field).and_then(Value::as_str);
    if let Some(header) = text("header") {
        return Ok(Choice {
            label: header.into(),
            value: header.into(),
            header: true,
            ..Default::default()
        });
    }
    let value = text("value").or(text("label"));
    let label = text("label").or(value);
    let (Some(label), Some(value)) = (label, value) else {
        return Err("an option needs a \"label\" or a \"value\"".into());
    };
    let mut choice = Choice {
        label: label.into(),
        value: value.into(),
        ..Default::default()
    };
    for (key, field) in option {
        let value = match field {
            Value::String(text) => text.clone(),
            Value::Bool(yes) => yes.to_string(),
            Value::Null => continue,
            other => other.to_string(),
        };
        if !matches!(key.as_str(), "label" | "value" | "display") {
            choice.set(key, &value);
        }
    }
    Ok(choice)
}

/// A JSON value as text, without the quotes of strings
fn plain_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// What `vonalc menu` prints, and its exit code
pub fn format_reply(args: &MenuArgs, reply: MenuReply) -> PluginOutput {
    let (answers, action, query) = match reply {
        MenuReply::Answered {
            answers,
            action,
            query,
        } => (answers, action, query),
        MenuReply::Cancelled | MenuReply::TimedOut => return PluginOutput::cancelled(),
    };
    let exit_code = action.map_or(0, |action| ACTION_EXIT_CODE + action as u8);

    if args.json {
        let mut object = Map::new();
        for (question, answer) in args.request.questions.iter().zip(answers) {
            object.insert(question.id.clone(), json_answer(question.kind, answer));
        }
        return PluginOutput {
            stdout: format!("{}\n", Value::Object(object)),
            exit_code,
            ..Default::default()
        };
    }

    // --index is only for items, --format for typed text too
    let (format, text_format) = match (&args.format, args.index) {
        (Some(format), _) => (format.as_str(), format.as_str()),
        (None, true) => ("i", "s"),
        (None, false) => ("s", "s"),
    };
    match answers.into_iter().next() {
        Some(AnswerValue::Bool(true)) => PluginOutput::exit(0),
        Some(AnswerValue::Bool(false)) | None => PluginOutput::cancelled(),
        Some(answer) => PluginOutput {
            stdout: text_answer(answer, format, text_format, &query),
            exit_code,
            ..Default::default()
        },
    }
}

fn text_answer(answer: AnswerValue, format: &str, text_format: &str, query: &str) -> String {
    let typed = |value: &str| format!("{}\n", format_pick(text_format, value, None, query));
    match answer {
        AnswerValue::Picked(picks) => picks
            .into_iter()
            .map(|pick| format!("{}\n", format_pick(format, &pick.value, pick.index, query)))
            .collect(),
        AnswerValue::Text(text) => typed(&text),
        AnswerValue::Number(number) => typed(&json_number(number).to_string()),
        AnswerValue::Bool(yes) => typed(if yes { "yes" } else { "no" }),
    }
}

/// Like rofi's -format: `s` the value, `i` the index (-1 for typed text),
/// `d` the index from 1 (0 for typed text), `q` the value quoted, `f` the
/// typed text, `F` that quoted. The rest is printed as it is.
fn format_pick(format: &str, value: &str, index: Option<usize>, query: &str) -> String {
    let mut line = String::new();
    for c in format.chars() {
        match c {
            's' | 'p' => line.push_str(value),
            'i' => line.push_str(&index.map_or("-1".into(), |i| i.to_string())),
            'd' => line.push_str(&index.map_or("0".into(), |i| (i + 1).to_string())),
            'q' => line.push_str(&shell_quote(value)),
            'f' => line.push_str(query),
            'F' => line.push_str(&shell_quote(query)),
            c => line.push(c),
        }
    }
    line
}

/// `'text'`, for the shell
fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn json_answer(kind: QuestionKind, answer: AnswerValue) -> Value {
    match answer {
        AnswerValue::Picked(picks) if kind == QuestionKind::Multi => Value::Array(
            picks
                .into_iter()
                .map(|pick| Value::String(pick.value))
                .collect(),
        ),
        AnswerValue::Picked(picks) => picks
            .into_iter()
            .next()
            .map_or(Value::Null, |pick| Value::String(pick.value)),
        AnswerValue::Text(text) => Value::String(text),
        AnswerValue::Bool(yes) => Value::Bool(yes),
        AnswerValue::Number(number) => json_number(number),
    }
}

/// Whole numbers are written without a fraction
fn json_number(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() < 1e15 {
        Value::from(number as i64)
    } else {
        Number::from_f64(number).map_or(Value::Null, Value::Number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        common::{EXIT_CANCELLED, EXIT_ERROR},
        plugins::menu::request::Pick,
    };

    fn menu(args: &[&str]) -> MenuArgs {
        match parse_args(args).unwrap() {
            Parsed::Menu(menu) => menu,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn question(args: &[&str]) -> Question {
        menu(args).request.questions.remove(0)
    }

    fn pick(index: Option<usize>, value: &str) -> Pick {
        Pick {
            index,
            value: value.into(),
        }
    }

    #[test]
    fn text_reads_stdin_only_with_a_dash() {
        assert!(!wants_stdin_items(&menu(&["--text"])));
        assert!(!wants_stdin_items(&menu(&["--text", "--prompt", "Name?"])));
        let with_dash = menu(&["--text", "-"]);
        assert!(wants_stdin_items(&with_dash));
        assert_eq!(with_dash.request.questions[0].kind, QuestionKind::Select);
        assert!(with_dash.request.questions[0].allow_text);
    }

    #[test]
    fn confirm_is_only_yes_or_no() {
        for args in [
            &["--confirm", "Sure?", "--text"][..],
            &["--confirm", "Sure?", "foo"],
            &["--confirm", "Sure?", "-"],
        ] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn plain_select() {
        let question = question(&[]);
        assert_eq!(question.kind, QuestionKind::Select);
        assert!(question.options.is_empty());
        assert!(wants_stdin_items(&menu(&[])));
    }

    #[test]
    fn items_as_arguments() {
        let question = question(&["yes", "--", "--no", "a\tb"]);
        let labels: Vec<_> = question.options.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["yes", "--no", "a"]);
        assert_eq!(question.options[2].value, "b");
        assert!(!wants_stdin_items(&menu(&["yes"])));
    }

    #[test]
    fn options() {
        let menu = menu(&[
            "-p",
            "Color?",
            "--multi",
            "--default=red",
            "--default",
            "blue",
            "--index",
            "--timeout",
            "5",
            "--required",
        ]);
        let question = &menu.request.questions[0];
        assert_eq!(question.prompt, "Color?");
        assert_eq!(question.kind, QuestionKind::Multi);
        assert_eq!(question.defaults, ["red", "blue"]);
        assert!(question.required);
        assert!(menu.index);
        assert_eq!(menu.request.timeout, Some(5));
    }

    #[test]
    fn text_question() {
        let question = question(&["--text", "--prompt", "Name?"]);
        assert_eq!(question.kind, QuestionKind::Text);
        assert!(question.allow_text);

        // items on stdin make it a select which accepts typed text
        let mut args = menu(&["--text"]);
        add_stdin_items(&mut args, "a\r\n\nb\n").unwrap();
        let question = &args.request.questions[0];
        assert_eq!(question.kind, QuestionKind::Select);
        assert_eq!(question.options, [Choice::parse("a"), Choice::parse("b")]);
    }

    #[test]
    fn confirm() {
        let question = question(&["--confirm", "Sure?"]);
        assert_eq!(question.kind, QuestionKind::Confirm);
        assert_eq!(question.prompt, "Sure?");
        assert_eq!(question.options.len(), 2);
        assert!(!wants_stdin_items(&menu(&["--confirm", "Sure?"])));
        assert!(!wants_stdin_items(&menu(&["--password"])));
        assert!(wants_stdin_items(&menu(&["--multi"])));
    }

    #[test]
    fn asks_for_stdin_when_needed() {
        assert_eq!(parse(&[], None), Ok(Parsed::NeedsStdin));
        assert_eq!(parse(&["--json"], None), Ok(Parsed::NeedsStdin));
        assert_eq!(parse(&["--help"], None), Ok(Parsed::Help));
        assert!(matches!(parse(&["a", "b"], None), Ok(Parsed::Menu(_))));
        assert!(matches!(
            parse(&["--confirm", "Sure?"], None),
            Ok(Parsed::Menu(_))
        ));

        let Ok(Parsed::Menu(menu)) = parse(&["--multi"], Some("a\nb\n")) else {
            panic!("expected a menu");
        };
        assert_eq!(menu.request.questions[0].options.len(), 2);
        let Ok(Parsed::Menu(menu)) = parse(&["--json", "--timeout=3"], Some(r#"[{"id": "a"}]"#))
        else {
            panic!("expected a menu");
        };
        assert_eq!(menu.request.timeout, Some(3));

        // nothing on stdin, or a terminal
        let no_items = "vonalc menu: the menu has no items. \
                        Give them on stdin or as arguments, or use --text";
        assert_eq!(parse(&[], Some("")), Err(no_items.into()));
        assert_eq!(
            parse(&["--json"], Some("")),
            Err("vonalc menu: there's no question to ask".into())
        );
        assert!(parse(&["--json"], Some("nope"))
            .unwrap_err()
            .starts_with("vonalc menu --json: invalid JSON"));
        assert_eq!(
            parse(&["--nope"], None),
            Err("vonalc menu: unknown option --nope, see `vonalc menu --help`".into())
        );
    }

    #[test]
    fn bad_arguments() {
        assert!(parse_args(&["--prompt"]).is_err());
        assert!(parse_args(&["--nope"]).is_err());
        assert!(parse_args(&["--multi", "--password"]).is_err());
        assert!(parse_args(&["--timeout", "soon"]).is_err());
        assert!(parse_args(&["--json", "--multi"]).is_err());
        assert_eq!(parse_args(&["a", "--help"]), Ok(Parsed::Help));
        assert!(validate(&menu(&[]).request).is_err());
        assert!(validate(&menu(&["--text"]).request).is_ok());
        assert!(validate(&menu(&["a"]).request).is_ok());
    }

    #[test]
    fn json_questions() {
        let request = parse_json(
            r#"{"timeout": 30, "questions": [
                {"id": "color", "prompt": "Color?", "options": ["red", {"label": "Blue", "value": "b"}], "default": "red"},
                {"id": "tags", "type": "multi", "options": ["x", "y"], "default": ["x", "y"], "required": true},
                {"id": "name"},
                {"id": "ok", "type": "confirm", "default": false},
                {"type": "number", "default": 3}
            ]}"#,
        )
        .unwrap();
        assert_eq!(request.timeout, Some(30));
        let [color, tags, name, ok, number] = request.questions.as_slice() else {
            panic!("expected 5 questions");
        };
        assert_eq!(color.kind, QuestionKind::Select);
        assert_eq!(color.options[1], Choice::parse("Blue\tb"));
        assert_eq!(color.defaults, ["red"]);
        assert_eq!(tags.kind, QuestionKind::Multi);
        assert!(tags.required);
        assert_eq!(tags.defaults, ["x", "y"]);
        assert_eq!(name.kind, QuestionKind::Text);
        assert_eq!(ok.kind, QuestionKind::Confirm);
        assert_eq!(ok.defaults, ["no"]);
        assert_eq!(number.kind, QuestionKind::Number);
        assert_eq!(number.id, "4");
        assert_eq!(number.defaults, ["3"]);

        // a plain list works too
        assert_eq!(parse_json(r#"[{"id": "a"}]"#).unwrap().questions.len(), 1);
    }

    #[test]
    fn bad_json() {
        assert!(parse_json("nope").is_err());
        assert!(parse_json(r#"{"questions": 3}"#).is_err());
        assert!(parse_json(r#"[{"type": "date"}]"#).is_err());
        assert!(parse_json(r#"[{"id": "a"}, {"id": "a"}]"#).is_err());
        assert!(parse_json(r#"[{"prompt": 1}]"#).is_err());
        assert!(validate(&parse_json(r#"[{"type": "multi"}]"#).unwrap()).is_err());
        assert!(validate(&parse_json("[]").unwrap()).is_err());
    }

    #[test]
    fn simple_answers() {
        let args = menu(&["--multi"]);
        let reply = MenuReply::answered(vec![AnswerValue::Picked(vec![
            pick(Some(0), "red"),
            pick(None, "pink"),
        ])]);
        assert_eq!(format_reply(&args, reply.clone()).stdout, "red\npink\n");
        let args = menu(&["--multi", "--index"]);
        assert_eq!(format_reply(&args, reply).stdout, "0\n-1\n");

        let text = MenuReply::answered(vec![AnswerValue::Text("hi there".into())]);
        assert_eq!(format_reply(&args, text).stdout, "hi there\n");
        let number = MenuReply::answered(vec![AnswerValue::Number(2.5)]);
        assert_eq!(format_reply(&args, number).stdout, "2.5\n");
        let number = MenuReply::answered(vec![AnswerValue::Number(3.0)]);
        assert_eq!(format_reply(&args, number).stdout, "3\n");
    }

    #[test]
    fn exit_codes() {
        let args = menu(&["--confirm", "Sure?"]);
        let yes = format_reply(&args, MenuReply::answered(vec![AnswerValue::Bool(true)]));
        assert_eq!((yes.stdout.as_str(), yes.exit_code), ("", 0));
        let no = format_reply(&args, MenuReply::answered(vec![AnswerValue::Bool(false)]));
        assert_eq!(no.exit_code, 1);
        assert_eq!(
            format_reply(&args, MenuReply::Cancelled),
            PluginOutput::exit(EXIT_CANCELLED)
        );
        assert_eq!(
            format_reply(&args, MenuReply::TimedOut),
            PluginOutput::exit(EXIT_CANCELLED)
        );
        assert_eq!(PluginOutput::error("vonalc: broken").stderr, "vonalc: broken\n");
        assert_eq!(PluginOutput::error("vonalc: broken").exit_code, EXIT_ERROR);
    }

    #[test]
    fn json_answers() {
        let mut args = menu(&["--json"]);
        args.request = parse_json(
            r#"[{"id": "color", "options": ["red"]}, {"id": "tags", "type": "multi", "options": ["x"]},
                {"id": "name"}, {"id": "ok", "type": "confirm"}, {"id": "n", "type": "number"},
                {"id": "none", "type": "multi", "options": ["x"]}]"#,
        )
        .unwrap();
        let reply = MenuReply::answered(vec![
            AnswerValue::Picked(vec![pick(Some(0), "red")]),
            AnswerValue::Picked(vec![pick(Some(0), "x"), pick(None, "z")]),
            AnswerValue::Text("Bob \"B\"".into()),
            AnswerValue::Bool(false),
            AnswerValue::Number(42.0),
            AnswerValue::Picked(vec![]),
        ]);
        let output = format_reply(&args, reply);
        assert_eq!(output.exit_code, 0);
        assert_eq!(
            output.stdout,
            "{\"color\":\"red\",\"tags\":[\"x\",\"z\"],\"name\":\"Bob \\\"B\\\"\",\"ok\":false,\"n\":42,\"none\":[]}\n"
        );
    }

    fn parsed(args: &[&str], stdin: &str) -> MenuArgs {
        match parse(args, Some(stdin)) {
            Ok(Parsed::Menu(menu)) => menu,
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn looks() {
        let menu = menu(&[
            "--message", "Pick one", "--image", "~/a.png", "--buttons", "--lines", "4",
            "--markup", "--separator", "|", "--selected-row", "2", "--active", "0,2", "--urgent=-1",
        ]);
        let question = &menu.request.questions[0];
        assert_eq!(question.message, "Pick one");
        assert_eq!(question.image.as_deref(), Some("~/a.png"));
        assert!(question.buttons);
        assert_eq!(question.selected_row, Some(2));
        assert_eq!(menu.request.lines, Some(4));
        assert!(menu.markup);
        assert_eq!(menu.separator.as_deref(), Some("|"));
        assert_eq!(menu.active, [Rows::parse("0,2").unwrap()]);
        assert_eq!(menu.urgent, [Rows::parse("-1").unwrap()]);
        assert!(parse_args(&["--lines", "many"]).is_err());
        assert!(parse_args(&["--active", "x"]).is_err());
    }

    #[test]
    fn rofi_options() {
        let menu = menu(&[
            "-dmenu", "-i", "-p", "Run", "-mesg", "Hi", "-a", "1", "-u", "0", "-l", "3",
            "-sep", ",", "-format", "i s", "-selected-row", "1", "-select", "b",
            "-multi-select", "-markup-rows", "-no-custom", "-only-match", "-kb-custom-2",
            "Alt+2",
        ]);
        let question = &menu.request.questions[0];
        assert_eq!(question.prompt, "Run");
        assert_eq!(question.message, "Hi");
        assert_eq!(question.kind, QuestionKind::Multi);
        assert_eq!(question.defaults, ["b"]);
        assert_eq!(question.selected_row, Some(1));
        assert_eq!(menu.request.lines, Some(3));
        assert_eq!(menu.format.as_deref(), Some("i s"));
        assert_eq!(menu.separator.as_deref(), Some(","));
        assert!(menu.markup);
        // -kb-custom-2 is the second action: exit code 11
        assert_eq!(question.actions.len(), 2);
        assert!(question.actions[0].is_none());
        let action = question.actions[1].as_ref().unwrap();
        assert_eq!(action.label, "");
        assert_eq!(action.shortcut, Some(Shortcut::parse("Alt+2").unwrap()));
        assert_eq!(super::tests::question(&["-password"]).kind, QuestionKind::Password);

        assert!(parse_args(&["-kb-custom-0", "Alt+1"]).is_err());
        assert!(parse_args(&["-kb-custom-20", "Alt+1"]).is_err());
        assert!(parse_args(&["-kb-custom-1", "Hyper+1"]).is_err());
        for looks in [&["-theme-str", "window { width: 50%; }"][..], &["-theme", "x"], &["-keep-right"]] {
            let error = parse_args(looks).unwrap_err();
            assert!(error.contains("vonal doesn't support"), "{error}");
        }
        assert!(parse_args(&["-nope"]).is_err());
    }

    #[test]
    fn actions() {
        let question = question(&["--action", "Delete=Alt+d", "--action=Edit", "--action", "=Ctrl+Return"]);
        let actions: Vec<_> = question
            .actions
            .iter()
            .map(|action| {
                let action = action.as_ref().unwrap();
                (action.label.as_str(), action.shortcut.map(|s| s.to_string()))
            })
            .collect();
        assert_eq!(
            actions,
            [
                ("Delete", Some("Alt+d".to_string())),
                ("Edit", None),
                ("", Some("Ctrl+Enter".to_string())),
            ]
        );
        assert!(parse_args(&["--action", "Delete=d"]).is_err());
        assert!(parse_args(&["--action", "="]).is_err());
        let too_many: Vec<&str> = (0..20).flat_map(|_| ["--action", "x"]).collect();
        assert!(parse_args(&too_many).is_err());

        // a confirm or buttons can't have actions
        let confirm = parse(&["--confirm", "Sure?", "--action", "x"], None);
        assert!(confirm.unwrap_err().contains("confirm"));
        assert!(parse(&["--buttons", "--action", "x", "a"], None).is_err());
        assert!(parse(&["--action", "x", "a"], None).is_ok());
    }

    #[test]
    fn rows_like_rofi() {
        let rows = |text: &str, count| {
            let rows = Rows::parse(text).unwrap();
            (0..count).filter(|&i| rows.contains(i, count)).collect::<Vec<_>>()
        };
        assert_eq!(rows("5", 10), [5]);
        assert_eq!(rows("-1", 10), [9]);
        assert_eq!(rows("-2", 10), [8]);
        assert_eq!(rows("-3:", 10), [7, 8, 9]);
        assert_eq!(rows("7:9", 10), [7, 8]);
        assert_eq!(rows(":2", 10), [0, 1]);
        assert_eq!(rows("7-9", 10), [7, 8, 9]);
        assert_eq!(rows("2,0,-9", 10), [0, 1, 2]);
        assert_eq!(rows("12", 10), Vec::<usize>::new());
        assert!(Rows::parse("").is_err());
        assert!(Rows::parse("a").is_err());
        assert!(Rows::parse("1:b").is_err());
    }

    #[test]
    fn stdin_items_with_rofi_lines() {
        let menu = parsed(
            &["-a", "0"],
            "\0prompt\x1fWhere?\n\0message\x1fPick a folder\n\0urgent\x1f1\n\0no-custom\x1ftrue\n\
             Home\0icon\x1fuser-home\n<b>Music</b> &amp; more\0icon\x1ffolder-music\n",
        );
        let question = &menu.request.questions[0];
        assert_eq!(question.prompt, "Where?");
        assert_eq!(question.message, "Pick a folder");
        assert_eq!(question.options.len(), 2);
        assert_eq!(question.options[0].icon.as_deref(), Some("user-home"));
        assert!(question.options[0].active && !question.options[0].urgent);
        assert!(question.options[1].urgent);
        // without --markup the markup is shown as it is
        assert_eq!(question.options[1].label, "<b>Music</b> &amp; more");

        let menu = parsed(&["--markup"], "<b>Music</b> &amp; <i>more</i>\n");
        assert_eq!(menu.request.questions[0].options[0].label, "Music & more");
        let menu = parsed(&["-sep", "|"], "a|b\tB|c\n");
        let values: Vec<_> = menu.request.questions[0].options.iter().map(|o| o.value.as_str()).collect();
        assert_eq!(values, ["a", "B", "c"]);

        // only titles: nothing to pick
        assert!(parse(&[], Some("Title\0header\x1ftrue\n")).is_err());
        assert!(parse(&[], Some("\0prompt\x1fx\n")).is_err());
        assert!(parse(&[], Some("\0active\x1fnope\na\n")).is_err());
    }

    #[test]
    fn strips_markup() {
        assert_eq!(strip_markup("<span color='red'>a</span> &lt;b&gt;"), "a <b>");
        assert_eq!(strip_markup("plain"), "plain");
    }

    #[test]
    fn formats_like_rofi() {
        assert_eq!(format_pick("s", "it's", Some(2), "q"), "it's");
        assert_eq!(format_pick("i:d", "x", Some(2), ""), "2:3");
        assert_eq!(format_pick("i:d", "x", None, ""), "-1:0");
        assert_eq!(format_pick("q", "it's", None, ""), r"'it'\''s'");
        assert_eq!(format_pick("f|F", "x", None, "a b"), "a b|'a b'");

        let args = menu(&["--format", "d s"]);
        let reply = MenuReply::answered(vec![AnswerValue::Picked(vec![pick(Some(0), "red")])]);
        assert_eq!(format_reply(&args, reply).stdout, "1 red\n");
        let typed = MenuReply::answered(vec![AnswerValue::Text("hi".into())]);
        assert_eq!(format_reply(&args, typed).stdout, "0 hi\n");
    }

    #[test]
    fn actions_exit_with_their_code() {
        let args = menu(&["--action", "Delete", "a"]);
        let reply = MenuReply::Answered {
            answers: vec![AnswerValue::Picked(vec![pick(Some(0), "a")])],
            action: Some(3),
            query: String::new(),
        };
        let output = format_reply(&args, reply.clone());
        assert_eq!((output.stdout.as_str(), output.exit_code), ("a\n", 13));

        let mut args = menu(&["--json"]);
        args.request = parse_json(r#"[{"id": "f", "options": ["a"], "actions": ["Delete"]}]"#).unwrap();
        let output = format_reply(&args, reply);
        assert_eq!((output.stdout.as_str(), output.exit_code), ("{\"f\":\"a\"}\n", 13));
    }

    #[test]
    fn json_looks() {
        let request = parse_json(
            r#"{"lines": 5, "questions": [{
                "id": "dir", "message": "Where?", "image": "folder", "selected_row": 2,
                "actions": ["Edit", {"label": "Delete", "key": "Alt+d"}, {"key": "F2"}],
                "options": [
                    {"header": "Places"},
                    {"label": "Home", "value": "~", "icon": "user-home", "description": "your files",
                     "meta": "house", "active": true, "urgent": false, "permanent": true},
                    {"label": "Trash", "nonselectable": true},
                    "Music\u0000icon\u001ffolder-music"
                ]}]}"#,
        )
        .unwrap();
        assert_eq!(request.lines, Some(5));
        assert!(request.form.is_none());
        let question = &request.questions[0];
        assert_eq!(question.message, "Where?");
        assert_eq!(question.image.as_deref(), Some("folder"));
        assert_eq!(question.selected_row, Some(2));
        assert_eq!(question.actions.len(), 3);
        assert_eq!(question.actions[0].as_ref().unwrap().label, "Edit");
        assert_eq!(question.actions[2].as_ref().unwrap().shortcut.unwrap().key, egui::Key::F2);
        let [places, home, trash, music] = question.options.as_slice() else {
            panic!("expected 4 options");
        };
        assert!(places.header && places.label == "Places");
        assert_eq!((home.label.as_str(), home.value.as_str()), ("Home", "~"));
        assert_eq!(home.icon.as_deref(), Some("user-home"));
        assert_eq!(home.description, "your files");
        assert_eq!(home.meta, "house");
        assert!(home.active && !home.urgent && home.permanent);
        assert!(trash.nonselectable);
        assert_eq!(music.icon.as_deref(), Some("folder-music"));

        assert!(parse_json(r#"[{"options": ["a"], "actions": [{"key": "d"}]}]"#).is_err());
        assert!(parse_json(r#"[{"options": ["a"], "actions": [{}]}]"#).is_err());
        assert!(parse_json(r#"[{"options": [{"icon": "x"}]}]"#).is_err());
        assert!(parse_json(r#"[{"selected_row": "first"}]"#).is_err());
        assert!(parse_json(r#"{"lines": -1, "questions": []}"#).is_err());
    }

    #[test]
    fn json_forms() {
        let request = parse_json(
            r#"{"form": true, "prompt": "Image", "message": "Its settings", "submit": "Save",
                "questions": [
                  {"id": "theme", "prompt": "Theme", "options": ["Dark", "Light"], "default": "Light"},
                  {"id": "show", "prompt": "Show", "type": "multi", "options": ["Title", "Grid"]},
                  {"id": "png", "prompt": "PNG", "type": "confirm"}
                ]}"#,
        )
        .unwrap();
        let form = request.form.as_ref().unwrap();
        assert_eq!((form.prompt.as_str(), form.message.as_str(), form.submit.as_str()), ("Image", "Its settings", "Save"));
        assert!(validate(&request).is_ok());
        let plain = parse_json(r#"{"form": true, "questions": [{"options": ["a"]}]}"#).unwrap();
        assert_eq!(plain.form.unwrap().submit, "Done");

        // a form has only buttons
        let text = parse_json(r#"{"form": true, "questions": [{"id": "name"}]}"#).unwrap();
        assert!(validate(&text).unwrap_err().contains("in a form"));
        let typed = parse_json(r#"{"form": true, "questions": [{"options": ["a"], "text": true}]}"#).unwrap();
        assert!(validate(&typed).is_err());
        let acts = parse_json(r#"{"form": true, "questions": [{"options": ["a"], "actions": ["x"]}]}"#).unwrap();
        assert!(validate(&acts).is_err());
        assert!(parse_json(r#"{"form": 1, "questions": []}"#).is_err());
        // buttons too
        let buttons = parse_json(r#"[{"type": "number", "buttons": true}]"#).unwrap();
        assert!(validate(&buttons).unwrap_err().contains("with --buttons"));
    }

    #[test]
    fn json_takes_only_the_request_options() {
        for args in [&["--json", "--message", "x"][..], &["--json", "--index"], &["--json", "-a", "1"]] {
            assert!(parse_args(args).is_err(), "{args:?}");
        }
        assert!(parse_args(&["--json", "--lines", "3", "--timeout", "2"]).is_ok());
        let Ok(Parsed::Menu(menu)) = parse(&["--json", "--lines=3"], Some(r#"{"lines": 7, "questions": [{"id": "a"}]}"#)) else {
            panic!("expected a menu");
        };
        assert_eq!(menu.request.lines, Some(7));
    }

    #[test]
    fn help_shows_every_option() {
        for option in [
            "--message", "--image", "--active", "--urgent", "--buttons", "--lines", "--markup",
            "--separator", "--action", "--format", "--selected-row", "-kb-custom-1", "icon",
            "description", "nonselectable", "header", "permanent", "\"form\"", "10-28",
        ] {
            assert!(USAGE.contains(option), "{option}");
        }
    }
}
