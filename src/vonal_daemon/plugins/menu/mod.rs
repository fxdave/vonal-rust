//! Asks the user what `vonalc menu` wants to know, and sends back the answer.
//!
//! While a menu is open it owns the window: the other plugins don't run,
//! and the query filters the items of the menu.

use std::time::{Duration, Instant};

use egui::{Color32, Event, Key, Modifiers, Ui};

use super::{CommandContext, Plugin, PluginClient, PluginContext};
use crate::{
    common::PluginOutput,
    config::{ConfigBuilder, ConfigError},
    theme::list::{List, ListState},
};
use args::{format_reply, MenuArgs, Parsed, USAGE};
use request::{AnswerValue, MenuReply, Pick, Question, QuestionKind};

mod args;
mod request;

const DEFAULT_LIST_LENGTH: usize = 10;
/// How often it's checked whether the client is still waiting
const CLIENT_CHECK_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Menu {
    active: Option<ActiveMenu>,
    config_list_length: usize,
}

struct ActiveMenu {
    /// The questions, and how the answers are printed
    args: MenuArgs,
    client: PluginClient,
    deadline: Option<Instant>,
    /// The index of the asked question
    step: usize,
    answers: Vec<AnswerValue>,
    /// The question is just asked, the query and the list have to be set up
    fresh: bool,
    previous_query: String,
    /// Which options are picked in a multi question
    picked: Vec<bool>,
    /// Typed answers added to a multi question
    typed: Vec<String>,
    /// Why the answer isn't accepted
    error: Option<String>,
    /// The answer given before going back to the question
    restore: Option<AnswerValue>,
}

/// What the user did in this frame
enum Action {
    Answer(AnswerValue),
    Toggle(usize),
    AddTyped(String),
    Back,
}

impl Menu {
    pub fn new() -> Self {
        Self {
            config_list_length: DEFAULT_LIST_LENGTH,
            ..Default::default()
        }
    }

    /// Asks the new menu. A menu that's still open is cancelled.
    fn start(&mut self, args: MenuArgs, client: PluginClient) {
        self.cancel();
        let deadline = args
            .request
            .timeout
            .and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds)));
        self.active = Some(ActiveMenu {
            args,
            client,
            deadline,
            step: 0,
            answers: Vec::new(),
            fresh: true,
            previous_query: String::new(),
            picked: Vec::new(),
            typed: Vec::new(),
            error: None,
            restore: None,
        });
    }

    fn cancel(&mut self) {
        if let Some(menu) = self.active.take() {
            menu.client.reply(format_reply(&menu.args, MenuReply::Cancelled));
        }
    }

    fn finish(&mut self, ctx: &mut PluginContext<'_>, reply: MenuReply) {
        if let Some(menu) = self.active.take() {
            menu.client.reply(format_reply(&menu.args, reply));
        }
        ctx.query.clear();
        ctx.gl_window.set_visible(false);
    }
}

impl Plugin for Menu {
    fn command_name(&self) -> Option<&'static str> {
        Some("menu")
    }

    fn run_command(
        &mut self,
        args: Vec<String>,
        stdin: Option<String>,
        client: PluginClient,
        ctx: &mut CommandContext<'_>,
    ) {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match args::parse(&args, stdin.as_deref()) {
            Ok(Parsed::Menu(args)) => {
                ctx.query.clear();
                self.start(args, client);
                ctx.show_window();
            }
            Ok(Parsed::Help) => client.reply(PluginOutput::stdout(USAGE.into())),
            Ok(Parsed::NeedsStdin) => client.ask_for_stdin(),
            Err(error) => client.reply(PluginOutput::error(error)),
        }
    }

    /// While a menu is open it owns the window
    fn is_modal(&self) -> bool {
        self.active.is_some()
    }

    /// Nobody answers the menu
    fn window_hidden(&mut self, ctx: &mut CommandContext<'_>) {
        if self.is_modal() {
            self.cancel();
            ctx.query.clear();
        }
    }

    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        builder.group("menu_plugin", |builder| {
            self.config_list_length = builder.get_or_create("list_length", DEFAULT_LIST_LENGTH)?;
            Ok(())
        })?;
        Ok(builder)
    }

    fn before_search(&mut self, ctx: &mut PluginContext<'_>) {
        let Some(menu) = self.active.as_mut() else {
            return;
        };

        if menu.client.is_gone() {
            // the script was stopped, nobody waits for the answer
            if let Some(menu) = self.active.take() {
                menu.client.abandon();
            }
            ctx.query.clear();
            ctx.gl_window.set_visible(false);
            return;
        }
        if menu
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return self.finish(ctx, MenuReply::TimedOut);
        }
        let check_after = menu
            .deadline
            .map(|deadline| deadline.saturating_duration_since(Instant::now()))
            .map_or(CLIENT_CHECK_INTERVAL, |left| {
                left.min(CLIENT_CHECK_INTERVAL)
            });
        ctx.egui_ctx.request_repaint_after(check_after);

        let question = &menu.args.request.questions[menu.step];
        if menu.fresh {
            menu.fresh = false;
            menu.error = None;
            let setup = Setup::new(question, menu.restore.take());
            menu.picked = setup.picked;
            menu.typed = setup.typed;
            *ctx.query = setup.query;
            ctx.move_cursor_to_end();
            ListState::reset(ctx.egui_ctx, setup.row);
        } else if *ctx.query != menu.previous_query {
            // the filtered list changed, start from its top
            menu.error = None;
            ListState::reset(ctx.egui_ctx, 0);
        }
        menu.previous_query = ctx.query.clone();

        let progress = match menu.args.request.questions.len() {
            1 => String::new(),
            count => format!("({}/{count}) ", menu.step + 1),
        };
        let prompt: &str = match (question.prompt.as_str(), question.kind) {
            ("", QuestionKind::Password) => "Password",
            ("", QuestionKind::Number) => "Number",
            ("", QuestionKind::Text) => "Type something",
            ("", _) => "Search",
            (prompt, _) => prompt,
        };
        ctx.set_placeholder(format!("{progress}{prompt}"));
        if question.kind == QuestionKind::Password {
            ctx.mask_query();
        }
    }

    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) {
        let Some(menu) = self.active.as_mut() else {
            return;
        };
        if menu.fresh {
            // the next frame sets up the question
            ui.ctx().request_repaint();
            return;
        }
        let question = &menu.args.request.questions[menu.step];
        let query = ctx.query.clone();
        let mut action = None;

        // header
        let has_steps = menu.args.request.questions.len() > 1;
        if has_steps || (!query.is_empty() && !question.prompt.is_empty()) {
            ui.horizontal(|ui| {
                if has_steps && menu.step > 0 && ui.small_button("Back (Alt+Left)").clicked() {
                    action = Some(Action::Back);
                }
                if !query.is_empty() {
                    ui.colored_label(Color32::from_gray(140), &question.prompt);
                }
            });
        }
        if has_steps && menu.step > 0 && key_pressed(ui, Key::ArrowLeft, |m| m.alt) {
            action = Some(Action::Back);
        }
        if let Some(error) = &menu.error {
            ui.colored_label(Color32::from_rgb(255, 120, 120), error);
        }

        let submit_all = key_pressed(ui, Key::Enter, |m| m.command);
        let list_length = self.config_list_length.max(1);

        match question.kind {
            QuestionKind::Select | QuestionKind::Confirm => {
                let matches = filter(question, &query);
                let offer_typed = question.allow_text
                    && !query.is_empty()
                    && !question.options.iter().any(|option| option.label == query);
                ui.add(List::new().with_limit(list_length).with_builder(|list_ui| {
                    for &index in &matches {
                        list_ui.row(|rui| {
                            let option = &question.options[index];
                            if rui.primary_action(&option.label).activated {
                                action = Some(Action::Answer(answer_of(question, index)));
                            }
                        });
                    }
                    if offer_typed {
                        list_ui.row(|rui| {
                            if rui.secondary_action(&format!("Use \"{query}\"")).activated {
                                action = Some(Action::Answer(AnswerValue::Picked(vec![Pick {
                                    index: None,
                                    value: query.clone(),
                                }])));
                            }
                        });
                    }
                    if matches.is_empty() && !offer_typed {
                        list_ui.passive_row(|ui| {
                            ui.colored_label(Color32::from_gray(140), "No match");
                        });
                    }
                }));
            }
            QuestionKind::Multi => {
                let matches = filter(question, &query);
                let offer_typed = question.allow_text && !query.is_empty();
                let count = menu.picked.iter().filter(|p| **p).count() + menu.typed.len();
                ui.add(List::new().with_limit(list_length).with_builder(|list_ui| {
                    for &index in &matches {
                        list_ui.row(|rui| {
                            let mark = if menu.picked[index] { "[x]" } else { "[ ]" };
                            let label = format!("{mark} {}", question.options[index].label);
                            if rui.primary_action(&label).activated {
                                action = Some(Action::Toggle(index));
                            }
                        });
                    }
                    if offer_typed {
                        list_ui.row(|rui| {
                            if rui.secondary_action(&format!("Add \"{query}\"")).activated {
                                action = Some(Action::AddTyped(query.clone()));
                            }
                        });
                    }
                    list_ui.row(|rui| {
                        let done = format!("Done, {count} picked (Ctrl+Enter)");
                        if rui.secondary_action(&done).activated {
                            action = Some(Action::Answer(AnswerValue::Picked(Vec::new())));
                        }
                    });
                    for typed in &menu.typed {
                        list_ui.passive_row(|ui| {
                            ui.colored_label(Color32::from_gray(140), format!("[x] {typed}"));
                        });
                    }
                }));
                if submit_all {
                    action = Some(Action::Answer(AnswerValue::Picked(Vec::new())));
                }
                // the picks are collected when it's answered
                if let Some(Action::Answer(_)) = action {
                    action = Some(Action::Answer(AnswerValue::Picked(multi_picks(
                        question,
                        &menu.picked,
                        &menu.typed,
                    ))));
                }
            }
            QuestionKind::Text | QuestionKind::Password | QuestionKind::Number => {
                ui.add(List::new().with_builder(|list_ui| {
                    list_ui.row(|rui| {
                        if rui.primary_action("Submit (Enter)").activated {
                            action = Some(Action::Answer(AnswerValue::Text(query.clone())));
                        }
                    });
                }));
            }
        }

        match action {
            None => {}
            Some(Action::Back) => {
                menu.step -= 1;
                menu.restore = menu.answers.pop();
                menu.fresh = true;
                ui.ctx().request_repaint();
            }
            Some(Action::Toggle(index)) => {
                menu.picked[index] = !menu.picked[index];
            }
            Some(Action::AddTyped(text)) => {
                if !menu.typed.contains(&text) {
                    menu.typed.push(text);
                }
                ctx.query.clear();
            }
            Some(Action::Answer(answer)) => match check_answer(question, answer) {
                Err(error) => menu.error = Some(error),
                Ok(answer) => {
                    menu.answers.push(answer);
                    if menu.step + 1 < menu.args.request.questions.len() {
                        menu.step += 1;
                        menu.fresh = true;
                        ui.ctx().request_repaint();
                    } else {
                        let answers = std::mem::take(&mut menu.answers);
                        self.finish(ctx, MenuReply::Answered(answers));
                    }
                }
            },
        }

        ctx.break_flow();
    }
}

/// Whether the key was pressed with the modifiers.
/// The modifiers are read from the event, because a quick shortcut is
/// already released when the frame starts.
fn key_pressed(ui: &Ui, key: Key, modifiers: impl Fn(&Modifiers) -> bool) -> bool {
    ui.input(|i| {
        i.events.iter().any(|event| {
            matches!(event, Event::Key { key: k, pressed: true, modifiers: m, .. } if *k == key && modifiers(m))
        })
    })
}

/// How a question starts: with the defaults, or with the answer given before going back
#[derive(Debug, PartialEq)]
struct Setup {
    picked: Vec<bool>,
    typed: Vec<String>,
    query: String,
    row: i32,
}

impl Setup {
    fn new(question: &Question, previous: Option<AnswerValue>) -> Self {
        let is_default = |index: usize| {
            let option = &question.options[index];
            question.defaults.iter().any(|default| option.is(default))
        };
        let default_text = || match question.kind {
            QuestionKind::Text | QuestionKind::Number => {
                question.defaults.first().cloned().unwrap_or_default()
            }
            _ => String::new(),
        };
        let default_row = || match question.kind {
            QuestionKind::Select | QuestionKind::Confirm => {
                (0..question.options.len()).position(is_default).unwrap_or(0) as i32
            }
            _ => 0,
        };

        let mut setup = Self {
            picked: (0..question.options.len()).map(is_default).collect(),
            typed: Vec::new(),
            query: default_text(),
            row: default_row(),
        };
        match previous {
            Some(AnswerValue::Picked(picks)) => {
                setup.picked = vec![false; question.options.len()];
                for pick in picks {
                    match pick.index {
                        Some(index) if index < setup.picked.len() => {
                            setup.picked[index] = true;
                            setup.row = index as i32;
                        }
                        Some(_) => {}
                        None if question.kind == QuestionKind::Multi => setup.typed.push(pick.value),
                        None => setup.query = pick.value,
                    }
                }
                if question.kind == QuestionKind::Multi {
                    setup.row = 0;
                }
            }
            Some(AnswerValue::Text(text)) => setup.query = text,
            Some(AnswerValue::Number(number)) => setup.query = number.to_string(),
            Some(AnswerValue::Bool(yes)) => setup.row = if yes { 0 } else { 1 },
            None => {}
        }
        setup
    }
}

/// The options whose label contains every word of the query, ignoring case
fn filter(question: &Question, query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    question
        .options
        .iter()
        .enumerate()
        .filter(|(_, option)| {
            let label = option.label.to_lowercase();
            words.iter().all(|word| label.contains(word))
        })
        .map(|(index, _)| index)
        .collect()
}

fn answer_of(question: &Question, index: usize) -> AnswerValue {
    let value = question.options[index].value.clone();
    match question.kind {
        QuestionKind::Confirm => AnswerValue::Bool(value == "yes"),
        _ => AnswerValue::Picked(vec![Pick {
            index: Some(index),
            value,
        }]),
    }
}

fn multi_picks(question: &Question, picked: &[bool], typed: &[String]) -> Vec<Pick> {
    let options = question
        .options
        .iter()
        .zip(picked)
        .enumerate()
        .filter(|(_, (_, picked))| **picked)
        .map(|(index, (option, _))| Pick {
            index: Some(index),
            value: option.value.clone(),
        });
    let typed = typed.iter().map(|text| Pick {
        index: None,
        value: text.clone(),
    });
    options.chain(typed).collect()
}

/// Checks the answer and converts the typed text to the type of the question
fn check_answer(question: &Question, answer: AnswerValue) -> Result<AnswerValue, String> {
    let default = question.defaults.first();
    match (question.kind, answer) {
        (QuestionKind::Multi, AnswerValue::Picked(picks))
            if picks.is_empty() && question.required =>
        {
            Err("Pick at least one".into())
        }
        (QuestionKind::Number, AnswerValue::Text(text)) => {
            let text = match (text.trim(), default) {
                ("", Some(default)) => default.clone(),
                (text, _) => text.to_string(),
            };
            match text.parse::<f64>() {
                Ok(number) if number.is_finite() => Ok(AnswerValue::Number(number)),
                _ if text.is_empty() => Err("Type a number".into()),
                _ => Err(format!("\"{text}\" is not a number")),
            }
        }
        (_, AnswerValue::Text(text)) if text.is_empty() && question.required => {
            Err("An answer is required".into())
        }
        (_, answer) => Ok(answer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use request::Choice;

    fn question(kind: QuestionKind, options: &[&str]) -> Question {
        Question {
            kind,
            options: options.iter().map(|o| Choice::parse(o)).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn filters_by_every_word() {
        let question = question(QuestionKind::Select, &["Red apple", "green Apple", "pear"]);
        assert_eq!(filter(&question, ""), [0, 1, 2]);
        assert_eq!(filter(&question, "APP"), [0, 1]);
        assert_eq!(filter(&question, "app gr"), [1]);
        assert!(filter(&question, "plum").is_empty());
    }

    #[test]
    fn starts_with_the_default() {
        let mut select = question(QuestionKind::Select, &["a", "Bee\tb"]);
        assert_eq!(Setup::new(&select, None).row, 0);
        select.defaults = vec!["b".into()];
        assert_eq!(Setup::new(&select, None).row, 1);
        select.defaults = vec!["Bee".into()];
        assert_eq!(Setup::new(&select, None).row, 1);

        let mut multi = select.clone();
        multi.kind = QuestionKind::Multi;
        assert_eq!(Setup::new(&multi, None).picked, [false, true]);

        let mut text = question(QuestionKind::Text, &[]);
        text.defaults = vec!["Anon".into()];
        assert_eq!(Setup::new(&text, None).query, "Anon");
    }

    #[test]
    fn restores_the_previous_answer() {
        let pick = |index, value: &str| Pick {
            index,
            value: value.into(),
        };
        let mut multi = question(QuestionKind::Multi, &["a", "b", "c"]);
        multi.defaults = vec!["a".into()];
        let previous = AnswerValue::Picked(vec![pick(Some(1), "b"), pick(None, "z")]);
        let setup = Setup::new(&multi, Some(previous));
        assert_eq!(setup.picked, [false, true, false]);
        assert_eq!(setup.typed, ["z"]);

        let select = question(QuestionKind::Select, &["a", "b", "c"]);
        let setup = Setup::new(&select, Some(AnswerValue::Picked(vec![pick(Some(2), "c")])));
        assert_eq!(setup.row, 2);

        let confirm = question(QuestionKind::Confirm, &["Yes\tyes", "No\tno"]);
        assert_eq!(Setup::new(&confirm, Some(AnswerValue::Bool(false))).row, 1);

        let text = question(QuestionKind::Text, &[]);
        let setup = Setup::new(&text, Some(AnswerValue::Text("hi".into())));
        assert_eq!(setup.query, "hi");
    }

    #[test]
    fn checks_answers() {
        let mut number = question(QuestionKind::Number, &[]);
        let text = |t: &str| AnswerValue::Text(t.into());
        assert_eq!(
            check_answer(&number, text(" 2.5 ")),
            Ok(AnswerValue::Number(2.5))
        );
        assert!(check_answer(&number, text("two")).is_err());
        assert!(check_answer(&number, text("")).is_err());
        number.defaults = vec!["7".into()];
        assert_eq!(
            check_answer(&number, text("")),
            Ok(AnswerValue::Number(7.0))
        );

        let mut name = question(QuestionKind::Text, &[]);
        assert_eq!(check_answer(&name, text("")), Ok(text("")));
        name.required = true;
        assert!(check_answer(&name, text("")).is_err());

        let mut multi = question(QuestionKind::Multi, &["a"]);
        assert!(check_answer(&multi, AnswerValue::Picked(vec![])).is_ok());
        multi.required = true;
        assert!(check_answer(&multi, AnswerValue::Picked(vec![])).is_err());
    }

    #[test]
    fn collects_multi_picks() {
        let question = question(QuestionKind::Multi, &["a", "B\tb", "c"]);
        let picks = multi_picks(&question, &[false, true, true], &["d".into()]);
        let values: Vec<_> = picks.iter().map(|p| (p.index, p.value.as_str())).collect();
        assert_eq!(values, [(Some(1), "b"), (Some(2), "c"), (None, "d")]);
    }

    #[test]
    fn confirm_answers_a_bool() {
        let confirm = question(QuestionKind::Confirm, &["Yes\tyes", "No\tno"]);
        assert_eq!(answer_of(&confirm, 0), AnswerValue::Bool(true));
        assert_eq!(answer_of(&confirm, 1), AnswerValue::Bool(false));
    }
}
