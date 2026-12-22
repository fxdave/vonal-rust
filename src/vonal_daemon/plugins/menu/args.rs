//! The arguments of `vonalc menu`, and what it prints

use serde_json::{Map, Value};

use super::page;
use crate::common::PluginOutput;

pub const USAGE: &str = "\
Usage: vonalc menu [OPTIONS] [ITEM ...]

Asks the user in vonal's window and prints the answer. The items are the
arguments, or the lines of stdin, shown as they come.

Options:
  -p, --prompt TEXT     the question, in the search bar
  --multi               pick several items, printed one per line
  --text                typed text is an answer too
  --password            ask for text, masked
  --confirm QUESTION    ask yes or no, the answer is the exit status
  --default VALUE       the preselected item, or the prefilled text
  --timeout SECONDS     cancel the menu after this many seconds
  --template TEMPLATE   the rows from a Jinja template, or @FILE
  --data COMMAND        the data from a command instead of stdin. With
                        VONAL_QUERY in it, it runs again as you type
  -                     read stdin too, after the ITEMs
  -h, --help            show this help

Exit status: 0 answered, 1 cancelled, 2 error. See the README for templates.
";

#[derive(Debug, Default, PartialEq)]
pub struct MenuRequest {
    pub prompt: String,
    pub multi: bool,
    /// Typed text is an answer
    pub text: bool,
    pub password: bool,
    /// Yes or No, the answer is the exit status
    pub confirm: bool,
    pub defaults: Vec<String>,
    pub timeout: Option<u64>,
    pub template: Option<String>,
    /// The data at the start: the items
    pub items: String,
    pub source: Source,
    /// Where `vonalc` runs, for the data command
    pub cwd: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
pub enum Source {
    /// Only the items
    #[default]
    None,
    Stdin,
    /// Runs again as the query changes, if it has `VONAL_QUERY`
    Command(String),
}

impl MenuRequest {
    /// The command runs with each query, which filters the rows instead of vonal
    pub fn per_query(&self) -> bool {
        matches!(&self.source, Source::Command(command) if command.contains("VONAL_QUERY"))
    }
}

/// The request, or `None` for --help. The error is the whole message for stderr.
pub fn parse(args: &[&str]) -> Result<Option<MenuRequest>, String> {
    let fail = |message: String| format!("vonalc menu: {message}");
    let mut request = MenuRequest::default();
    let mut items = Vec::new();
    let mut stdin = false;
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (arg, None),
        };
        let mut value = || -> Result<String, String> {
            inline
                .or_else(|| args.next().copied())
                .map(str::to_string)
                .ok_or_else(|| fail(format!("{name} needs a value")))
        };
        match name {
            "--" => items.extend(args.by_ref().map(|item| item.to_string())),
            "-h" | "--help" => return Ok(None),
            "-p" | "--prompt" => request.prompt = value()?,
            "--multi" => request.multi = true,
            "--text" => request.text = true,
            "--password" => request.password = true,
            "--confirm" => {
                request.prompt = value()?;
                request.confirm = true;
            }
            "--default" => request.defaults.push(value()?),
            "--timeout" => {
                let seconds = value()?;
                let parsed = seconds.trim().parse().map_err(|_| fail(format!("--timeout needs whole seconds, not \"{seconds}\"")))?;
                request.timeout = Some(parsed);
            }
            "--template" => request.template = Some(value()?),
            "--data" => request.source = Source::Command(value()?),
            "--cwd" => request.cwd = Some(value()?),
            "-" => stdin = true,
            option if option.starts_with('-') => {
                return Err(fail(format!("unknown option {option}, see `vonalc menu --help`")));
            }
            item => items.push(item.to_string()),
        }
    }

    let only = [(request.multi, "--multi"), (request.password, "--password"), (request.confirm, "--confirm")];
    let given: Vec<&str> = only.iter().filter(|(on, _)| *on).map(|(_, name)| *name).collect();
    if given.len() > 1 {
        return Err(fail(format!("{} can't be used together", given.join(" and "))));
    }
    if request.multi && request.text {
        return Err(fail("--multi and --text can't be used together".into()));
    }
    let asks_text = request.password || (request.text && items.is_empty() && !stdin);
    if request.password || request.confirm {
        let reads_data = !items.is_empty() || stdin || request.template.is_some() || request.source != Source::None;
        if reads_data || request.text {
            return Err(fail(format!("{} takes no items, --text, --template or --data", given[0])));
        }
    }
    if request.password {
        request.text = true;
    }
    if request.confirm {
        items = vec!["Yes".into(), "No".into()];
    } else if request.source == Source::None && (stdin || (items.is_empty() && !asks_text)) {
        // the lines of stdin, but `--text` alone leaves stdin to the script
        request.source = Source::Stdin;
    } else if stdin {
        return Err(fail("- and --data can't be used together".into()));
    }
    request.items = items.iter().map(|item| format!("{item}\n")).collect();
    if let Some(template) = &request.template {
        page::check(template).map_err(|error| fail(format!("--template {error}")))?;
    }
    Ok(Some(request))
}

/// What the user answered
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// The picked values, one with --multi. The fields' answers, if there
    /// are named fields.
    Answered(Vec<String>, Option<Map<String, Value>>),
    Cancelled,
}

/// What `vonalc menu` prints, and its exit status
pub fn output(request: &MenuRequest, reply: Reply) -> PluginOutput {
    let (picked, fields) = match reply {
        Reply::Answered(picked, fields) => (picked, fields),
        Reply::Cancelled => return PluginOutput::cancelled(),
    };
    if request.confirm {
        return match picked.first().map(String::as_str) {
            Some("Yes") => PluginOutput::exit(0),
            _ => PluginOutput::cancelled(),
        };
    }
    let Some(mut fields) = fields else {
        return PluginOutput::stdout(picked.iter().map(|value| format!("{value}\n")).collect());
    };
    let picked = match request.multi {
        true => picked.into(),
        false => picked.into_iter().next().map_or(Value::Null, Value::String),
    };
    let mut object = Map::new();
    object.insert("picked".into(), picked);
    object.append(&mut fields);
    PluginOutput::stdout(format!("{}\n", Value::Object(object)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::EXIT_CANCELLED;

    fn request(args: &[&str]) -> MenuRequest {
        parse(args).unwrap().unwrap()
    }

    fn error(args: &[&str]) -> String {
        parse(args).unwrap_err()
    }

    #[test]
    fn switches() {
        let plain = request(&[]);
        assert_eq!((plain.source, plain.items.as_str()), (Source::Stdin, ""));
        let args = request(&["-p", "Pick", "--default=b", "--", "-a", "b"]);
        assert_eq!((args.prompt.as_str(), args.items.as_str(), args.source), ("Pick", "-a\nb\n", Source::None));
        assert_eq!(args.defaults, ["b"]);
        assert_eq!(request(&["a", "-"]).source, Source::Stdin);
        // these leave stdin to the script, so a `while read` loop keeps its input
        let text = request(&["--text", "--default", "Anon"]);
        assert_eq!((text.text, text.source), (true, Source::None));
        let password = request(&["--password"]);
        assert!(password.text && password.password);
        let confirm = request(&["--confirm", "Shut down?"]);
        assert_eq!((confirm.prompt.as_str(), confirm.items.as_str(), confirm.source), ("Shut down?", "Yes\nNo\n", Source::None));
        let data = request(&["--data", "ls $VONAL_QUERY", "--template", "<Row>x</Row>", "--timeout=5", "--cwd", "/tmp"]);
        assert!(data.per_query() && !request(&["--data", "ls"]).per_query());
        assert_eq!((data.timeout, data.cwd.as_deref()), (Some(5), Some("/tmp")));
        assert_eq!(parse(&["a", "--help"]), Ok(None));
    }

    #[test]
    fn bad_switches() {
        assert_eq!(error(&["--prompt"]), "vonalc menu: --prompt needs a value");
        assert_eq!(error(&["--timeout", "soon"]), "vonalc menu: --timeout needs whole seconds, not \"soon\"");
        assert_eq!(error(&["--json"]), "vonalc menu: unknown option --json, see `vonalc menu --help`");
        assert!(error(&["--multi", "--password"]).contains("--multi and --password can't be used together"));
        assert!(error(&["--multi", "--text"]).contains("can't be used together"));
        assert!(error(&["--confirm", "Sure?", "a"]).contains("--confirm takes no items"));
        assert!(error(&["--password", "--data", "ls"]).contains("--password takes no items"));
        assert!(error(&["-", "--data", "ls"]).contains("- and --data"));
        assert_eq!(
            error(&["--template", "<Row>a</Rwo>"]),
            "vonalc menu: --template template line 1, column 7: expected </Row>, found </Rwo>"
        );
    }

    #[test]
    fn output_rules() {
        let plain = request(&["a", "b"]);
        let answer = |picked: &[&str], fields| Reply::Answered(picked.iter().map(|p| p.to_string()).collect(), fields);
        assert_eq!(output(&plain, answer(&["b"], None)), PluginOutput::stdout("b\n".into()));
        assert_eq!(output(&plain, answer(&["a", "c d"], None)).stdout, "a\nc d\n");
        assert_eq!(output(&plain, Reply::Cancelled).exit_code, EXIT_CANCELLED);
        // a yes or no is only the exit status
        let confirm = request(&["--confirm", "Sure?"]);
        assert_eq!(output(&confirm, answer(&["Yes"], None)), PluginOutput::exit(0));
        assert_eq!(output(&confirm, answer(&["No"], None)).exit_code, EXIT_CANCELLED);
        // named fields: JSON
        let mut fields = Map::new();
        fields.insert("area".into(), "Window".into());
        fields.insert("copy".into(), true.into());
        fields.insert("name".into(), "shot \"1\"".into());
        assert_eq!(
            output(&plain, answer(&["take"], Some(fields.clone()))).stdout,
            "{\"picked\":\"take\",\"area\":\"Window\",\"copy\":true,\"name\":\"shot \\\"1\\\"\"}\n"
        );
        let multi = request(&["--multi", "a", "b"]);
        assert_eq!(output(&multi, answer(&["a", "b"], Some(Map::new()))).stdout, "{\"picked\":[\"a\",\"b\"]}\n");
    }

    #[test]
    fn help_is_short_and_has_every_switch() {
        assert!(USAGE.lines().count() < 30);
        for switch in ["--prompt", "--multi", "--text", "--password", "--confirm", "--default", "--timeout", "--template", "--data", "--help"] {
            assert!(USAGE.contains(switch), "{switch}");
        }
    }
}
