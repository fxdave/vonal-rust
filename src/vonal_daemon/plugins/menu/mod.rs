//! Asks the user what `vonalc menu` wants to know, and sends back the answer.
//!
//! While a menu is open it owns the window: the other plugins don't run,
//! and the query filters its rows. The rows are the lines of the data, or
//! the components of a template rendered with it, see `page`. They're
//! rendered again as the data comes.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use egui::{vec2, Color32, Event, Id, Key, Modifiers, TextEdit, Ui};
use serde_json::{Map, Value};

use super::{CommandContext, Plugin, PluginClient, PluginContext};
use crate::{
    common::PluginOutput,
    config::{ConfigBuilder, ConfigError},
    theme::{
        self,
        list::{icon, section_title, show_picture, Emphasis, List, ListState, ListUi, RowUi, CONTROL_HEIGHT, ICON_SIZE, LABEL_WIDTH},
    },
};
use args::{MenuRequest, Reply, Source as Given, USAGE};
use page::{Button, Component, Data, Field, FieldKind, Row};
use source::{Event as DataEvent, Source};

mod args;
mod page;
mod source;

const DEFAULT_LIST_LENGTH: usize = 10;
/// How often it's checked whether the client is still waiting
const CLIENT_CHECK_INTERVAL: Duration = Duration::from_millis(500);
/// The shortest time between two renders while the data comes
const RENDER_INTERVAL: Duration = Duration::from_millis(50);
/// How long the query has to stay the same to run the data command again
const QUERY_DEBOUNCE: Duration = Duration::from_millis(150);
/// The biggest picture of `<Image>`, in points
const PICTURE_HEIGHT: f32 = 160.0;
/// Above a heading, in points
const SECTION_GAP: f32 = 8.0;
/// The width of a text field, in points
const TEXT_FIELD_WIDTH: f32 = 280.0;

#[derive(Default)]
pub struct Menu {
    active: Option<ActiveMenu>,
    config_list_length: usize,
}

struct ActiveMenu {
    request: MenuRequest,
    client: PluginClient,
    deadline: Option<Instant>,
    source: Source,
    data: Data,
    /// The next data replaces the data: the command runs again
    replace: bool,
    components: Vec<Component>,
    /// The data changed since the last render
    dirty: bool,
    rendered_at: Instant,
    rerun_at: Option<Instant>,
    fresh: bool,
    previous_query: String,
    /// The checked values of a multi menu
    checked: Vec<String>,
    /// The answer of each named field
    fields: Map<String, Value>,
    /// The rows whose default was applied
    defaulted: HashSet<String>,
    /// The key of the focused row, kept when the rows change
    focus: Option<String>,
    /// The first row is focused, so a default can take it
    focus_at_top: bool,
    /// The rows changed, the focus is looked up again
    restore: bool,
    /// Why the answer isn't accepted
    error: Option<String>,
}

impl ActiveMenu {
    fn new(request: MenuRequest, mut client: PluginClient) -> Self {
        let mut source = Source::new();
        match &request.source {
            Given::None => {}
            Given::Stdin => match client.stream_stdin() {
                Some(stdin) => source.read(stdin),
                None => source.read(std::io::empty()),
            },
            Given::Command(command) => source.run(command, "", request.cwd.as_deref(), &request.env.0),
        }
        let data = Data {
            text: request.items.clone(),
            loading: request.source != Given::None,
            failure: None,
            json: request.json,
            dir: request.cwd.clone(),
        };
        let deadline = request.timeout.and_then(|seconds| Instant::now().checked_add(Duration::from_secs(seconds)));
        let mut menu = Self {
            request,
            client,
            deadline,
            source,
            data,
            replace: false,
            components: Vec::new(),
            dirty: false,
            rendered_at: Instant::now(),
            rerun_at: None,
            fresh: true,
            previous_query: String::new(),
            checked: Vec::new(),
            fields: Map::new(),
            defaulted: HashSet::new(),
            focus: None,
            focus_at_top: true,
            restore: false,
            error: None,
        };
        menu.render();
        menu
    }

    /// Takes what came of the data
    fn take(&mut self, event: DataEvent) {
        if std::mem::take(&mut self.replace) {
            self.data.text.clear();
            self.data.failure = None;
        }
        match event {
            DataEvent::Text(text) => self.data.text.push_str(&text),
            DataEvent::End(failure) => {
                self.data.loading = false;
                self.data.failure = failure;
            }
        }
        self.dirty = true;
    }

    fn render(&mut self) {
        self.components = page::components(self.request.template.as_deref(), &self.data);
        for component in &self.components {
            match component {
                Component::Field(field) => {
                    self.fields.entry(&field.name).or_insert_with(|| field.value.clone());
                }
                Component::Row(row) if self.is_default(row) && self.defaulted.insert(row.value.clone()) => {
                    if self.request.multi {
                        self.checked.push(row.value.clone());
                    } else if self.focus_at_top {
                        self.focus = Some(row.value.clone());
                        self.focus_at_top = false;
                    }
                }
                _ => {}
            }
        }
        self.restore = true;
        self.dirty = false;
        self.rendered_at = Instant::now();
    }

    fn is_default(&self, row: &Row) -> bool {
        row.selected || self.request.defaults.iter().any(|default| *default == row.value || *default == row.label)
    }

    /// The named fields have their own text fields, the search bar isn't used
    fn has_text_fields(&self) -> bool {
        self.components
            .iter()
            .any(|c| matches!(c, Component::Field(Field { kind: FieldKind::Input { .. }, .. })))
    }

    /// The keys of the buttons pressed in this frame
    fn shortcuts<'a>(&'a self, ctx: &egui::Context) -> Vec<&'a Button> {
        let pressed: Vec<(Key, Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });
        let buttons = self.components.iter().flat_map(|component| match component {
            Component::Row(row) => row.buttons.as_slice(),
            Component::Buttons(buttons) => buttons.as_slice(),
            _ => &[],
        });
        buttons
            .filter(|button| {
                button.key.is_some_and(|key| pressed.iter().any(|(k, m)| key.matches(*k, m)))
            })
            .collect()
    }

    /// The answer, with the named fields
    fn reply(&self, picked: Vec<String>) -> Result<Reply, String> {
        let mut fields = Map::new();
        for component in &self.components {
            let Component::Field(field) = component else {
                continue;
            };
            let mut value = self.fields.get(&field.name).cloned().unwrap_or(Value::Null);
            if let (FieldKind::Input { number: true, .. }, Value::String(text)) = (&field.kind, &value) {
                value = match text.trim() {
                    "" => Value::Null,
                    text => match serde_json::from_str::<serde_json::Number>(text) {
                        Ok(number) => Value::Number(number),
                        Err(_) => return Err(format!("{}: \"{text}\" is not a number", field.label)),
                    },
                };
            }
            fields.insert(field.name.clone(), value);
        }
        Ok(Reply::Answered(picked, fields))
    }
}

/// What the user did in this frame
#[derive(Debug, PartialEq)]
enum Action {
    Pick(String),
    Toggle(String),
    /// The checked rows of a multi menu are the answer
    Done,
}

impl Menu {
    pub fn new() -> Self {
        Self {
            config_list_length: DEFAULT_LIST_LENGTH,
            ..Default::default()
        }
    }

    fn cancel(&mut self) {
        if let Some(menu) = self.active.take() {
            menu.client.reply(args::output(&menu.request, Reply::Cancelled));
        }
    }

    fn finish(&mut self, ctx: &mut PluginContext<'_>, reply: Reply) {
        if let Some(menu) = self.active.take() {
            menu.client.reply(args::output(&menu.request, reply));
        }
        ctx.query.clear();
        ctx.gl_window.set_visible(false);
    }
}

impl Plugin for Menu {
    fn command_name(&self) -> Option<&str> {
        Some("menu")
    }

    fn run_command(&mut self, args: Vec<String>, _stdin: Option<String>, client: PluginClient, ctx: &mut CommandContext<'_>) {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match args::parse(&args) {
            Ok(Some(mut request)) => {
                request.cwd = ctx.cwd.take();
                request.env = std::mem::take(&mut ctx.env);
                self.cancel();
                ctx.query.clear();
                self.active = Some(ActiveMenu::new(request, client));
                ctx.show_window();
            }
            Ok(None) => client.reply(PluginOutput::stdout(USAGE.into())),
            Err(error) => client.reply(PluginOutput::error(error)),
        }
    }

    fn complete(&mut self, args: &[String]) -> Vec<(String, String)> {
        args::complete(args)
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
        let now = Instant::now();
        if menu.deadline.is_some_and(|deadline| now >= deadline) {
            return self.finish(ctx, Reply::Cancelled);
        }
        let mut wake_after = menu.deadline.map_or(CLIENT_CHECK_INTERVAL, |d| d.saturating_duration_since(now).min(CLIENT_CHECK_INTERVAL));
        if let Ok(mut waker) = menu.source.waker.lock() {
            waker.get_or_insert_with(|| ctx.egui_ctx.clone());
        }

        if menu.fresh {
            menu.fresh = false;
            if menu.request.text && !menu.request.password {
                *ctx.query = menu.request.defaults.first().cloned().unwrap_or_default();
                ctx.move_cursor_to_end();
            }
            menu.previous_query = ctx.query.clone();
            ListState::reset(ctx.egui_ctx, 0);
        }
        if menu.has_text_fields() {
            ctx.query.clear();
        }
        if *ctx.query != menu.previous_query {
            menu.previous_query = ctx.query.clone();
            menu.error = None;
            if menu.request.per_query() {
                menu.rerun_at = Some(now + QUERY_DEBOUNCE);
            } else {
                // the filtered list changed, start from its top
                ListState::reset(ctx.egui_ctx, 0);
                menu.restore = false;
            }
        }
        if let (Some(at), Given::Command(command)) = (menu.rerun_at, &menu.request.source) {
            if now >= at {
                menu.source.run(command, ctx.query, menu.request.cwd.as_deref(), &menu.request.env.0);
                menu.rerun_at = None;
                menu.replace = true;
                menu.data.loading = true;
                menu.dirty = true;
            } else {
                wake_after = wake_after.min(at - now);
            }
        }
        for event in menu.source.poll() {
            menu.take(event);
        }
        if menu.dirty {
            let since = now.saturating_duration_since(menu.rendered_at);
            if !menu.data.loading || since >= RENDER_INTERVAL {
                menu.render();
            } else {
                wake_after = wake_after.min(RENDER_INTERVAL - since);
            }
        }
        ctx.egui_ctx.request_repaint_after(wake_after);

        let has_rows = menu.components.iter().any(|c| matches!(c, Component::Row(_)));
        let prompt = match menu.request.prompt.as_str() {
            "" if menu.request.password => "Password",
            "" if menu.request.text && !has_rows => "Type something",
            // like any plugin: the configured placeholder
            prompt => prompt,
        };
        if !prompt.is_empty() {
            ctx.set_placeholder(prompt.to_string());
        }
        if menu.request.password {
            ctx.mask_query();
        }
        if !menu.shortcuts(ctx.egui_ctx).is_empty() {
            // the key of a button isn't typed, like the t of Alt+t
            ctx.egui_ctx.input_mut(|input| input.events.retain(|event| !matches!(event, Event::Text(_))));
        }
    }

    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) {
        let Some(menu) = self.active.as_mut() else {
            return;
        };
        let query = ctx.query.clone();
        let action = show(ui, menu, &query, self.config_list_length.max(1));
        let picked = match action {
            None => None,
            Some(Action::Toggle(value)) => {
                match menu.checked.iter().position(|checked| *checked == value) {
                    Some(index) => drop(menu.checked.remove(index)),
                    None => menu.checked.push(value),
                }
                None
            }
            Some(Action::Done) => Some(menu.checked.clone()),
            Some(Action::Pick(value)) => Some(vec![value]),
        };
        if let Some(picked) = picked {
            match menu.reply(picked) {
                Ok(reply) => self.finish(ctx, reply),
                Err(error) => menu.error = Some(error),
            }
        }
        ctx.break_flow();
    }
}

/// The components shown for the query: the rows with every word of it in
/// their label or description, ignoring case, and the headings before them
fn shown(components: &[Component], query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return (0..components.len()).collect();
    }
    let mut shown = Vec::new();
    let mut heading = None;
    for (index, component) in components.iter().enumerate() {
        match component {
            Component::Heading(_) => heading = Some(index),
            Component::Row(row) => {
                let text = format!("{} {}", row.label, row.description).to_lowercase();
                if words.iter().all(|word| text.contains(word)) {
                    shown.extend(heading.take());
                    shown.push(index);
                }
            }
            // messages and fields stay, like "Loading"
            _ => shown.push(index),
        }
    }
    shown
}

/// Which components are rows of the keyboard
fn is_interactive(component: &Component) -> bool {
    match component {
        Component::Row(row) => !row.disabled,
        Component::Buttons(_) | Component::Field(_) => true,
        _ => false,
    }
}

/// The key of a row, to find it after the rows change
fn key_of(component: &Component) -> String {
    match component {
        Component::Row(row) => row.value.clone(),
        Component::Buttons(buttons) => format!("\0buttons {}", buttons[0].value),
        Component::Field(field) => format!("\0field {}", field.name),
        _ => String::new(),
    }
}

fn emphasis(row: &Row) -> Emphasis {
    match (row.urgent, row.active) {
        (true, _) => Emphasis::Urgent,
        (false, true) => Emphasis::Active,
        _ => Emphasis::Normal,
    }
}

/// A button's name, with its key when its row is focused
fn button_name(button: &Button, focused: bool) -> String {
    match (focused, button.key) {
        (true, Some(key)) => format!("{} ({key})", button.label),
        _ => button.label.clone(),
    }
}

/// Shows the menu, and gives what the user did
fn show(ui: &mut Ui, menu: &mut ActiveMenu, query: &str, list_length: usize) -> Option<Action> {
    let mut action = None;
    let request = &menu.request;
    let filter = !request.per_query() && !menu.has_text_fields();
    let components = &menu.components;
    let shown = shown(components, if filter { query } else { "" });
    let has_icons = components.iter().any(|c| matches!(c, Component::Row(row) if row.icon.is_some()));
    let pressed = menu.shortcuts(ui.ctx());
    let interactive = shown.iter().filter(|&&i| is_interactive(&components[i])).count() as i32;
    let has_rows = shown.iter().any(|&i| matches!(components[i], Component::Row(_)));
    let label_width = ui.fonts(|fonts| {
        let font = egui::TextStyle::Body.resolve(ui.style());
        components
            .iter()
            .filter_map(|c| match c {
                Component::Field(field) => Some(fonts.layout_no_wrap(field.label.clone(), font.clone(), Color32::WHITE).size().x + 16.0),
                _ => None,
            })
            .fold(LABEL_WIDTH, f32::max)
    });
    if ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if modifiers.command)))
        && request.multi
    {
        action = Some(Action::Done);
    }
    // a standalone button's key works anywhere
    for button in &pressed {
        let standalone = components.iter().any(|c| matches!(c, Component::Buttons(b) if b.contains(button)));
        if standalone {
            action = Some(Action::Pick(button.value.clone()));
        }
    }
    let state_before = ListState::load(ui.ctx());
    let enter = ui.input(|i| i.key_pressed(Key::Enter));
    let mut fields = menu.fields.clone();
    let mut focused_key = None;
    let mut target = None;
    let mut text_rows = Vec::new();
    let mut clicked_row = None;

    ui.add(List::new().with_limit(list_length).with_builder(|list: &mut ListUi| {
        if let Some(error) = &menu.error {
            list.passive_row(|ui| {
                ui.colored_label(Color32::from_rgb(255, 120, 120), error);
            });
        }
        let mut first = true;
        for &index in &shown {
            let component = &components[index];
            if !is_interactive(component) {
                // shown with the row after it, so headings scroll with their rows
                if !list.is_row_visible(list.next_row().min(interactive - 1).max(0)) {
                    continue;
                }
                list.passive_row(|ui| passive(ui, component, has_icons, first));
                first = false;
                continue;
            }
            first = false;
            let row_index = list.next_row();
            let key = key_of(component);
            if menu.restore && menu.focus.as_ref() == Some(&key) {
                target = Some(row_index);
            }
            list.row(|row| {
                if row.focused {
                    focused_key = Some(key);
                }
                match component {
                    Component::Row(item) => {
                        if has_icons {
                            row.icon(item.icon.as_deref());
                        }
                        let activated = match request.multi {
                            true => row.check_action(&item.label, menu.checked.contains(&item.value), emphasis(item)),
                            false => row.item_action(&item.label, emphasis(item)),
                        }
                        .activated;
                        if activated {
                            action = Some(match request.multi {
                                true => Action::Toggle(item.value.clone()),
                                false => Action::Pick(item.value.clone()),
                            });
                        }
                        if !item.description.is_empty() {
                            row.hint(&item.description);
                        }
                        for button in &item.buttons {
                            let by_key = row.focused && pressed.contains(&button);
                            if row.secondary_action(&button_name(button, row.focused)).activated || by_key {
                                action = Some(Action::Pick(button.value.clone()));
                            }
                        }
                    }
                    Component::Buttons(buttons) => {
                        for (n, button) in buttons.iter().enumerate() {
                            let name = button_name(button, row.focused);
                            let activated = match n {
                                0 => row.filled_action(&name),
                                _ => row.secondary_action(&name),
                            }
                            .activated;
                            if activated {
                                action = Some(Action::Pick(button.value.clone()));
                            }
                        }
                    }
                    Component::Field(field) => {
                        let value = fields.entry(&field.name).or_insert(Value::Null);
                        if field_row(row, field, value, label_width) {
                            clicked_row = Some(row_index);
                        }
                        if matches!(field.kind, FieldKind::Input { .. }) {
                            text_rows.push(row_index);
                        }
                    }
                    _ => {}
                }
            });
        }
        if request.text && (!query.is_empty() || !has_rows) {
            let typed_exists = components.iter().any(|c| matches!(c, Component::Row(row) if row.label == query));
            if !typed_exists {
                list.row(|row| {
                    let name = match request.password || query.is_empty() {
                        true => "Submit (Enter)".to_string(),
                        false => format!("Use \"{query}\""),
                    };
                    if row.secondary_action(&name).activated {
                        action = Some(Action::Pick(query.to_string()));
                    }
                });
            }
        } else if request.multi {
            list.row(|row| {
                let done = format!("Done, {} picked (Ctrl+Enter)", menu.checked.len());
                if row.secondary_action(&done).activated {
                    action = Some(Action::Done);
                }
            });
        }
        let note = match (menu.data.loading, has_rows || request.template.is_some()) {
            (true, false) => Some("Loading…"),
            (false, false) if !request.text && !menu.has_text_fields() => Some("No match"),
            _ => None,
        };
        if let Some(note) = note {
            list.passive_row(|ui| {
                ui.colored_label(Color32::from_gray(140), note);
            });
        }
    }));

    let focused_row = state_before.map(|state| state.row);
    if let Some(row) = clicked_row {
        // the keyboard follows a clicked text field
        ListState::reset(ui.ctx(), row);
    } else if let Some(row) = focused_row.filter(|row| enter && text_rows.contains(row)) {
        // Enter in a text field goes to the next row
        ListState::reset(ui.ctx(), row + 1);
        ui.ctx().request_repaint();
    } else {
        let restore = std::mem::take(&mut menu.restore);
        // the focused row, or the first one when there were none
        let target = match target {
            Some(target) if restore => Some(target),
            _ if focused_row.map_or(true, |row| row < 0) && interactive > 0 => Some(0),
            _ => None,
        };
        if let Some(target) = target.filter(|target| Some(*target) != focused_row) {
            ListState::reset(ui.ctx(), target);
            ui.ctx().request_repaint();
            focused_key = None;
        }
    }
    if focused_key.is_some() {
        menu.focus_at_top = focused_row == Some(0) && menu.focus_at_top;
        menu.focus = focused_key;
    }
    if fields != menu.fields {
        menu.error = None;
        menu.fields = fields;
    }
    action
}

/// A heading, a message or a picture, or a row which can't be picked
fn passive(ui: &mut Ui, component: &Component, has_icons: bool, first: bool) {
    match component {
        Component::Heading(text) => {
            if !first {
                ui.add_space(SECTION_GAP);
            }
            section_title(ui, text);
        }
        Component::Text(text) => {
            ui.colored_label(Color32::from_gray(160), text);
        }
        Component::Error(text) => {
            ui.colored_label(Color32::from_rgb(255, 120, 120), text);
        }
        Component::Image(source) => {
            let max_size = vec2(ui.available_width(), PICTURE_HEIGHT);
            if !show_picture(ui, source, max_size) {
                ui.colored_label(Color32::from_gray(120), format!("No picture at {source}"));
            }
        }
        Component::Row(row) => {
            ui.horizontal(|ui| {
                if has_icons {
                    icon(ui, row.icon.as_deref(), ICON_SIZE);
                }
                ui.colored_label(Color32::from_gray(130), &row.label);
                if !row.description.is_empty() {
                    ui.colored_label(Color32::from_gray(100), &row.description);
                }
            });
        }
        _ => {}
    }
}

/// A named field in its row. Gives whether its text field was clicked.
fn field_row(row: &mut RowUi, field: &Field, value: &mut Value, label_width: f32) -> bool {
    row.setting_label_with_width(&field.label, label_width);
    match &field.kind {
        FieldKind::Select { options, multiple: false } => {
            let names: Vec<&str> = options.iter().map(String::as_str).collect();
            let selected: Vec<bool> = options.iter().map(|option| value.as_str() == Some(option)).collect();
            if let Some(clicked) = row.segmented(&names, &selected) {
                *value = options[clicked].clone().into();
            }
        }
        FieldKind::Select { options, multiple: true } => {
            let chosen: Vec<String> = serde_json::from_value(value.clone()).unwrap_or_default();
            let mut flags: Vec<bool> = options.iter().map(|option| chosen.contains(option)).collect();
            let mut toggles: Vec<(&str, &mut bool)> = options.iter().map(String::as_str).zip(flags.iter_mut()).collect();
            if row.toggles(&mut toggles) {
                let chosen: Vec<&String> = options.iter().zip(&flags).filter(|(_, on)| **on).map(|(option, _)| option).collect();
                *value = serde_json::json!(chosen);
            }
        }
        FieldKind::Checkbox => {
            let mut on = value.as_bool().unwrap_or(false);
            if row.toggles(&mut [("", &mut on)]) {
                *value = on.into();
            }
        }
        FieldKind::Input { placeholder, password, .. } => {
            let mut text = value.as_str().unwrap_or_default().to_string();
            let id = Id::new(("menu_field", &field.name));
            let clicked = text_field(row, id, &mut text, placeholder, *password);
            *value = text.into();
            return clicked;
        }
    }
    false
}

/// A text field in a row. It has the keyboard while its row is focused.
/// Gives whether it was clicked.
fn text_field(row: &mut RowUi, id: Id, text: &mut String, placeholder: &str, password: bool) -> bool {
    let focused = row.focused && row.focused_col == row.col;
    row.col += 1;
    let ui = &mut *row.ui;
    let response = ui.add_sized(
        vec2(TEXT_FIELD_WIDTH.min(ui.available_width()), CONTROL_HEIGHT),
        TextEdit::singleline(text)
            .id(id)
            .hint_text(placeholder)
            .password(password)
            .vertical_align(egui::Align::Center),
    );
    // a frame like the other controls
    let border = match focused {
        true => Color32::from_white_alpha(70),
        false => Color32::from_white_alpha(16),
    };
    ui.painter()
        .rect_stroke(response.rect, egui::Rounding::same(6.0), egui::Stroke::new(1.0_f32, border));
    // by the mouse: Enter "clicks" a focused widget too
    let clicked = response.clicked() && ui.input(|i| i.pointer.any_click());
    if focused && !response.has_focus() && !ui.input(|i| i.key_pressed(Key::Enter)) {
        response.request_focus();
        // the cursor is drawn in the next frame
        ui.ctx().request_repaint();
    }
    if focused || clicked {
        theme::keep_focus(ui.ctx(), id);
    } else if response.has_focus() {
        response.surrender_focus();
        ui.ctx().request_repaint();
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;

    fn menu(args: &[&str]) -> (ActiveMenu, UnixStream) {
        let (stream, daemon) = UnixStream::pair().unwrap();
        let request = args::parse(args).unwrap().unwrap();
        (ActiveMenu::new(request, PluginClient::new(daemon)), stream)
    }

    fn rows(menu: &ActiveMenu) -> Vec<&str> {
        menu.components
            .iter()
            .map(|c| match c {
                Component::Row(row) => row.value.as_str(),
                Component::Text(text) | Component::Error(text) => text.as_str(),
                _ => "?",
            })
            .collect()
    }

    /// Feeds the data as the frames would
    fn feed(menu: &mut ActiveMenu, events: Vec<DataEvent>) {
        for event in events {
            menu.take(event);
        }
        menu.render();
    }

    #[test]
    fn the_data_command_runs_where_vonalc_does() {
        let (stream, daemon) = UnixStream::pair().unwrap();
        let (mut query, mut plugin) = (String::new(), Menu::new());
        let mut ctx = CommandContext::new(&mut query);
        ctx.cwd = Some("/".into());
        ctx.env = crate::common::Env(vec![("VONAL_TEST_CALLER".into(), "hi".into())]);
        let args = ["--data", "echo \"$VONAL_TEST_CALLER $(pwd)\""].map(String::from).to_vec();
        plugin.run_command(args, None, PluginClient::new(daemon), &mut ctx);
        let menu = plugin.active.as_mut().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while menu.data.loading && Instant::now() < deadline {
            let events = menu.source.poll();
            feed(menu, events);
        }
        assert_eq!(rows(menu), ["hi /"]);
        drop(stream);
    }

    #[test]
    fn a_dialog_doesnt_wait_for_stdin() {
        let (menu, stream) = menu(&["--template", "{% if loading %}<Text>…</Text>{% endif %}<Button>OK</Button>"]);
        assert_eq!(menu.request.source, Given::None);
        assert!(!menu.data.loading && rows(&menu) == ["?"]);
        // the client isn't asked for its stdin
        stream.set_nonblocking(true).unwrap();
        let error = std::io::Read::read(&mut &stream, &mut [0; 1]).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
    }

    #[test]
    fn filters_rows_and_keeps_their_headings() {
        let template = "<Heading>Fruit</Heading><Row description=\"red and sweet\">apple</Row><Row>pear</Row>\
                        <Heading>Tools</Heading><Row>hammer</Row><Text>note</Text>";
        let (menu, _stream) = menu(&["--template", template, "x"]);
        let c = &menu.components;
        assert_eq!(shown(c, ""), [0, 1, 2, 3, 4, 5]);
        assert_eq!(shown(c, "SWEET"), [0, 1, 5]);
        assert_eq!(shown(c, "ham"), [3, 4, 5]);
        assert_eq!(shown(c, "plum"), [5]);
    }

    #[test]
    fn streamed_data_renders_again_and_stops_loading() {
        let template = "{% if loading %}<Text>Loading</Text>{% endif %}{% for l in lines %}<Row>{{ l }}</Row>{% endfor %}";
        let (mut menu, _stream) = menu(&["--template", template, "--data", "true"]);
        assert_eq!(rows(&menu), ["Loading"]);
        feed(&mut menu, vec![DataEvent::Text("a\nb".into())]);
        assert_eq!(rows(&menu), ["Loading", "a"]);
        feed(&mut menu, vec![DataEvent::Text("\nc\n".into()), DataEvent::End(Some("oops".into()))]);
        assert_eq!(rows(&menu), ["oops", "a", "b", "c"]);
    }

    #[test]
    fn the_focus_and_the_answers_stay_when_the_rows_change() {
        let template = "{% for l in lines %}<Row>{{ l }}</Row>{% endfor %}<Checkbox name=\"copy\" checked/>";
        let (mut menu, _stream) = menu(&["--template", template, "--data", "true", "--default", "b"]);
        feed(&mut menu, vec![DataEvent::Text("a\nb\n".into())]);
        // the default takes the focus
        assert_eq!(menu.focus.as_deref(), Some("b"));
        menu.fields.insert("copy".into(), false.into());
        menu.focus = Some("a".into());
        menu.restore = false;
        feed(&mut menu, vec![DataEvent::Text("c\n".into())]);
        assert_eq!(rows(&menu), ["a", "b", "c", "?"]);
        assert_eq!(menu.focus.as_deref(), Some("a"));
        assert!(menu.restore);
        assert_eq!(menu.fields["copy"], false);
        assert_eq!(menu.reply(vec!["b".into()]), Ok(Reply::Answered(vec!["b".into()], menu.fields.clone())));
    }

    #[test]
    fn multi_checks_the_defaults_once() {
        let (mut menu, _stream) = menu(&["--multi", "--default", "b", "a", "b"]);
        assert_eq!(menu.checked, ["b"]);
        menu.checked.clear();
        menu.render();
        assert!(menu.checked.is_empty());
        assert_eq!(menu.reply(vec!["a".into()]), Ok(Reply::Answered(vec!["a".into()], Map::new())));
    }

    #[test]
    fn numbers_are_checked() {
        let template = "<Input name=\"delay\" label=\"Delay\" type=\"number\"/><Button>Go</Button>";
        let (mut menu, _stream) = menu(&["--template", template, "x"]);
        let answer = |menu: &ActiveMenu| menu.reply(vec!["Go".into()]).map(|reply| match reply {
            Reply::Answered(_, fields) => fields["delay"].clone(),
            Reply::Cancelled => Value::Null,
        });
        assert_eq!(answer(&menu), Ok(Value::Null));
        menu.fields.insert("delay".into(), " 2 ".into());
        assert_eq!(answer(&menu), Ok(2.into()));
        menu.fields.insert("delay".into(), "1.5".into());
        assert_eq!(answer(&menu), Ok(1.5.into()));
        menu.fields.insert("delay".into(), "soon".into());
        assert_eq!(answer(&menu), Err("Delay: \"soon\" is not a number".into()));
    }
}
