//! Every option of `vonalc menu` is in `OPTIONS`: parsing, `--help` and the
//! shell completion are all made from it.

use super::{
    files,
    request::{DataSource, Output, RequestDraft},
};
use crate::common::Completion;

pub struct MenuOption {
    pub names: &'static [&'static str],
    pub effect: Effect,
    help: &'static str,
}

pub enum Effect {
    Switch(fn(&mut RequestDraft)),
    TakesValue {
        placeholder: &'static str,
        set: fn(&mut RequestDraft, String) -> Result<(), String>,
        complete: fn(typed: &str, cwd: Option<&str>) -> Vec<String>,
    },
}

const OPTIONS: &[MenuOption] = &[
    MenuOption {
        names: &["-p", "--prompt"],
        effect: Effect::TakesValue {
            placeholder: "TEXT",
            set: |draft, prompt| {
                draft.request.prompt = prompt;
                Ok(())
            },
            complete: no_candidates,
        },
        help: "the question, in the search bar",
    },
    MenuOption {
        names: &["--multi"],
        effect: Effect::Switch(|draft| draft.request.multi = true),
        help: "pick several items",
    },
    MenuOption {
        names: &["--text"],
        effect: Effect::Switch(|draft| draft.request.accepts_typed_text = true),
        help: "typed text is an answer too",
    },
    MenuOption {
        names: &["--password"],
        effect: Effect::Switch(|draft| draft.request.password = true),
        help: "ask for text, masked",
    },
    MenuOption {
        names: &["--confirm"],
        effect: Effect::TakesValue {
            placeholder: "QUESTION",
            set: |draft, question| {
                draft.request.prompt = question;
                draft.request.is_yes_or_no = true;
                Ok(())
            },
            complete: no_candidates,
        },
        help: "ask yes or no, the answer is the exit status",
    },
    MenuOption {
        names: &["--default"],
        effect: Effect::TakesValue {
            placeholder: "VALUE",
            set: |draft, value| {
                draft.request.defaults.push(value);
                Ok(())
            },
            complete: no_candidates,
        },
        help: "the preselected item, or the prefilled text",
    },
    MenuOption {
        names: &["--timeout"],
        effect: Effect::TakesValue {
            placeholder: "SECONDS",
            set: |draft, seconds| {
                let parsed = seconds.trim().parse();
                let error = |_| format!("--timeout needs whole seconds, not \"{seconds}\"");
                draft.request.timeout_seconds = Some(parsed.map_err(error)?);
                Ok(())
            },
            complete: no_candidates,
        },
        help: "cancel the menu after this many seconds",
    },
    MenuOption {
        names: &["--template"],
        effect: Effect::TakesValue {
            placeholder: "TEMPLATE",
            set: |draft, template| {
                let cwd = draft.request.caller.cwd.as_deref();
                draft.request.template = Some(files::read_if_file_argument(template, cwd)?);
                Ok(())
            },
            complete: files::complete_file_argument,
        },
        help: "the rows from a Jinja template, or @FILE",
    },
    MenuOption {
        names: &["--data"],
        effect: Effect::TakesValue {
            placeholder: "COMMAND",
            set: |draft, command| {
                draft.request.source = DataSource::Command(command);
                Ok(())
            },
            complete: no_candidates,
        },
        help: "the data from a command instead of stdin. With\nVONAL_QUERY in it, it runs again as you type",
    },
    MenuOption {
        names: &["--json"],
        effect: Effect::Switch(|draft| draft.request.data_is_json = true),
        help: "the data is JSON, or JSON Lines",
    },
    MenuOption {
        names: &["--output"],
        effect: Effect::TakesValue {
            placeholder: "TEMPLATE",
            set: |draft, template| {
                draft.request.output = Output::Template(template);
                Ok(())
            },
            complete: no_candidates,
        },
        help: "print this Jinja template of picked and the fields",
    },
    MenuOption {
        names: &["--output-fields-json"],
        effect: Effect::Switch(|draft| draft.request.output = Output::FieldsJson),
        help: "print the fields and picked as a JSON object",
    },
    MenuOption {
        names: &["-"],
        effect: Effect::Switch(|draft| draft.reads_stdin = true),
        help: "read stdin too, after the ITEMs",
    },
    MenuOption {
        names: &["-h", "--help"],
        effect: Effect::Switch(|draft| draft.wants_help = true),
        help: "show this help",
    },
];

fn no_candidates(_typed: &str, _cwd: Option<&str>) -> Vec<String> {
    Vec::new()
}

pub fn find(name: &str) -> Option<&'static MenuOption> {
    OPTIONS.iter().find(|option| option.names.contains(&name))
}

pub fn split_inline_value(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((name, value)) if name.starts_with("--") => (name, Some(value)),
        _ => (arg, None),
    }
}

pub fn usage() -> String {
    const HELP_COLUMN: usize = 24;
    let options: String = OPTIONS
        .iter()
        .map(|option| {
            let names = option.names.join(", ");
            let signature = match option.effect {
                Effect::Switch(_) => format!("  {names}"),
                Effect::TakesValue { placeholder, .. } => format!("  {names} {placeholder}"),
            };
            let help = option.help.replace('\n', &format!("\n{:HELP_COLUMN$}", ""));
            format!("{signature:HELP_COLUMN$}{help}\n")
        })
        .collect();
    format!(
        "\
Usage: vonalc menu [OPTIONS] [ITEM ...]

Asks the user in vonal's window and prints what was picked, one per line.
The items are the arguments, or the lines of stdin, shown as they come.

Options:
{options}
Exit status: 0 answered, 1 cancelled, 2 error. See the README for templates.
"
    )
}

pub fn complete_last_argument(args: &[String], cwd: Option<&str>) -> Vec<Completion> {
    let Some((last, before)) = args.split_last() else {
        return Vec::new();
    };
    if before.iter().any(|arg| arg == "--") {
        return Vec::new();
    }
    if let Some(Effect::TakesValue { complete, .. }) = before.last().and_then(|arg| find(arg)).map(|option| &option.effect) {
        return complete(last, cwd).into_iter().map(|value| Completion::new(value, "")).collect();
    }
    if let (name, Some(value)) = split_inline_value(last) {
        return match find(name).map(|option| &option.effect) {
            Some(Effect::TakesValue { complete, .. }) => complete(value, cwd)
                .into_iter()
                .map(|value| Completion::new(format!("{name}={value}"), ""))
                .collect(),
            _ => Vec::new(),
        };
    }
    OPTIONS
        .iter()
        .filter_map(|option| {
            let long_name = option.names.iter().find(|name| name.starts_with("--"))?;
            Some(Completion::new(*long_name, option.help.replace('\n', " ")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn complete(args: &[&str]) -> Vec<String> {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        complete_last_argument(&args, None).into_iter().map(|candidate| candidate.text).collect()
    }

    #[test]
    fn completes_every_long_option() {
        let all = complete(&["--"]);
        for option in OPTIONS {
            for name in option.names {
                assert_eq!(all.iter().any(|offered| offered == name), name.starts_with("--"), "{name}");
            }
        }
        assert_eq!(complete(&["--multi", "--te"]), all);
        let described = complete_last_argument(&["".to_string()], None);
        assert!(described.contains(&Completion::new("--json", "the data is JSON, or JSON Lines")));
    }

    #[test]
    fn offers_no_options_for_values_and_items() {
        assert!(complete(&["--prompt", ""]).is_empty());
        assert!(complete(&["-p", ""]).is_empty());
        assert!(complete(&["--prompt="]).is_empty());
        assert!(complete(&["--", "a", ""]).is_empty());
    }

    #[test]
    fn completes_the_files_of_templates() {
        let dir = std::env::temp_dir().join(format!("vonal-menu-complete-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.jinja"), "").unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        let path = dir.to_str().unwrap();
        assert_eq!(complete(&["--template", &format!("@{path}/")]), [format!("@{path}/a.jinja"), format!("@{path}/sub/")]);
        assert_eq!(complete(&[&format!("--template=@{path}/a")]), [format!("--template=@{path}/a.jinja")]);
        let relative_to_cwd = complete_last_argument(&["--template".into(), "@a".into()], Some(path));
        assert_eq!(relative_to_cwd, [Completion::new("@a.jinja", "")]);
        assert!(complete(&["--template", "<Row>"]).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn help_fits_a_terminal() {
        let usage = usage();
        assert!(usage.lines().count() < 32);
        assert!(usage.lines().all(|line| line.chars().count() <= 80), "{usage}");
        assert!(usage.contains("\n  -p, --prompt TEXT     the question, in the search bar\n"), "{usage}");
        assert!(usage.contains("\n  --output-fields-json  print the fields"), "{usage}");
    }
}
