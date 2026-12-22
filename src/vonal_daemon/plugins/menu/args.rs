//! The arguments of `vonalc menu`, and what it prints

use minijinja::{value::ValueKind, Environment, Value as Jinja};
use serde_json::{Map, Value};

use super::page;
use crate::common::{Env, PluginOutput};

pub const USAGE: &str = "\
Usage: vonalc menu [OPTIONS] [ITEM ...]

Asks the user in vonal's window and prints what was picked, one per line.
The items are the arguments, or the lines of stdin, shown as they come.

Options:
  -p, --prompt TEXT     the question, in the search bar
  --multi               pick several items
  --text                typed text is an answer too
  --password            ask for text, masked
  --confirm QUESTION    ask yes or no, the answer is the exit status
  --default VALUE       the preselected item, or the prefilled text
  --timeout SECONDS     cancel the menu after this many seconds
  --template TEMPLATE   the rows from a Jinja template, or @FILE
  --data COMMAND        the data from a command instead of stdin. With
                        VONAL_QUERY in it, it runs again as you type
  --json                the data is JSON, or JSON Lines
  --output TEMPLATE     print this Jinja template of picked and the fields
  --output-fields-json  print the fields and picked as a JSON object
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
    /// The data is JSON
    pub json: bool,
    pub output: Output,
    /// The data at the start: the items
    pub items: String,
    pub source: Source,
    /// Where `vonalc` runs, and its environment, for the data command
    pub cwd: Option<String>,
    pub env: Env,
}

#[derive(Debug, Default, PartialEq)]
pub enum Output {
    /// The picked values, one per line
    #[default]
    Lines,
    Template(String),
    FieldsJson,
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
            "--json" => request.json = true,
            "--output" => request.output = Output::Template(value()?),
            "--output-fields-json" => request.output = Output::FieldsJson,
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
    if request.json && request.template.is_none() {
        return Err(fail("--json needs a --template, which shows the JSON".into()));
    }
    let asks_text = request.password || (request.text && items.is_empty() && !stdin);
    if request.password || request.confirm {
        let reads_data = !items.is_empty() || stdin || request.template.is_some() || request.source != Source::None;
        if reads_data || request.text {
            return Err(fail(format!("{} takes no items, --text, --template or --data", given[0])));
        }
    }
    if request.confirm && request.output != Output::Lines {
        return Err(fail("--confirm answers with the exit status only, it has no --output".into()));
    }
    if request.password {
        request.text = true;
    }
    // stdin is read only for data which is shown: `--text` alone, or a
    // template without the data, leaves it to the script
    let shows_data = match &request.template {
        Some(template) => request.json || page::uses_data(template),
        None => true,
    };
    if request.confirm {
        items = vec!["Yes".into(), "No".into()];
    } else if request.source == Source::None && (stdin || (items.is_empty() && !asks_text && shows_data)) {
        request.source = Source::Stdin;
    } else if stdin {
        return Err(fail("- and --data can't be used together".into()));
    }
    request.items = items.iter().map(|item| format!("{item}\n")).collect();
    if let Some(template) = &request.template {
        page::check(template).map_err(|error| fail(format!("--template {error}")))?;
    }
    if let Output::Template(template) = &request.output {
        output_env().template_from_str(template).map_err(|error| fail(format!("--output {}", page::describe(&error))))?;
    }
    Ok(Some(request))
}

/// What the user answered
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// The picked values, several with --multi, and the answers of the named fields
    Answered(Vec<String>, Map<String, Value>),
    Cancelled,
}

/// What `vonalc menu` prints, and its exit status
pub fn output(request: &MenuRequest, reply: Reply) -> PluginOutput {
    let (picked, mut fields) = match reply {
        Reply::Answered(picked, fields) => (picked, fields),
        Reply::Cancelled => return PluginOutput::cancelled(),
    };
    if request.confirm {
        return match picked.first().map(String::as_str) {
            Some("Yes") => PluginOutput::exit(0),
            _ => PluginOutput::cancelled(),
        };
    }
    match &request.output {
        Output::Lines => PluginOutput::stdout(picked.iter().map(|value| format!("{value}\n")).collect()),
        Output::FieldsJson => {
            fields.insert("picked".into(), picked.into());
            PluginOutput::stdout(format!("{}\n", Value::Object(fields)))
        }
        Output::Template(template) => {
            let mut context = fields.clone();
            context.insert("fields".into(), fields.into());
            context.insert("picked".into(), picked.into());
            match output_env().render_str(template, context) {
                Ok(text) if text.is_empty() || text.ends_with('\n') => PluginOutput::stdout(text),
                Ok(text) => PluginOutput::stdout(format!("{text}\n")),
                Err(error) => PluginOutput::error(format!("vonalc menu: --output {}", page::describe(&error))),
            }
        }
    }
}

/// The templates of `--output`: plain text, with the `shell` filter
fn output_env() -> Environment<'static> {
    let mut env = Environment::new();
    env.add_filter("shell", |value: Jinja| shell(&value));
    env
}

/// Quoted for `sh`, a list as words: `it's` is `'it'\''s'`
fn shell(value: &Jinja) -> String {
    match value.kind() {
        ValueKind::Seq => value.try_iter().into_iter().flatten().map(|item| shell(&item)).collect::<Vec<_>>().join(" "),
        ValueKind::Undefined | ValueKind::None => "''".into(),
        _ => format!("'{}'", value.to_string().replace('\'', r"'\''")),
    }
}

/// The options of `--help`: their names, whether they take a value, and what they do
fn options() -> impl Iterator<Item = (Vec<&'static str>, bool, &'static str)> {
    USAGE.lines().filter_map(|line| {
        let (spec, about) = line.strip_prefix("  ").filter(|line| line.starts_with('-'))?.split_once("  ")?;
        let words: Vec<&str> = spec.split([' ', ',']).filter(|word| !word.is_empty()).collect();
        let takes_value = words.iter().any(|word| !word.starts_with('-'));
        let names = words.into_iter().filter(|word| word.starts_with('-')).collect();
        Some((names, takes_value, about.trim()))
    })
}

/// The candidates for the last argument, in a shell
pub fn complete(args: &[String]) -> Vec<(String, String)> {
    let before = &args[..args.len().saturating_sub(1)];
    let is_value = before.last().is_some_and(|arg| options().any(|(names, takes_value, _)| takes_value && names.contains(&arg.as_str())));
    if is_value || before.iter().any(|arg| arg == "--") {
        return Vec::new();
    }
    options()
        .filter_map(|(names, _, about)| names.last().filter(|name| name.starts_with("--")).map(|name| (name.to_string(), about.to_string())))
        .collect()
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
        let data = request(&["--data", "ls $VONAL_QUERY", "--template", "<Row>x</Row>", "--timeout=5", "--json"]);
        assert!(data.per_query() && !request(&["--data", "ls"]).per_query());
        assert_eq!((data.timeout, data.json), (Some(5), true));
        assert_eq!(request(&["--output", "{{ picked }}"]).output, Output::Template("{{ picked }}".into()));
        assert_eq!(request(&["--output-fields-json"]).output, Output::FieldsJson);
        assert_eq!(parse(&["a", "--help"]), Ok(None));
    }

    #[test]
    fn stdin_is_read_only_for_a_template_with_the_data() {
        let source = |template: &str| request(&["--template", template]).source;
        assert_eq!(source("<Button>OK</Button>"), Source::None);
        assert_eq!(source("{% if loading %}<Text>…</Text>{% endif %}<Button>OK</Button>"), Source::None);
        for template in ["{% for l in lines %}<Row>{{ l }}</Row>{% endfor %}", "<Text>{{ items | length }}</Text>", "<Text>{{ data.a }}</Text>"] {
            assert_eq!(source(template), Source::Stdin, "{template}");
        }
        // JSON's fields are variables too
        assert_eq!(request(&["--json", "--template", "<Text>{{ title }}</Text>"]).source, Source::Stdin);
        assert_eq!(request(&["-", "--template", "<Button>OK</Button>"]).source, Source::Stdin);
    }

    #[test]
    fn bad_switches() {
        assert_eq!(error(&["--prompt"]), "vonalc menu: --prompt needs a value");
        assert_eq!(error(&["--timeout", "soon"]), "vonalc menu: --timeout needs whole seconds, not \"soon\"");
        assert_eq!(error(&["--jsno"]), "vonalc menu: unknown option --jsno, see `vonalc menu --help`");
        assert!(error(&["--multi", "--password"]).contains("--multi and --password can't be used together"));
        assert!(error(&["--multi", "--text"]).contains("can't be used together"));
        assert!(error(&["--confirm", "Sure?", "a"]).contains("--confirm takes no items"));
        assert!(error(&["--confirm", "Sure?", "--output-fields-json"]).contains("exit status only"));
        assert!(error(&["--password", "--data", "ls"]).contains("--password takes no items"));
        assert!(error(&["-", "--data", "ls"]).contains("- and --data"));
        assert!(error(&["--json"]).contains("--json needs a --template"));
        assert_eq!(
            error(&["--template", "<Row>a</Rwo>"]),
            "vonalc menu: --template template line 1, column 7: expected </Row>, found </Rwo>"
        );
        assert!(error(&["--output", "{{ picked"]).starts_with("vonalc menu: --output template line 1: syntax error"));
    }

    fn answer(picked: &[&str], fields: &[(&str, Value)]) -> Reply {
        let fields = fields.iter().map(|(name, value)| (name.to_string(), value.clone())).collect();
        Reply::Answered(picked.iter().map(|p| p.to_string()).collect(), fields)
    }

    #[test]
    fn output_rules() {
        let fields = [("area", Value::from("Window")), ("copy", true.into()), ("name", "shot \"1\"".into())];
        // what was picked, one per line, also with fields
        let plain = request(&["a", "b"]);
        assert_eq!(output(&plain, answer(&["b"], &fields)), PluginOutput::stdout("b\n".into()));
        assert_eq!(output(&plain, answer(&["a", "c d"], &[])).stdout, "a\nc d\n");
        assert_eq!(output(&plain, Reply::Cancelled), PluginOutput::exit(EXIT_CANCELLED));
        // a yes or no is only the exit status
        let confirm = request(&["--confirm", "Sure?"]);
        assert_eq!(output(&confirm, answer(&["Yes"], &[])), PluginOutput::exit(0));
        assert_eq!(output(&confirm, answer(&["No"], &[])).exit_code, EXIT_CANCELLED);
        // `picked` is always a list
        let json = request(&["--output-fields-json", "a"]);
        assert_eq!(
            output(&json, answer(&["take"], &fields)).stdout,
            "{\"area\":\"Window\",\"copy\":true,\"name\":\"shot \\\"1\\\"\",\"picked\":[\"take\"]}\n"
        );
        assert_eq!(output(&json, answer(&["a", "b"], &[])).stdout, "{\"picked\":[\"a\",\"b\"]}\n");
        assert_eq!(output(&json, Reply::Cancelled), PluginOutput::exit(EXIT_CANCELLED));
    }

    #[test]
    fn output_templates() {
        let fields = [("area", Value::from("Window")), ("name", "it's <b>".into()), ("tags", vec!["a b", "c"].into())];
        let print = |template: &str, picked: &[&str]| output(&request(&["--output", template, "x"]), answer(picked, &fields)).stdout;
        // plain text, not HTML
        assert_eq!(print("{{ picked[0] }} {{ area }} {{ fields.name }}", &["go"]), "go Window it's <b>\n");
        assert_eq!(print("{{ picked | join(',') }}\n", &["a", "b"]), "a,b\n");
        assert_eq!(print("{% for k in fields %}{{ k }} {% endfor %}", &[]), "area name tags \n");
        // quoted for eval
        assert_eq!(print("n={{ name|shell }} t={{ tags|shell }} p={{ picked|shell }}", &["x"]), "n='it'\\''s <b>' t='a b' 'c' p='x'\n");
        assert_eq!(print("{{ nothing|shell }}", &[]), "''\n");
        let eval = |script: &str| {
            let printed = print(script, &[]);
            let script = "eval \"$1\"; printf '%s|' \"$n\" \"$@\"";
            let run = std::process::Command::new("sh").args(["-c", script, "sh", &printed]).output().unwrap();
            String::from_utf8(run.stdout).unwrap()
        };
        assert_eq!(eval("n={{ name|shell }}; set -- {{ tags|shell }}"), "it's <b>|a b|c|");
        let lines = output(&request(&["--output", "n={{ v|shell }}", "x"]), answer(&[], &[("v", "a\nb'\n".into())])).stdout;
        let run = std::process::Command::new("sh").args(["-c", "eval \"$1\"; printf '%s' \"$n\"", "sh", &lines]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&run.stdout), "a\nb'\n");
        // a mistake which only shows with the answer
        let failed = output(&request(&["--output", "{{ picked + 1 }}", "x"]), answer(&["a"], &[]));
        assert!(failed.exit_code == crate::common::EXIT_ERROR && failed.stderr.starts_with("vonalc menu: --output"), "{failed:?}");
    }

    #[test]
    fn completes_the_options() {
        let complete = |args: &[&str]| -> Vec<String> {
            complete(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>()).into_iter().map(|(name, _)| name).collect()
        };
        let all = complete(&["--"]);
        assert_eq!(all.len(), 13, "{all:?}");
        assert!(all.contains(&"--output-fields-json".to_string()) && all.contains(&"--prompt".to_string()) && !all.contains(&"-".to_string()));
        assert_eq!(complete(&["--multi", "--te"]), all);
        let about = super::complete(&["".to_string()]);
        assert!(about.contains(&("--json".to_string(), "the data is JSON, or JSON Lines".to_string())));
        // a value, or an item
        assert!(complete(&["--prompt", ""]).is_empty());
        assert!(complete(&["-p", ""]).is_empty());
        assert!(complete(&["--", "a", ""]).is_empty());
    }

    #[test]
    fn help_is_short_and_has_every_switch() {
        assert!(USAGE.lines().count() < 32);
        for switch in ["--prompt", "--multi", "--text", "--password", "--confirm", "--default", "--timeout", "--template", "--data", "--json", "--output", "--help"] {
            assert!(USAGE.contains(switch), "{switch}");
        }
    }
}
