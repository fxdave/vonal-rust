use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use egui::{Event, Key, Modifiers};
use serde_json::{Map, Value};

use super::{
    data_stream::{DataStream, Event as DataEvent},
    output::Reply,
    page::{self, Button, Component, Data, Field, FieldKind, Row},
    request::{DataSource, MenuRequest},
};
use crate::plugins::PluginClient;

const MIN_RENDER_INTERVAL: Duration = Duration::from_millis(50);
const QUERY_DEBOUNCE: Duration = Duration::from_millis(150);

pub struct ActiveMenu {
    pub request: MenuRequest,
    pub client: PluginClient,
    pub deadline: Option<Instant>,
    pub is_first_frame: bool,
    pub previous_query: String,
    pub stream: DataStream,
    pub data: Data,
    pub components: Vec<Component>,
    /// The output of a new run replaces the data, the old rows stay until it comes
    next_event_replaces_data: bool,
    is_render_due: bool,
    rendered_at: Instant,
    rerun_command_at: Option<Instant>,
    pub checked_values: Vec<String>,
    pub field_answers: Map<String, Value>,
    rows_with_applied_default: HashSet<String>,
    pub focused_key: Option<String>,
    /// A default which comes later still gets the focus
    pub is_focus_untouched: bool,
    pub should_restore_focus: bool,
    pub answer_error: Option<String>,
}

impl ActiveMenu {
    pub fn new(request: MenuRequest, mut client: PluginClient) -> Self {
        let mut stream = DataStream::new();
        match &request.source {
            DataSource::OnlyInitialData => {}
            DataSource::Stdin => match client.stream_stdin() {
                Some(stdin) => stream.start_reading(stdin),
                None => stream.start_reading(std::io::empty()),
            },
            DataSource::Command(command) => stream.run_command(command, "", &request.caller),
        }
        let data = Data {
            text: request.initial_data.clone(),
            loading: request.source != DataSource::OnlyInitialData,
            failure: None,
            is_json: request.data_is_json,
            cwd: request.caller.cwd.clone(),
        };
        let timeout = request.timeout_seconds.map(Duration::from_secs);
        let mut menu = Self {
            deadline: timeout.and_then(|timeout| Instant::now().checked_add(timeout)),
            request,
            client,
            is_first_frame: true,
            previous_query: String::new(),
            stream,
            data,
            components: Vec::new(),
            next_event_replaces_data: false,
            is_render_due: false,
            rendered_at: Instant::now(),
            rerun_command_at: None,
            checked_values: Vec::new(),
            field_answers: Map::new(),
            rows_with_applied_default: HashSet::new(),
            focused_key: None,
            is_focus_untouched: true,
            should_restore_focus: false,
            answer_error: None,
        };
        menu.render();
        menu
    }

    pub fn schedule_command_rerun(&mut self, now: Instant) {
        self.rerun_command_at = Some(now + QUERY_DEBOUNCE);
    }

    /// Returns when it has to be called again, if no data comes until then
    pub fn update_data(&mut self, query: &str, now: Instant) -> Option<Duration> {
        let rerun_after = self.rerun_command_if_due(query, now);
        for event in self.stream.take_events() {
            self.add_data(event);
        }
        let render_after = self.render_if_due(now);
        rerun_after.into_iter().chain(render_after).min()
    }

    fn rerun_command_if_due(&mut self, query: &str, now: Instant) -> Option<Duration> {
        let (Some(at), DataSource::Command(command)) = (self.rerun_command_at, &self.request.source) else {
            return None;
        };
        if now < at {
            return Some(at - now);
        }
        self.stream.run_command(command, query, &self.request.caller);
        self.rerun_command_at = None;
        self.next_event_replaces_data = true;
        self.data.loading = true;
        self.is_render_due = true;
        None
    }

    fn add_data(&mut self, event: DataEvent) {
        if std::mem::take(&mut self.next_event_replaces_data) {
            self.data.text.clear();
            self.data.failure = None;
        }
        match event {
            DataEvent::Text(text) => self.data.text.push_str(&text),
            DataEvent::End { failure } => {
                self.data.loading = false;
                self.data.failure = failure;
            }
        }
        self.is_render_due = true;
    }

    fn render_if_due(&mut self, now: Instant) -> Option<Duration> {
        if !self.is_render_due {
            return None;
        }
        let since_last_render = now.saturating_duration_since(self.rendered_at);
        if self.data.loading && since_last_render < MIN_RENDER_INTERVAL {
            return Some(MIN_RENDER_INTERVAL - since_last_render);
        }
        self.render();
        None
    }

    fn render(&mut self) {
        self.components = page::build_components(self.request.template.as_deref(), &self.data);
        for component in &self.components {
            match component {
                Component::Field(field) => {
                    self.field_answers
                        .entry(&field.name)
                        .or_insert_with(|| field.initial_answer.clone());
                }
                Component::Row(row)
                    if self.is_default(row) && self.rows_with_applied_default.insert(row.value.clone()) =>
                {
                    if self.request.multi {
                        self.checked_values.push(row.value.clone());
                    } else if self.is_focus_untouched {
                        self.focused_key = Some(row.value.clone());
                        self.is_focus_untouched = false;
                    }
                }
                _ => {}
            }
        }
        self.should_restore_focus = true;
        self.is_render_due = false;
        self.rendered_at = Instant::now();
    }

    fn is_default(&self, row: &Row) -> bool {
        row.selected || self.request.defaults.iter().any(|default| *default == row.value || *default == row.label)
    }

    pub fn has_rows(&self) -> bool {
        self.components.iter().any(|component| matches!(component, Component::Row(_)))
    }

    /// The search bar isn't used then
    pub fn has_text_fields(&self) -> bool {
        self.components
            .iter()
            .any(|c| matches!(c, Component::Field(Field { kind: FieldKind::Input { .. }, .. })))
    }

    pub fn toggle(&mut self, value: String) {
        match self.checked_values.iter().position(|checked| *checked == value) {
            Some(index) => drop(self.checked_values.remove(index)),
            None => self.checked_values.push(value),
        }
    }

    pub fn buttons_pressed_by_key(&self, ctx: &egui::Context) -> Vec<&Button> {
        let pressed: Vec<(Key, Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });
        self.components
            .iter()
            .flat_map(|component| match component {
                Component::Row(row) => row.buttons.as_slice(),
                Component::ButtonsInOneRow(buttons) => buttons.as_slice(),
                _ => &[],
            })
            .filter(|button| {
                button
                    .key
                    .is_some_and(|shortcut| pressed.iter().any(|(key, modifiers)| shortcut.matches(*key, modifiers)))
            })
            .collect()
    }

    pub fn answer(&self, picked: Vec<String>) -> Result<Reply, String> {
        let mut fields = Map::new();
        for component in &self.components {
            if let Component::Field(field) = component {
                fields.insert(field.name.clone(), self.checked_field_answer(field)?);
            }
        }
        Ok(Reply::Answered { picked, fields })
    }

    fn checked_field_answer(&self, field: &Field) -> Result<Value, String> {
        let answer = self.field_answers.get(&field.name).cloned().unwrap_or(Value::Null);
        match (&field.kind, &answer) {
            (FieldKind::Input { is_number: true, .. }, Value::String(text)) => match text.trim() {
                "" => Ok(Value::Null),
                text => serde_json::from_str::<serde_json::Number>(text)
                    .map(Value::Number)
                    .map_err(|_| format!("{}: \"{text}\" is not a number", field.label)),
            },
            _ => Ok(answer),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use std::os::unix::net::UnixStream;

    use super::{super::request::tests::request, *};

    pub fn menu(args: &[&str]) -> (ActiveMenu, UnixStream) {
        let (client, daemon) = UnixStream::pair().unwrap();
        (ActiveMenu::new(request(args), PluginClient::new(daemon)), client)
    }

    pub fn row_values(menu: &ActiveMenu) -> Vec<&str> {
        menu.components
            .iter()
            .map(|c| match c {
                Component::Row(row) => row.value.as_str(),
                Component::Text(text) | Component::Error(text) => text.as_str(),
                _ => "?",
            })
            .collect()
    }

    pub fn add_data_and_render(menu: &mut ActiveMenu, events: Vec<DataEvent>) {
        for event in events {
            menu.add_data(event);
        }
        menu.render();
    }

    #[test]
    fn a_dialog_doesnt_wait_for_stdin() {
        let (menu, stream) = menu(&["--template", "{% if loading %}<Text>…</Text>{% endif %}<Button>OK</Button>"]);
        assert_eq!(menu.request.source, DataSource::OnlyInitialData);
        assert!(!menu.data.loading && row_values(&menu) == ["?"]);
        stream.set_nonblocking(true).unwrap();
        let request_for_stdin = std::io::Read::read(&mut &stream, &mut [0; 1]);
        assert_eq!(request_for_stdin.unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
    }

    #[test]
    fn streamed_data_renders_again_and_stops_loading() {
        let template = "{% if loading %}<Text>Loading</Text>{% endif %}{% for l in lines %}<Row>{{ l }}</Row>{% endfor %}";
        let (mut menu, _stream) = menu(&["--template", template, "--data", "true"]);
        assert_eq!(row_values(&menu), ["Loading"]);
        add_data_and_render(&mut menu, vec![DataEvent::Text("a\nb".into())]);
        assert_eq!(row_values(&menu), ["Loading", "a"]);
        add_data_and_render(&mut menu, vec![DataEvent::Text("\nc\n".into()), DataEvent::End { failure: Some("oops".into()) }]);
        assert_eq!(row_values(&menu), ["oops", "a", "b", "c"]);
    }

    #[test]
    fn the_focus_and_the_answers_stay_when_the_rows_change() {
        let template = "{% for l in lines %}<Row>{{ l }}</Row>{% endfor %}<Checkbox name=\"copy\" checked/>";
        let (mut menu, _stream) = menu(&["--template", template, "--data", "true", "--default", "b"]);
        add_data_and_render(&mut menu, vec![DataEvent::Text("a\nb\n".into())]);
        assert_eq!(menu.focused_key.as_deref(), Some("b"));
        menu.field_answers.insert("copy".into(), false.into());
        menu.focused_key = Some("a".into());
        menu.should_restore_focus = false;
        add_data_and_render(&mut menu, vec![DataEvent::Text("c\n".into())]);
        assert_eq!(row_values(&menu), ["a", "b", "c", "?"]);
        assert_eq!(menu.focused_key.as_deref(), Some("a"));
        assert!(menu.should_restore_focus);
        assert_eq!(menu.field_answers["copy"], false);
        assert_eq!(menu.answer(vec!["b".into()]), Ok(Reply::Answered { picked: vec!["b".into()], fields: menu.field_answers.clone() }));
    }

    #[test]
    fn multi_checks_the_defaults_once() {
        let (mut menu, _stream) = menu(&["--multi", "--default", "b", "a", "b"]);
        assert_eq!(menu.checked_values, ["b"]);
        menu.checked_values.clear();
        menu.render();
        assert!(menu.checked_values.is_empty());
        assert_eq!(menu.answer(vec!["a".into()]), Ok(Reply::Answered { picked: vec!["a".into()], fields: Map::new() }));
    }

    #[test]
    fn numbers_are_checked() {
        let template = "<Input name=\"delay\" label=\"Delay\" type=\"number\"/><Button>Go</Button>";
        let (mut menu, _stream) = menu(&["--template", template, "x"]);
        let answer = |menu: &ActiveMenu| menu.answer(vec!["Go".into()]).map(|reply| match reply {
            Reply::Answered { fields, .. } => fields["delay"].clone(),
            Reply::Cancelled => Value::Null,
        });
        assert_eq!(answer(&menu), Ok(Value::Null));
        menu.field_answers.insert("delay".into(), " 2 ".into());
        assert_eq!(answer(&menu), Ok(2.into()));
        menu.field_answers.insert("delay".into(), "1.5".into());
        assert_eq!(answer(&menu), Ok(1.5.into()));
        menu.field_answers.insert("delay".into(), "soon".into());
        assert_eq!(answer(&menu), Err("Delay: \"soon\" is not a number".into()));
    }
}
