//! What a menu shows: rows of the lines of the data, or a Jinja template
//! rendered with the data, which is XML like
//!
//! ```xml
//! <Heading>Places</Heading>
//! <Row value="/home/me" icon="user-home" description="~">Home <Button value="term" key="Alt+t">Terminal</Button></Row>
//! <Select name="area" label="Area" options="Screen,Window" value="Window"/>
//! ```

use minijinja::{AutoEscape, Environment, ErrorKind};
use serde_json::Value;

mod data;
mod markup;
mod shortcut;
#[cfg(test)]
mod tests;
mod xml;

pub use data::Data;
pub use shortcut::Shortcut;

#[derive(Debug, Clone, PartialEq)]
pub enum Component {
    Heading(String),
    Text(String),
    Error(String),
    Image(String),
    Row(Row),
    ButtonsInOneRow(Vec<Button>),
    Field(Field),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub icon_name_or_path: Option<String>,
    pub description: String,
    pub selected: bool,
    pub disabled: bool,
    pub active: bool,
    pub urgent: bool,
    pub buttons: Vec<Button>,
}

impl Row {
    pub fn plain(text: &str) -> Self {
        Self {
            label: text.into(),
            value: text.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    pub label: String,
    pub value: String,
    pub key: Option<Shortcut>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub initial_answer: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    Select { options: Vec<String>, multiple: bool },
    Checkbox,
    Input { placeholder: String, password: bool, is_number: bool },
}

pub fn build_components(template: Option<&str>, data: &Data) -> Vec<Component> {
    let mut components: Vec<Component> = data.failure.iter().cloned().map(Component::Error).collect();
    let Some(template) = template else {
        components.extend(data.lines().into_iter().map(|line| Component::Row(Row::plain(line))));
        return components;
    };
    let (variables, json_error) = data.template_variables();
    components.extend(json_error.map(Component::Error));
    let rendered = xml_environment()
        .render_str(template, variables)
        .map_err(|error| describe_jinja_error(&error))
        .and_then(|rendered| parse_rendered(template, &rendered, data.cwd.as_deref()));
    match rendered {
        Ok(rendered) => components.extend(rendered),
        Err(error) => components.push(Component::Error(error)),
    }
    components
}

/// Finds the mistakes which don't depend on the data. The others, like a
/// missing field, are shown in the menu when the data comes.
pub fn check_template(template: &str) -> Result<(), String> {
    let no_data_yet = Data {
        loading: true,
        ..Default::default()
    };
    match xml_environment().render_str(template, no_data_yet.template_variables().0) {
        Ok(rendered) => parse_rendered(template, &rendered, None).map(|_| ()),
        Err(error) if matches!(error.kind(), ErrorKind::InvalidOperation | ErrorKind::UndefinedError) => Ok(()),
        Err(error) => Err(describe_jinja_error(&error)),
    }
}

pub fn uses_data(template: &str) -> bool {
    match Environment::new().template_from_str(template) {
        Ok(template) => template
            .undeclared_variables(false)
            .iter()
            .any(|name| data::VARIABLES_WITH_DATA.contains(&name.as_str())),
        Err(_) => true,
    }
}

pub fn describe_jinja_error(error: &minijinja::Error) -> String {
    let detail = error.detail().map(|d| format!(": {d}")).unwrap_or_default();
    format!("template line {}: {}{detail}", error.line().unwrap_or(1), error.kind())
}

fn xml_environment() -> Environment<'static> {
    let mut environment = Environment::new();
    environment.set_auto_escape_callback(|_| AutoEscape::Html);
    environment
}

fn parse_rendered(template: &str, rendered: &str, cwd: Option<&str>) -> Result<Vec<Component>, String> {
    xml::parse_xml(rendered)
        .and_then(|nodes| markup::read_components(&nodes, cwd))
        .map_err(|error| error.locate(template, rendered))
}
