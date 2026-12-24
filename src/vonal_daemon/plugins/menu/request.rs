use super::{
    options::{self, Effect},
    output, page,
};
use crate::common::Caller;

#[derive(Debug, Default, PartialEq)]
pub struct MenuRequest {
    pub prompt: String,
    pub multi: bool,
    pub accepts_typed_text: bool,
    pub password: bool,
    pub is_yes_or_no: bool,
    pub defaults: Vec<String>,
    pub timeout_seconds: Option<u64>,
    pub template: Option<String>,
    pub data_is_json: bool,
    pub output: Output,
    pub initial_data: String,
    pub source: DataSource,
    pub caller: Caller,
}

#[derive(Debug, Default, PartialEq)]
pub enum Output {
    #[default]
    PickedLines,
    Template(String),
    FieldsJson,
}

#[derive(Debug, Default, PartialEq)]
pub enum DataSource {
    #[default]
    OnlyInitialData,
    Stdin,
    Command(String),
}

impl MenuRequest {
    /// The data command filters the rows then, instead of vonal
    pub fn runs_command_for_each_query(&self) -> bool {
        matches!(&self.source, DataSource::Command(command) if command.contains("VONAL_QUERY"))
    }
}

#[derive(Debug, PartialEq)]
pub enum Invocation {
    Help,
    Menu(MenuRequest),
}

/// The options as given, before they're checked together
#[derive(Default)]
pub struct RequestDraft {
    pub request: MenuRequest,
    pub reads_stdin: bool,
    pub wants_help: bool,
    items: Vec<String>,
}

pub fn parse(args: &[String], caller: Caller) -> Result<Invocation, String> {
    let draft = read_options(args, caller)?;
    if draft.wants_help {
        return Ok(Invocation::Help);
    }
    draft.into_request().map(Invocation::Menu)
}

fn read_options(args: &[String], caller: Caller) -> Result<RequestDraft, String> {
    let mut draft = RequestDraft::default();
    draft.request.caller = caller;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            draft.items.extend(args.by_ref().cloned());
            break;
        }
        let (name, inline_value) = options::split_inline_value(arg);
        match options::find(name).map(|option| &option.effect) {
            Some(Effect::Switch(turn_on)) => turn_on(&mut draft),
            Some(Effect::TakesValue { set, .. }) => {
                let value = inline_value.map(str::to_string).or_else(|| args.next().cloned());
                set(&mut draft, value.ok_or(format!("{name} needs a value"))?)?;
            }
            None if name.starts_with('-') => {
                return Err(format!("unknown option {name}, see `vonalc menu --help`"));
            }
            None => draft.items.push(arg.clone()),
        }
        if draft.wants_help {
            break;
        }
    }
    Ok(draft)
}

impl RequestDraft {
    fn into_request(self) -> Result<MenuRequest, String> {
        self.check_conflicts()?;
        let Self { mut request, items, reads_stdin, .. } = self;
        if let Some(template) = &request.template {
            page::check_template(template).map_err(|error| format!("--template {error}"))?;
        }
        if let Output::Template(template) = &request.output {
            output::check_template(template).map_err(|error| format!("--output {error}"))?;
        }

        let only_asks_for_text = request.password || (request.accepts_typed_text && items.is_empty());
        request.accepts_typed_text |= request.password;
        if request.is_yes_or_no {
            request.initial_data = "Yes\nNo\n".into();
            return Ok(request);
        }
        // otherwise stdin is left to the script, e.g. to its `while read` loop
        let needs_stdin = items.is_empty() && !only_asks_for_text && request.shows_data();
        if request.source == DataSource::OnlyInitialData && (reads_stdin || needs_stdin) {
            request.source = DataSource::Stdin;
        }
        request.initial_data = items.iter().map(|item| format!("{item}\n")).collect();
        Ok(request)
    }

    fn check_conflicts(&self) -> Result<(), String> {
        let request = &self.request;
        let kinds = [(request.multi, "--multi"), (request.password, "--password"), (request.is_yes_or_no, "--confirm")];
        let given_kinds: Vec<&str> = kinds.iter().filter(|(is_given, _)| *is_given).map(|(_, name)| *name).collect();
        if given_kinds.len() > 1 {
            return Err(format!("{} can't be used together", given_kinds.join(" and ")));
        }
        if request.multi && request.accepts_typed_text {
            return Err("--multi and --text can't be used together".into());
        }
        if request.data_is_json && request.template.is_none() {
            return Err("--json needs a --template, which shows the JSON".into());
        }
        let has_rows = !self.items.is_empty()
            || self.reads_stdin
            || request.template.is_some()
            || request.source != DataSource::OnlyInitialData;
        if (request.password || request.is_yes_or_no) && (has_rows || request.accepts_typed_text) {
            return Err(format!("{} takes no items, --text, --template or --data", given_kinds[0]));
        }
        if request.is_yes_or_no && request.output != Output::PickedLines {
            return Err("--confirm answers with the exit status only, it has no --output".into());
        }
        if self.reads_stdin && request.source != DataSource::OnlyInitialData {
            return Err("- and --data can't be used together".into());
        }
        Ok(())
    }
}

impl MenuRequest {
    fn shows_data(&self) -> bool {
        match &self.template {
            Some(template) => self.data_is_json || page::uses_data(template),
            None => true,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn parse_words(args: &[&str]) -> Result<Invocation, String> {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        parse(&args, Caller::default())
    }

    pub fn request(args: &[&str]) -> MenuRequest {
        match parse_words(args) {
            Ok(Invocation::Menu(request)) => request,
            other => panic!("{other:?}"),
        }
    }

    fn error(args: &[&str]) -> String {
        parse_words(args).unwrap_err()
    }

    #[test]
    fn switches() {
        let plain = request(&[]);
        assert_eq!((plain.source, plain.initial_data.as_str()), (DataSource::Stdin, ""));
        let args = request(&["-p", "Pick", "--default=b", "--", "-a", "b"]);
        assert_eq!(
            (args.prompt.as_str(), args.initial_data.as_str(), args.source),
            ("Pick", "-a\nb\n", DataSource::OnlyInitialData)
        );
        assert_eq!(args.defaults, ["b"]);
        assert_eq!(request(&["a", "-"]).source, DataSource::Stdin);
        assert_eq!(request(&["--text", "-"]).source, DataSource::Stdin);
        let password = request(&["--password"]);
        assert!(password.accepts_typed_text && password.password);
        let data = request(&["--data", "ls $VONAL_QUERY", "--template", "<Row>x</Row>", "--timeout=5", "--json"]);
        assert!(data.runs_command_for_each_query() && !request(&["--data", "ls"]).runs_command_for_each_query());
        assert_eq!((data.timeout_seconds, data.data_is_json), (Some(5), true));
        assert_eq!(request(&["--output", "{{ picked }}"]).output, Output::Template("{{ picked }}".into()));
        assert_eq!(request(&["--output-fields-json"]).output, Output::FieldsJson);
        assert_eq!(parse_words(&["a", "--help"]), Ok(Invocation::Help));
        assert_eq!(parse_words(&["--help", "--no-such-option"]), Ok(Invocation::Help));
    }

    #[test]
    fn questions_leave_stdin_to_the_script() {
        let text = request(&["--text", "--default", "Anon"]);
        assert_eq!((text.accepts_typed_text, text.source), (true, DataSource::OnlyInitialData));
        assert_eq!(request(&["--password"]).source, DataSource::OnlyInitialData);
        let confirm = request(&["--confirm", "Shut down?"]);
        assert_eq!(
            (confirm.prompt.as_str(), confirm.initial_data.as_str(), confirm.source),
            ("Shut down?", "Yes\nNo\n", DataSource::OnlyInitialData)
        );
    }

    #[test]
    fn stdin_is_read_only_for_a_template_with_the_data() {
        let source = |template: &str| request(&["--template", template]).source;
        assert_eq!(source("<Button>OK</Button>"), DataSource::OnlyInitialData);
        assert_eq!(source("{% if loading %}<Text>…</Text>{% endif %}<Button>OK</Button>"), DataSource::OnlyInitialData);
        for template in ["{% for l in lines %}<Row>{{ l }}</Row>{% endfor %}", "<Text>{{ items | length }}</Text>", "<Text>{{ data.a }}</Text>"] {
            assert_eq!(source(template), DataSource::Stdin, "{template}");
        }
        let json_fields_are_variables = request(&["--json", "--template", "<Text>{{ title }}</Text>"]);
        assert_eq!(json_fields_are_variables.source, DataSource::Stdin);
        assert_eq!(request(&["-", "--template", "<Button>OK</Button>"]).source, DataSource::Stdin);
    }

    #[test]
    fn bad_switches() {
        assert_eq!(error(&["--prompt"]), "--prompt needs a value");
        assert_eq!(error(&["--timeout", "soon"]), "--timeout needs whole seconds, not \"soon\"");
        assert_eq!(error(&["--jsno"]), "unknown option --jsno, see `vonalc menu --help`");
        assert!(error(&["--multi", "--password"]).contains("--multi and --password can't be used together"));
        assert!(error(&["--multi", "--text"]).contains("can't be used together"));
        assert!(error(&["--confirm", "Sure?", "a"]).contains("--confirm takes no items"));
        assert!(error(&["--confirm", "Sure?", "--output-fields-json"]).contains("exit status only"));
        assert!(error(&["--password", "--data", "ls"]).contains("--password takes no items"));
        assert!(error(&["-", "--data", "ls"]).contains("- and --data"));
        assert!(error(&["--json"]).contains("--json needs a --template"));
        assert_eq!(
            error(&["--template", "<Row>a</Rwo>"]),
            "--template template line 1, column 7: expected </Row>, found </Rwo>"
        );
        assert!(error(&["--output", "{{ picked"]).starts_with("--output template line 1: syntax error"));
    }
}
