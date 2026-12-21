//! Asks the user what `vonalc menu` wants to know, and sends back the answer.
//!
//! While a menu is open it owns the window: the other plugins don't run,
//! and the query filters the items of the menu.
//!
//! A plain menu looks like the results of any plugin. Icons, descriptions,
//! sections, colors, actions, buttons and forms are optional.

use std::time::{Duration, Instant};

use egui::{vec2, Color32, Event, Key, Modifiers, Ui};

use super::{CommandContext, Plugin, PluginClient, PluginContext};
use crate::{
    common::PluginOutput,
    config::{ConfigBuilder, ConfigError},
    theme::list::{
        icon, section_title, show_picture, Emphasis, List, ListState, ListUi, CONTROL_HEIGHT,
        ICON_SIZE, LABEL_WIDTH,
    },
};
use args::{format_reply, MenuArgs, Parsed, USAGE};
use request::{AnswerValue, Choice, MenuReply, Pick, Question, QuestionKind};

mod args;
mod request;

const DEFAULT_LIST_LENGTH: usize = 10;
/// How often it's checked whether the client is still waiting
const CLIENT_CHECK_INTERVAL: Duration = Duration::from_millis(500);
/// The biggest picture of `--image`, in points
const PICTURE_HEIGHT: f32 = 160.0;
/// Above a section title, in points
const SECTION_GAP: f32 = 8.0;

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
    /// Which options are chosen on a page of buttons, for each question
    chosen: Vec<Vec<bool>>,
    /// Why the answer isn't accepted
    error: Option<String>,
    /// The answer given before going back to the question
    restore: Option<AnswerValue>,
}

impl ActiveMenu {
    fn question(&self) -> &Question {
        &self.args.request.questions[self.step]
    }

    /// Every question is on one page
    fn is_form(&self) -> bool {
        self.args.request.form.is_some()
    }
}

/// What the user did in this frame
#[derive(Debug, PartialEq)]
enum Action {
    Answer(AnswerValue),
    /// The answer of an action, with its index
    Act(usize, AnswerValue),
    Toggle(usize),
    AddTyped(String),
    RemoveTyped(usize),
    /// The buttons of a page are answered
    Submit,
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
            chosen: Vec::new(),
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

        if menu.fresh {
            menu.fresh = false;
            menu.error = None;
            if menu.is_form() || menu.question().buttons {
                set_up_buttons(menu, ctx);
            } else {
                let restore = menu.restore.take();
                let setup = Setup::new(menu.question(), restore);
                menu.picked = setup.picked;
                menu.typed = setup.typed;
                *ctx.query = setup.query;
                ctx.move_cursor_to_end();
                ListState::reset(ctx.egui_ctx, setup.row);
            }
        } else if *ctx.query != menu.previous_query {
            // the filtered list changed, start from its top
            menu.error = None;
            if !menu.is_form() && !menu.question().buttons {
                ListState::reset(ctx.egui_ctx, 0);
            }
        }
        menu.previous_query = ctx.query.clone();
        if !menu.is_form() && shortcut_pressed(ctx.egui_ctx, menu.question()).is_some() {
            // the key of an action isn't typed, like the t of Alt+t
            ctx.egui_ctx
                .input_mut(|input| input.events.retain(|event| !matches!(event, Event::Text(_))));
        }

        if let Some(form) = &menu.args.request.form {
            if !form.prompt.is_empty() {
                ctx.set_placeholder(form.prompt.clone());
            }
            return;
        }
        let question = menu.question();
        let progress = match menu.args.request.questions.len() {
            1 => String::new(),
            count => format!("({}/{count}) ", menu.step + 1),
        };
        let prompt = match (question.prompt.as_str(), question.kind) {
            ("", QuestionKind::Password) => "Password",
            ("", QuestionKind::Number) => "Number",
            ("", QuestionKind::Text) => "Type something",
            // like any plugin: the configured placeholder
            ("", _) if progress.is_empty() => "",
            ("", _) => "Search",
            (prompt, _) => prompt,
        };
        if !prompt.is_empty() {
            ctx.set_placeholder(format!("{progress}{prompt}"));
        }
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
        let query = ctx.query.clone();
        let list_length = menu
            .args
            .request
            .lines
            .unwrap_or(self.config_list_length)
            .max(1);

        let action = if menu.is_form() || menu.question().buttons {
            show_buttons(ui, menu)
        } else {
            show_list(ui, menu, &query, list_length)
        };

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
            Some(Action::RemoveTyped(index)) => {
                menu.typed.remove(index);
            }
            Some(Action::Act(index, answer)) => match check_answer(menu.question(), answer, false) {
                Err(error) => menu.error = Some(error),
                Ok(answer) => {
                    let mut answers = std::mem::take(&mut menu.answers);
                    answers.push(answer);
                    self.finish(
                        ctx,
                        MenuReply::Answered {
                            answers,
                            action: Some(index),
                            query,
                        },
                    );
                }
            },
            Some(Action::Submit) => {
                let questions: Vec<usize> = match menu.is_form() {
                    true => (0..menu.args.request.questions.len()).collect(),
                    false => vec![menu.step],
                };
                let mut answers = Vec::new();
                for index in questions {
                    let question = &menu.args.request.questions[index];
                    match check_answer(question, chosen_answer(question, &menu.chosen[index]), true) {
                        Ok(answer) => answers.push(answer),
                        Err(error) => {
                            menu.error = Some(error);
                            answers.clear();
                            break;
                        }
                    }
                }
                if menu.error.is_none() {
                    self.answered(ctx, answers, query);
                }
            }
            Some(Action::Answer(answer)) => match check_answer(menu.question(), answer, false) {
                Err(error) => menu.error = Some(error),
                Ok(answer) => self.answered(ctx, vec![answer], query),
            },
        }

        ctx.break_flow();
    }
}

impl Menu {
    /// The answers of the asked page: the next question is asked, or the
    /// menu is done
    fn answered(&mut self, ctx: &mut PluginContext<'_>, answers: Vec<AnswerValue>, query: String) {
        let Some(menu) = self.active.as_mut() else {
            return;
        };
        let count = answers.len();
        menu.answers.extend(answers);
        if menu.step + count < menu.args.request.questions.len() && !menu.is_form() {
            menu.step += count;
            menu.fresh = true;
            ctx.egui_ctx.request_repaint();
        } else {
            let answers = std::mem::take(&mut menu.answers);
            self.finish(
                ctx,
                MenuReply::Answered {
                    answers,
                    action: None,
                    query,
                },
            );
        }
    }

}

/// The first rows of a page: going back, the prompt, the message, the
/// picture and the error
fn show_top(list: &mut ListUi, menu: &ActiveMenu, query: &str, action: &mut Option<Action>) {
    let question = menu.question();
    let has_steps = menu.args.request.questions.len() > 1 && !menu.is_form();
    let show_prompt = !query.is_empty() && !question.prompt.is_empty();
    if has_steps || show_prompt {
        list.passive_row(|ui| {
            ui.horizontal(|ui| {
                if has_steps && menu.step > 0 && ui.small_button("Back (Alt+Left)").clicked() {
                    *action = Some(Action::Back);
                }
                if show_prompt {
                    ui.colored_label(Color32::from_gray(140), &question.prompt);
                }
            });
        });
    }
    let message = match &menu.args.request.form {
        Some(form) => &form.message,
        None => &question.message,
    };
    if !message.is_empty() {
        list.passive_row(|ui| {
            ui.colored_label(Color32::from_gray(160), message);
            ui.add_space(2.0);
        });
    }
    if let Some(image) = question.image.as_deref().filter(|_| !menu.is_form()) {
        list.passive_row(|ui| {
            let max_size = vec2(ui.available_width(), PICTURE_HEIGHT);
            if !show_picture(ui, image, max_size) {
                ui.colored_label(Color32::from_gray(120), format!("No picture at {image}"));
            }
            ui.add_space(4.0);
        });
    }
    if let Some(error) = &menu.error {
        list.passive_row(|ui| {
            ui.colored_label(Color32::from_rgb(255, 120, 120), error);
        });
    }
}

/// A question as a list, like the results of any plugin
fn show_list(ui: &mut Ui, menu: &mut ActiveMenu, query: &str, list_length: usize) -> Option<Action> {
    let mut action = None;
    let has_steps = menu.args.request.questions.len() > 1;
    if has_steps && menu.step > 0 && key_pressed(ui, Key::ArrowLeft, |m| m.alt) {
        action = Some(Action::Back);
    }
    let submit_all = key_pressed(ui, Key::Enter, |m| m.command);
    let shortcut = shortcut_pressed(ui.ctx(), menu.question());
    // the action of a button, and the option of its row
    let mut clicked: Option<(usize, usize)> = None;
    let mut focused_option = None;

    let menu_ref = &*menu;
    let question = menu_ref.question();
    ui.add(List::new().with_limit(list_length).with_builder(|list| {
        show_top(list, menu_ref, query, &mut action);
        match question.kind {
            QuestionKind::Select | QuestionKind::Confirm | QuestionKind::Multi => {
                let multi = question.kind == QuestionKind::Multi;
                let shown = filter(question, query);
                let items = Items {
                    question,
                    picked: &menu_ref.picked,
                };
                items.show(list, &shown, |index, item_action| match item_action {
                    ItemAction::Activated if multi => action = Some(Action::Toggle(index)),
                    ItemAction::Activated => {
                        action = Some(Action::Answer(answer_of(question, index)))
                    }
                    ItemAction::Action(slot) => clicked = Some((slot, index)),
                    ItemAction::Focused => focused_option = Some(index),
                });

                let typed_exists = question.options.iter().any(|option| option.label == query);
                let offer_typed = question.allow_text && !query.is_empty() && (multi || !typed_exists);
                if offer_typed {
                    list.row(|row| {
                        let name = match multi {
                            true => format!("Add \"{query}\""),
                            false => format!("Use \"{query}\""),
                        };
                        if row.secondary_action(&name).activated {
                            action = Some(match multi {
                                true => Action::AddTyped(query.to_string()),
                                false => Action::Answer(typed_answer(query)),
                            });
                        }
                    });
                }
                if multi {
                    for (index, typed) in menu_ref.typed.iter().enumerate() {
                        list.row(|row| {
                            if row.check_action(typed, true, Emphasis::Normal).activated {
                                action = Some(Action::RemoveTyped(index));
                            }
                        });
                    }
                    let count = menu_ref.picked.iter().filter(|p| **p).count() + menu_ref.typed.len();
                    list.row(|row| {
                        let done = format!("Done, {count} picked (Ctrl+Enter)");
                        if row.secondary_action(&done).activated {
                            action = Some(Action::Submit);
                        }
                    });
                } else if shown.is_empty() && !offer_typed {
                    list.passive_row(|ui| {
                        ui.colored_label(Color32::from_gray(140), "No match");
                    });
                }
            }
            QuestionKind::Text | QuestionKind::Password | QuestionKind::Number => {
                list.row(|row| {
                    if row.primary_action("Submit (Enter)").activated {
                        action = Some(Action::Answer(AnswerValue::Text(query.to_string())));
                    }
                });
            }
        }
    }));

    let multi = question.kind == QuestionKind::Multi;
    if multi && (submit_all || action == Some(Action::Submit)) {
        // the picks are collected when it's answered
        action = Some(Action::Answer(AnswerValue::Picked(multi_picks(
            question,
            &menu.picked,
            &menu.typed,
        ))));
    }
    // an action answers with its item, or with what's typed
    let act = clicked.map(|(slot, index)| (slot, Some(index))).or(shortcut.map(|slot| (slot, focused_option)));
    if let Some((slot, option)) = act {
        let answer = match (question.kind, option) {
            (QuestionKind::Multi, option) => {
                let picks = multi_picks(question, &menu.picked, &menu.typed);
                match (picks.is_empty(), option) {
                    (true, Some(index)) => Some(answer_of(question, index)),
                    _ => Some(AnswerValue::Picked(picks)),
                }
            }
            (QuestionKind::Text | QuestionKind::Password | QuestionKind::Number, _) => {
                Some(AnswerValue::Text(query.to_string()))
            }
            (_, Some(index)) => Some(answer_of(question, index)),
            (_, None) if question.allow_text && !query.is_empty() => Some(typed_answer(query)),
            (_, None) => None,
        };
        if let Some(answer) = answer {
            action = Some(Action::Act(slot, answer));
        }
    }
    action
}

/// What happened to an item
enum ItemAction {
    Activated,
    /// The button of an action was clicked
    Action(usize),
    /// It has the keyboard focus
    Focused,
}

/// The options of a question in a list
struct Items<'a> {
    question: &'a Question,
    /// The checked ones of a multi question
    picked: &'a [bool],
}

impl<'a> Items<'a> {
    /// Shows the options at the indexes of `shown`
    fn show(&self, list: &mut ListUi, shown: &[usize], mut on: impl FnMut(usize, ItemAction)) {
        let options = &self.question.options;
        let has_icons = options.iter().any(|option| option.icon.is_some());
        // a passive row is shown with the selectable row next to it, so
        // titles scroll with their items
        let mut rows = Vec::with_capacity(shown.len());
        let mut next = list.next_row();
        for &index in shown {
            rows.push(next);
            if options[index].is_selectable() {
                next += 1;
            }
        }
        let last_row = (next - 1).max(0);
        let mut first = true;

        for (&index, &row) in shown.iter().zip(&rows) {
            let option = &options[index];
            if !option.is_selectable() {
                if !list.is_row_visible(row.min(last_row)) {
                    continue;
                }
                list.passive_row(|ui| {
                    if option.header {
                        if !first {
                            ui.add_space(SECTION_GAP);
                        }
                        section_title(ui, &option.label);
                    } else {
                        ui.horizontal(|ui| {
                            if has_icons {
                                icon(ui, option.icon.as_deref(), ICON_SIZE);
                            }
                            ui.colored_label(Color32::from_gray(130), &option.label);
                            if !option.description.is_empty() {
                                ui.colored_label(Color32::from_gray(100), &option.description);
                            }
                        });
                    }
                });
                first = false;
                continue;
            }
            let mut shown_now = false;
            list.row(|row| {
                shown_now = true;
                if has_icons {
                    row.icon(option.icon.as_deref());
                }
                let emphasis = emphasis(option);
                let activated = match self.question.kind {
                    QuestionKind::Multi => {
                        row.check_action(&option.label, self.picked[index], emphasis)
                    }
                    _ => row.item_action(&option.label, emphasis),
                }
                .activated;
                if activated {
                    on(index, ItemAction::Activated);
                }
                if !option.description.is_empty() {
                    row.hint(&option.description);
                }
                let focused = row.focused;
                for (slot, menu_action) in self.question.actions.iter().enumerate() {
                    let Some(menu_action) = menu_action.as_ref().filter(|a| !a.label.is_empty())
                    else {
                        continue;
                    };
                    let name = match (focused, menu_action.shortcut) {
                        (true, Some(shortcut)) => format!("{} ({shortcut})", menu_action.label),
                        _ => menu_action.label.clone(),
                    };
                    if row.secondary_action(&name).activated {
                        on(index, ItemAction::Action(slot));
                    }
                }
                if focused {
                    on(index, ItemAction::Focused);
                }
            });
            if shown_now {
                first = false;
            }
        }
    }
}

fn emphasis(option: &Choice) -> Emphasis {
    match (option.urgent, option.active) {
        (true, _) => Emphasis::Urgent,
        (false, true) => Emphasis::Active,
        _ => Emphasis::Normal,
    }
}

/// Sets up a page of buttons: what's chosen first, and which button has
/// the keyboard
fn set_up_buttons(menu: &mut ActiveMenu, ctx: &mut PluginContext<'_>) {
    let questions = &menu.args.request.questions;
    menu.chosen = questions
        .iter()
        .map(|question| {
            let mut chosen = Setup::new(question, None).picked;
            match question.kind {
                // only one
                QuestionKind::Select => {
                    let first = question.selected_row.or(chosen.iter().position(|c| *c));
                    chosen = (0..chosen.len()).map(|i| Some(i) == first).collect();
                }
                QuestionKind::Confirm if !chosen.contains(&true) => chosen = vec![false, true],
                _ => {}
            }
            chosen
        })
        .collect();
    let first = match menu.is_form() {
        true => 0,
        false => menu.step,
    };
    let col = buttons(&questions[first])
        .iter()
        .position(|&index| menu.chosen[first][index])
        .filter(|_| questions[first].kind != QuestionKind::Multi)
        .unwrap_or(0);
    ctx.query.clear();
    ListState {
        row: 0,
        col: col as i32,
        activate: false,
    }
    .store(ctx.egui_ctx);
}

/// The indexes of the options which are buttons
fn buttons(question: &Question) -> Vec<usize> {
    (0..question.options.len())
        .filter(|&index| question.options[index].is_selectable())
        .collect()
}

/// A question as buttons, or every question as a form
fn show_buttons(ui: &mut Ui, menu: &mut ActiveMenu) -> Option<Action> {
    let mut action = None;
    if key_pressed(ui, Key::Enter, |m| m.command) {
        action = Some(Action::Submit);
    }
    let form = menu.is_form();
    let indexes: Vec<usize> = match form {
        true => (0..menu.args.request.questions.len()).collect(),
        false => vec![menu.step],
    };
    // a select or confirm alone is answered by its button
    let question = menu.question();
    let instant = !form && question.kind != QuestionKind::Multi;
    let label_width = ui.fonts(|fonts| {
        let font = egui::TextStyle::Body.resolve(ui.style());
        indexes
            .iter()
            .map(|&i| {
                let prompt = &menu.args.request.questions[i].prompt;
                fonts.layout_no_wrap(prompt.clone(), font.clone(), Color32::WHITE).size().x + 16.0
            })
            .fold(LABEL_WIDTH, f32::max)
    });

    let menu_ref = &*menu;
    let mut chosen = menu_ref.chosen.clone();
    ui.add(List::new().with_builder(|list| {
        show_top(list, menu_ref, "", &mut action);
        for &index in &indexes {
            let question = &menu_ref.args.request.questions[index];
            let chosen = &mut chosen[index];
            let buttons = buttons(question);
            list.row(|row| {
                if form {
                    row.setting_label_with_width(&question.prompt, label_width);
                }
                let names: Vec<&str> = buttons
                    .iter()
                    .map(|&i| question.options[i].label.as_str())
                    .collect();
                if question.kind == QuestionKind::Multi {
                    let mut flags: Vec<bool> = buttons.iter().map(|&i| chosen[i]).collect();
                    let mut toggles: Vec<(&str, &mut bool)> =
                        names.iter().copied().zip(flags.iter_mut()).collect();
                    row.toggles(&mut toggles);
                    for (&i, flag) in buttons.iter().zip(flags) {
                        chosen[i] = flag;
                    }
                } else {
                    let selected: Vec<bool> = buttons.iter().map(|&i| chosen[i]).collect();
                    if let Some(clicked) = row.segmented(&names, &selected) {
                        for (n, &i) in buttons.iter().enumerate() {
                            chosen[i] = n == clicked;
                        }
                        if instant {
                            action = Some(Action::Submit);
                        }
                    }
                }
            });
        }
        if !instant {
            list.passive_row(|ui| ui.add_space(CONTROL_HEIGHT / 2.0));
            // Escape cancels it, so Down and Enter can't hit a Cancel
            list.row(|row| {
                let submit = match &menu_ref.args.request.form {
                    Some(form) => form.submit.as_str(),
                    None => "Done",
                };
                if row.filled_action(submit).activated {
                    action = Some(Action::Submit);
                }
            });
        }
    }));
    if chosen != menu.chosen {
        menu.error = None;
    }
    menu.chosen = chosen;
    action
}

/// The answer of a question of buttons
fn chosen_answer(question: &Question, chosen: &[bool]) -> AnswerValue {
    match question.kind {
        // Yes is the first
        QuestionKind::Confirm => AnswerValue::Bool(chosen.first() == Some(&true)),
        _ => AnswerValue::Picked(multi_picks(question, chosen, &[])),
    }
}

/// The index of the action whose key was pressed
fn shortcut_pressed(ctx: &egui::Context, question: &Question) -> Option<usize> {
    question.actions.iter().position(|action| {
        let shortcut = action.as_ref().and_then(|action| action.shortcut);
        shortcut.is_some_and(|shortcut| {
            ctx.input(|i| {
                i.events.iter().any(|event| {
                    matches!(event, Event::Key { key, pressed: true, modifiers, .. } if shortcut.matches(*key, modifiers))
                })
            })
        })
    })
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
            option.is_selectable() && question.defaults.iter().any(|default| option.is(default))
        };
        let default_text = || match question.kind {
            QuestionKind::Text | QuestionKind::Number => {
                question.defaults.first().cloned().unwrap_or_default()
            }
            _ => String::new(),
        };
        let default_row = || match question.kind {
            QuestionKind::Select | QuestionKind::Confirm => {
                let index = question
                    .selected_row
                    .filter(|&index| index < question.options.len())
                    .or_else(|| (0..question.options.len()).position(is_default));
                index.map_or(0, |index| row_of(question, index))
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
                            setup.row = row_of(question, index);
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

/// The row of the option in the whole list: titles and items which
/// can't be picked aren't rows
fn row_of(question: &Question, index: usize) -> i32 {
    question.options[..index]
        .iter()
        .filter(|option| option.is_selectable())
        .count() as i32
}

/// The options whose label, description or hidden words contain every word
/// of the query, ignoring case. A title is shown when an item after it is.
fn filter(question: &Question, query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let mut shown = Vec::new();
    let mut title = None;
    for (index, option) in question.options.iter().enumerate() {
        if option.header {
            title = Some(index);
            continue;
        }
        let text = format!("{} {} {}", option.label, option.description, option.meta).to_lowercase();
        if option.permanent || words.iter().all(|word| text.contains(word)) {
            shown.extend(title.take());
            shown.push(index);
        }
    }
    shown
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

fn typed_answer(query: &str) -> AnswerValue {
    AnswerValue::Picked(vec![Pick {
        index: None,
        value: query.to_string(),
    }])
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

/// Checks the answer and converts the typed text to the type of the
/// question. On a page of buttons, a select needs a chosen one too.
fn check_answer(
    question: &Question,
    answer: AnswerValue,
    buttons: bool,
) -> Result<AnswerValue, String> {
    let default = question.defaults.first();
    let name = match question.prompt.as_str() {
        "" => String::new(),
        prompt => format!("{prompt}: "),
    };
    match (question.kind, answer) {
        (QuestionKind::Multi, AnswerValue::Picked(picks))
            if picks.is_empty() && question.required =>
        {
            Err(format!("{name}Pick at least one"))
        }
        (QuestionKind::Select, AnswerValue::Picked(picks))
            if buttons && picks.is_empty() && question.required =>
        {
            Err(format!("{name}Choose one"))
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
    fn filters_descriptions_meta_titles_and_permanent_rows() {
        let question = question(
            QuestionKind::Select,
            &[
                "Fruit\0header\x1ftrue",
                "apple\0description\x1fred and sweet",
                "pear\0meta\x1fgreen",
                "Tools\0header\x1ftrue",
                "hammer",
                "Help\0permanent\x1ftrue",
            ],
        );
        assert_eq!(filter(&question, ""), [0, 1, 2, 3, 4, 5]);
        // Help is in the Tools section
        assert_eq!(filter(&question, "sweet"), [0, 1, 3, 5]);
        assert_eq!(filter(&question, "green"), [0, 2, 3, 5]);
        assert_eq!(filter(&question, "ham"), [3, 4, 5]);
        assert_eq!(filter(&question, "nothing"), [3, 5]);
    }

    #[test]
    fn rows_skip_titles() {
        let mut select = question(
            QuestionKind::Select,
            &["Title\0header\x1ftrue", "a", "note\0nonselectable\x1ftrue", "b"],
        );
        assert_eq!(row_of(&select, 1), 0);
        assert_eq!(row_of(&select, 3), 1);
        select.defaults = vec!["b".into()];
        assert_eq!(Setup::new(&select, None).row, 1);
        select.selected_row = Some(1);
        assert_eq!(Setup::new(&select, None).row, 0);
        // a title can't be a default
        select.defaults = vec!["Title".into()];
        select.selected_row = None;
        assert_eq!(Setup::new(&select, None).picked, [false; 4]);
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
            check_answer(&number, text(" 2.5 "), false),
            Ok(AnswerValue::Number(2.5))
        );
        assert!(check_answer(&number, text("two"), false).is_err());
        assert!(check_answer(&number, text(""), false).is_err());
        number.defaults = vec!["7".into()];
        assert_eq!(
            check_answer(&number, text(""), false),
            Ok(AnswerValue::Number(7.0))
        );

        let mut name = question(QuestionKind::Text, &[]);
        assert_eq!(check_answer(&name, text(""), false), Ok(text("")));
        name.required = true;
        assert!(check_answer(&name, text(""), false).is_err());

        let mut multi = question(QuestionKind::Multi, &["a"]);
        assert!(check_answer(&multi, AnswerValue::Picked(vec![]), false).is_ok());
        multi.required = true;
        assert!(check_answer(&multi, AnswerValue::Picked(vec![]), false).is_err());

        // a select of buttons may be left unchosen, unless it's required
        let mut select = question(QuestionKind::Select, &["a"]);
        select.prompt = "Size".into();
        assert!(check_answer(&select, AnswerValue::Picked(vec![]), true).is_ok());
        select.required = true;
        assert_eq!(
            check_answer(&select, AnswerValue::Picked(vec![]), true),
            Err("Size: Choose one".into())
        );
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
        assert_eq!(chosen_answer(&confirm, &[true, false]), AnswerValue::Bool(true));
        assert_eq!(chosen_answer(&confirm, &[false, true]), AnswerValue::Bool(false));
    }

    #[test]
    fn buttons_answer_what_is_chosen() {
        let select = question(QuestionKind::Select, &["Small\ts", "Big\tb"]);
        let answer = chosen_answer(&select, &[false, true]);
        assert_eq!(
            answer,
            AnswerValue::Picked(vec![Pick {
                index: Some(1),
                value: "b".into()
            }])
        );
        assert_eq!(chosen_answer(&select, &[false, false]), AnswerValue::Picked(vec![]));
        let titled = question(QuestionKind::Select, &["T\0header\x1ftrue", "a", "b"]);
        assert_eq!(buttons(&titled), [1, 2]);
    }
}
