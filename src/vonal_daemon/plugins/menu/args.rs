//! The arguments of `vonalc menu`, and what it prints

use serde_json::{Map, Number, Value};

use super::request::{AnswerValue, Choice, MenuReply, MenuRequest, Question, QuestionKind};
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
  --required            an empty answer is not accepted
  --index               print the index of the item instead (-1 for typed text)
  --timeout SECONDS     cancel the menu after this many seconds
  --json                read a list of questions as JSON from stdin,
                        print the answers as a JSON object
  --                    the rest are items, even if they start with -
  -h, --help            show this help

Exit status:
  0  answered (or `yes` to --confirm)
  1  cancelled: Escape, hidden, timed out, replaced by another menu,
     or `no` to --confirm
  2  error, e.g. the daemon is not running or the arguments are wrong

Examples:
  printf 'red\\ngreen\\nblue\\n' | vonalc menu --prompt 'Color?'
  vonalc menu -- yes no
  vonalc menu --confirm 'Shut down?' && systemctl poweroff
  name=$(vonalc menu --text --prompt 'Your name?')
";

#[derive(Debug, Default, PartialEq)]
pub struct MenuArgs {
    pub request: MenuRequest,
    /// print the indexes of the picked items
    pub index: bool,
    /// the questions are on stdin, the answers are printed as JSON
    pub json: bool,
    /// `-` was given: the items are the lines of stdin
    pub stdin_items: bool,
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
            add_stdin_items(&mut menu, input);
        } else if !input.trim().is_empty() {
            let request =
                parse_json(input).map_err(|error| format!("vonalc menu --json: {error}"))?;
            menu.request.questions = request.questions;
            menu.request.timeout = request.timeout.or(menu.request.timeout);
        }
    }

    validate(&menu.request).map_err(|error| format!("vonalc menu: {error}"))?;
    Ok(Parsed::Menu(menu))
}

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

        match name {
            "--" => {
                items.extend(args.by_ref().map(|item| item.to_string()));
            }
            "-h" | "--help" => return Ok(Parsed::Help),
            "-p" | "--prompt" => question.prompt = value()?,
            "--multi" => kinds.push(QuestionKind::Multi),
            "--text" => question.allow_text = true,
            "--password" => kinds.push(QuestionKind::Password),
            "--number" => kinds.push(QuestionKind::Number),
            "--confirm" => {
                kinds.push(QuestionKind::Confirm);
                question.prompt = value()?;
            }
            "--default" => question.defaults.push(value()?),
            "--required" => question.required = true,
            "--index" => menu.index = true,
            "--json" => menu.json = true,
            "--timeout" => {
                let seconds = value()?;
                menu.request.timeout =
                    Some(seconds.parse().map_err(|_| {
                        format!("--timeout needs whole seconds, not \"{seconds}\"")
                    })?);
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
        question.options = vec![Choice::parse("Yes\tyes"), Choice::parse("No\tno")];
    }
    question
        .options
        .extend(items.iter().map(|item| Choice::parse(item)));

    if menu.json {
        if question != Question::default() {
            return Err(
                "--json takes the questions from stdin, only --timeout can be added".into(),
            );
        }
    } else {
        menu.request.questions.push(question);
    }
    Ok(Parsed::Menu(menu))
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

/// Adds the lines of stdin as items
fn add_stdin_items(args: &mut MenuArgs, input: &str) {
    if let Some(question) = args.request.questions.first_mut() {
        question.options.extend(
            input
                .lines()
                .map(|line| line.trim_end_matches('\r'))
                .filter(|line| !line.is_empty())
                .map(Choice::parse),
        );
        // `--text` with items piped in is a select that accepts typed text
        if question.kind == QuestionKind::Text && !question.options.is_empty() {
            question.kind = QuestionKind::Select;
        }
    }
}

/// Checks the request before it's asked
fn validate(request: &MenuRequest) -> Result<(), String> {
    if request.questions.is_empty() {
        return Err("there's no question to ask".into());
    }
    for question in &request.questions {
        let needs_options = matches!(question.kind, QuestionKind::Select | QuestionKind::Multi);
        if needs_options && question.options.is_empty() && !question.allow_text {
            return Err(format!(
                "{}has no items. Give them on stdin or as arguments, or use --text",
                describe(question)
            ));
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
    let (questions, timeout) = match &spec {
        Value::Array(questions) => (questions, None),
        Value::Object(object) => (
            object
                .get("questions")
                .and_then(Value::as_array)
                .ok_or("the object needs a \"questions\" list")?,
            object.get("timeout"),
        ),
        _ => return Err("expected a list of questions".into()),
    };

    let timeout = match timeout {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_u64().ok_or("\"timeout\" must be whole seconds")?),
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

    Ok(MenuRequest { questions, timeout })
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
                Value::Object(option) => {
                    let text = |field| option.get(field).and_then(Value::as_str);
                    let value = text("value").or(text("label"));
                    let label = text("label").or(value);
                    match (label, value) {
                        (Some(label), Some(value)) => Ok(Choice {
                            label: label.into(),
                            value: value.into(),
                        }),
                        _ => Err(format!(
                            "{} needs a \"label\" or a \"value\"",
                            at("options")
                        )),
                    }
                }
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

    let allow_text = boolean("text")?;
    // only Yes or No can answer it
    if kind == QuestionKind::Confirm && allow_text {
        return Err(format!("{} can't be used with a confirm question", at("text")));
    }
    Ok(Question {
        id: string("id")?.unwrap_or_else(|| index.to_string()),
        prompt: string("prompt")?.unwrap_or_default(),
        options: if kind == QuestionKind::Confirm {
            vec![Choice::parse("Yes\tyes"), Choice::parse("No\tno")]
        } else {
            options
        },
        kind,
        defaults,
        required: boolean("required")?,
        allow_text,
    })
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
    let answers = match reply {
        MenuReply::Answered(answers) => answers,
        MenuReply::Cancelled | MenuReply::TimedOut => return PluginOutput::cancelled(),
    };

    if args.json {
        let mut object = Map::new();
        for (question, answer) in args.request.questions.iter().zip(answers) {
            object.insert(question.id.clone(), json_answer(question.kind, answer));
        }
        return PluginOutput::stdout(format!("{}\n", Value::Object(object)));
    }

    match answers.into_iter().next() {
        Some(AnswerValue::Bool(true)) => PluginOutput::exit(0),
        Some(AnswerValue::Bool(false)) | None => PluginOutput::cancelled(),
        Some(answer) => PluginOutput::stdout(text_answer(answer, args.index)),
    }
}

fn text_answer(answer: AnswerValue, index: bool) -> String {
    match answer {
        AnswerValue::Picked(picks) => picks
            .into_iter()
            .map(|pick| match (index, pick.index) {
                (true, Some(index)) => format!("{index}\n"),
                (true, None) => "-1\n".into(),
                (false, _) => format!("{}\n", pick.value),
            })
            .collect(),
        AnswerValue::Text(text) => format!("{text}\n"),
        AnswerValue::Number(number) => format!("{}\n", json_number(number)),
        AnswerValue::Bool(yes) => format!("{}\n", if yes { "yes" } else { "no" }),
    }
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
        add_stdin_items(&mut args, "a\r\n\nb\n");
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
        let reply = MenuReply::Answered(vec![AnswerValue::Picked(vec![
            pick(Some(0), "red"),
            pick(None, "pink"),
        ])]);
        assert_eq!(format_reply(&args, reply.clone()).stdout, "red\npink\n");
        let args = menu(&["--multi", "--index"]);
        assert_eq!(format_reply(&args, reply).stdout, "0\n-1\n");

        let text = MenuReply::Answered(vec![AnswerValue::Text("hi there".into())]);
        assert_eq!(format_reply(&args, text).stdout, "hi there\n");
        let number = MenuReply::Answered(vec![AnswerValue::Number(2.5)]);
        assert_eq!(format_reply(&args, number).stdout, "2.5\n");
        let number = MenuReply::Answered(vec![AnswerValue::Number(3.0)]);
        assert_eq!(format_reply(&args, number).stdout, "3\n");
    }

    #[test]
    fn exit_codes() {
        let args = menu(&["--confirm", "Sure?"]);
        let yes = format_reply(&args, MenuReply::Answered(vec![AnswerValue::Bool(true)]));
        assert_eq!((yes.stdout.as_str(), yes.exit_code), ("", 0));
        let no = format_reply(&args, MenuReply::Answered(vec![AnswerValue::Bool(false)]));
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
        let reply = MenuReply::Answered(vec![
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
}
