use minijinja::{value::ValueKind, Environment, Value as JinjaValue};
use serde_json::{Map, Value};

use super::{
    page,
    request::{MenuRequest, Output},
};
use crate::common::PluginOutput;

#[derive(Debug, PartialEq)]
pub enum Reply {
    Answered { picked: Vec<String>, fields: Map<String, Value> },
    Cancelled,
}

pub fn output(request: &MenuRequest, reply: Reply) -> PluginOutput {
    let Reply::Answered { picked, mut fields } = reply else {
        return PluginOutput::cancelled();
    };
    if request.is_yes_or_no {
        return match picked.first().map(String::as_str) {
            Some("Yes") => PluginOutput::exit(0),
            _ => PluginOutput::cancelled(),
        };
    }
    match &request.output {
        Output::PickedLines => PluginOutput::stdout(picked.iter().map(|value| format!("{value}\n")).collect()),
        Output::FieldsJson => {
            fields.insert("picked".into(), picked.into());
            PluginOutput::stdout(format!("{}\n", Value::Object(fields)))
        }
        Output::Template(template) => {
            let mut context = fields.clone();
            context.insert("fields".into(), fields.into());
            context.insert("picked".into(), picked.into());
            match plain_text_environment().render_str(template, context) {
                Ok(text) if text.is_empty() || text.ends_with('\n') => PluginOutput::stdout(text),
                Ok(text) => PluginOutput::stdout(format!("{text}\n")),
                Err(error) => PluginOutput::error(format!("vonalc menu: --output {}", page::describe_jinja_error(&error))),
            }
        }
    }
}

pub fn check_template(template: &str) -> Result<(), String> {
    match plain_text_environment().template_from_str(template) {
        Ok(_) => Ok(()),
        Err(error) => Err(page::describe_jinja_error(&error)),
    }
}

fn plain_text_environment() -> Environment<'static> {
    let mut environment = Environment::new();
    environment.add_filter("shell", |value: JinjaValue| quote_for_shell(&value));
    environment
}

/// A list becomes several words
fn quote_for_shell(value: &JinjaValue) -> String {
    match value.kind() {
        ValueKind::Seq => {
            let words: Vec<String> = value.try_iter().into_iter().flatten().map(|item| quote_for_shell(&item)).collect();
            words.join(" ")
        }
        ValueKind::Undefined | ValueKind::None => "''".into(),
        _ => format!("'{}'", value.to_string().replace('\'', r"'\''")),
    }
}

#[cfg(test)]
mod tests {
    use super::{super::request::tests::request, *};
    use crate::common::{EXIT_CANCELLED, EXIT_ERROR};

    fn answer(picked: &[&str], fields: &[(&str, Value)]) -> Reply {
        Reply::Answered {
            picked: picked.iter().map(|p| p.to_string()).collect(),
            fields: fields.iter().map(|(name, value)| (name.to_string(), value.clone())).collect(),
        }
    }

    #[test]
    fn prints_what_was_picked_in_lines() {
        let fields = [("area", Value::from("Window"))];
        let plain = request(&["a", "b"]);
        assert_eq!(output(&plain, answer(&["b"], &fields)), PluginOutput::stdout("b\n".into()));
        assert_eq!(output(&plain, answer(&["a", "c d"], &[])).stdout, "a\nc d\n");
        assert_eq!(output(&plain, Reply::Cancelled), PluginOutput::exit(EXIT_CANCELLED));
    }

    #[test]
    fn yes_or_no_is_only_an_exit_status() {
        let confirm = request(&["--confirm", "Sure?"]);
        assert_eq!(output(&confirm, answer(&["Yes"], &[])), PluginOutput::exit(0));
        assert_eq!(output(&confirm, answer(&["No"], &[])).exit_code, EXIT_CANCELLED);
    }

    #[test]
    fn fields_json_always_has_a_list_of_picked() {
        let fields = [("area", Value::from("Window")), ("copy", true.into()), ("name", "shot \"1\"".into())];
        let json = request(&["--output-fields-json", "a"]);
        assert_eq!(
            output(&json, answer(&["take"], &fields)).stdout,
            "{\"area\":\"Window\",\"copy\":true,\"name\":\"shot \\\"1\\\"\",\"picked\":[\"take\"]}\n"
        );
        assert_eq!(output(&json, answer(&["a", "b"], &[])).stdout, "{\"picked\":[\"a\",\"b\"]}\n");
        assert_eq!(output(&json, Reply::Cancelled), PluginOutput::exit(EXIT_CANCELLED));
    }

    fn print(template: &str, picked: &[&str]) -> String {
        let fields = [("area", Value::from("Window")), ("name", "it's <b>".into()), ("tags", vec!["a b", "c"].into())];
        output(&request(&["--output", template, "x"]), answer(picked, &fields)).stdout
    }

    #[test]
    fn templates_print_plain_text() {
        assert_eq!(print("{{ picked[0] }} {{ area }} {{ fields.name }}", &["go"]), "go Window it's <b>\n");
        assert_eq!(print("{{ picked | join(',') }}\n", &["a", "b"]), "a,b\n");
        assert_eq!(print("{% for k in fields %}{{ k }} {% endfor %}", &[]), "area name tags \n");
    }

    #[test]
    fn the_shell_filter_quotes_for_eval() {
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
    }

    #[test]
    fn mistakes_of_templates_which_depend_on_the_answer_are_errors() {
        let failed = output(&request(&["--output", "{{ picked + 1 }}", "x"]), answer(&["a"], &[]));
        assert!(failed.exit_code == EXIT_ERROR && failed.stderr.starts_with("vonalc menu: --output"), "{failed:?}");
    }
}
