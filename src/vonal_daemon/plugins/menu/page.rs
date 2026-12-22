//! What a menu shows: rows of components, from the lines of the data, or
//! from a Jinja template rendered with the data, which is XML like
//!
//! ```xml
//! <Heading>Places</Heading>
//! <Row value="/home/me" icon="user-home" description="~">Home <Button value="term" key="Alt+t">Terminal</Button></Row>
//! <Select name="area" label="Area" options="Screen,Window" value="Window"/>
//! ```

use egui::{Key, Modifiers};
use minijinja::{AutoEscape, Environment, ErrorKind};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum Component {
    Heading(String),
    Text(String),
    /// A message in red
    Error(String),
    Image(String),
    Row(Row),
    /// Buttons side by side, in a row of their own
    Buttons(Vec<Button>),
    Field(Field),
}

/// A row which is picked
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    /// A name of the icon theme, or a path
    pub icon: Option<String>,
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

/// A named control. Its answer is printed in a JSON object.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    /// The answer at the start: a string, a list of strings, or a bool
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    Select { options: Vec<String>, multiple: bool },
    Checkbox,
    Input { placeholder: String, password: bool, number: bool },
}

/// A key with modifiers, like `Alt+t`
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl Shortcut {
    /// `Alt+1`, `Ctrl+Shift+d`, `F2`, `Delete`… A letter, a digit or space
    /// needs Ctrl or Alt, so it can still be typed.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut modifiers = Modifiers::NONE;
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let name = parts.pop().unwrap_or_default();
        for part in parts {
            match part.to_lowercase().as_str() {
                "ctrl" | "control" => modifiers.ctrl = true,
                "alt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                _ => return Err(format!("unknown modifier \"{part}\" in \"{text}\", it can be Ctrl, Alt or Shift")),
            }
        }
        let name = if name.eq_ignore_ascii_case("return") { "enter" } else { name };
        let key = KEYS
            .iter()
            .copied()
            .find(|key| key.name().eq_ignore_ascii_case(name))
            .ok_or(format!("unknown key \"{name}\" in \"{text}\""))?;
        let typed = key.name().len() == 1 || key == Key::Space;
        if typed && !modifiers.ctrl && !modifiers.alt {
            return Err(format!("\"{text}\" needs Ctrl or Alt, the key is for typing"));
        }
        Ok(Self { key, modifiers })
    }

    pub fn matches(&self, key: Key, modifiers: &Modifiers) -> bool {
        self.key == key
            && (self.modifiers.ctrl, self.modifiers.alt, self.modifiers.shift)
                == (modifiers.ctrl, modifiers.alt, modifiers.shift)
    }
}

impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = self.modifiers;
        for (on, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
            if on {
                f.write_str(name)?;
            }
        }
        // `Alt+T` reads like it needs Shift
        f.write_str(&self.key.name().to_lowercase())
    }
}

const KEYS: &[Key] = {
    use Key::*;
    &[
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z, Num0, Num1,
        Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, F1, F2, F3, F4, F5, F6, F7, F8, F9, F10,
        F11, F12, Enter, Tab, Space, Backspace, Delete, Insert, Home, End, PageUp, PageDown, ArrowUp,
        ArrowDown, ArrowLeft, ArrowRight,
    ]
};

/// The data of a menu: stdin, or the output of `--data`
#[derive(Debug, Clone, Default)]
pub struct Data {
    pub text: String,
    /// The data source hasn't finished
    pub loading: bool,
    /// Why the data command failed
    pub failure: Option<String>,
    /// It's JSON, or JSON Lines
    pub json: bool,
    /// Where relative paths of `<Row file>` are
    pub dir: Option<String>,
}

impl Data {
    /// The non-empty lines. While loading, the last one may not be whole.
    pub fn lines(&self) -> Vec<&str> {
        let text = match self.loading {
            true => self.text.rsplit_once('\n').map_or("", |(whole, _)| whole),
            false => &self.text,
        };
        text.lines().filter(|line| !line.is_empty()).collect()
    }

    /// The variables of the template, and why the JSON is wrong
    fn context(&self) -> (Value, Option<String>) {
        let mut items = Vec::new();
        let mut error = None;
        if self.json {
            for value in serde_json::Deserializer::from_str(&self.text).into_iter::<Value>() {
                match value {
                    Ok(value) => items.push(value),
                    Err(e) if e.is_eof() && self.loading => break,
                    Err(e) => {
                        error = Some(format!("the data isn't JSON: {e}"));
                        break;
                    }
                }
            }
        }
        let data = match items.as_slice() {
            [one] => one.clone(),
            _ => Value::Object(Map::new()),
        };
        let mut context = match &data {
            Value::Object(fields) => fields.clone(),
            _ => Map::new(),
        };
        context.insert("lines".into(), self.lines().into());
        context.insert("items".into(), items.into());
        context.insert("data".into(), data);
        context.insert("loading".into(), self.loading.into());
        (Value::Object(context), error)
    }
}

/// The components of the data: its lines, or the rendered template
pub fn components(template: Option<&str>, data: &Data) -> Vec<Component> {
    let mut components: Vec<Component> = data.failure.iter().cloned().map(Component::Error).collect();
    let Some(template) = template else {
        components.extend(data.lines().into_iter().map(|line| Component::Row(Row::plain(line))));
        return components;
    };
    let (context, error) = data.context();
    components.extend(error.map(Component::Error));
    match render(template, &context, data.dir.as_deref()) {
        Ok(rendered) => components.extend(rendered),
        Err(error) => components.push(Component::Error(error)),
    }
    components
}

/// Whether the template works, with no data yet. A mistake which depends
/// on the data, like a missing field, is shown in the menu when it comes.
pub fn check(template: &str) -> Result<(), String> {
    let data = Data {
        loading: true,
        ..Default::default()
    };
    let rendered = match env().render_str(template, data.context().0) {
        Err(error) if matches!(error.kind(), ErrorKind::InvalidOperation | ErrorKind::UndefinedError) => return Ok(()),
        rendered => rendered.map_err(|error| describe(&error))?,
    };
    markup(template, &rendered, None).map(|_| ())
}

/// Whether the template shows the data, or only uses `loading`
pub fn uses_data(template: &str) -> bool {
    match Environment::new().template_from_str(template) {
        Ok(template) => template.undeclared_variables(false).iter().any(|name| ["lines", "items", "data"].contains(&name.as_str())),
        Err(_) => true,
    }
}

/// A mistake of a Jinja template, and where it is
pub fn describe(error: &minijinja::Error) -> String {
    let detail = error.detail().map(|d| format!(": {d}")).unwrap_or_default();
    format!("template line {}: {}{detail}", error.line().unwrap_or(1), error.kind())
}

fn env() -> Environment<'static> {
    let mut env = Environment::new();
    env.set_auto_escape_callback(|_| AutoEscape::Html);
    env
}

fn render(template: &str, context: &Value, dir: Option<&str>) -> Result<Vec<Component>, String> {
    let rendered = env().render_str(template, context).map_err(|error| describe(&error))?;
    markup(template, &rendered, dir)
}

/// The components of the rendered template
fn markup(template: &str, rendered: &str, dir: Option<&str>) -> Result<Vec<Component>, String> {
    let nodes = parse_xml(rendered).map_err(|error| error.locate(template, rendered))?;
    read(&nodes, dir).map_err(|error| error.locate(template, rendered))
}

// XML: elements, attributes which may be bare (`checked`), text, entities
// and comments. A `&` which starts no entity is a `&` itself.

#[derive(Debug, Clone, PartialEq)]
struct Element {
    name: String,
    attrs: Vec<(String, String, usize)>,
    children: Vec<Node>,
    at: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Element(Element),
    Text(String, usize),
}

/// A mistake at a byte of the rendered template. `needle` is the text
/// which is looked up in the template, to tell where it is there.
#[derive(Debug)]
struct Error {
    at: usize,
    needle: String,
    message: String,
}

fn error<T>(at: usize, needle: &str, message: impl Into<String>) -> Result<T, Error> {
    Err(Error {
        at,
        needle: needle.into(),
        message: message.into(),
    })
}

/// Line and column, from 1, of the byte
fn line_col(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at.min(text.len())];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (before.matches('\n').count() + 1, before[line_start..].chars().count() + 1)
}

impl Error {
    /// Where it is in the template: the same occurrence of the needle as in
    /// the rendered text, or else its first one. Without it, the rendered line.
    fn locate(self, template: &str, rendered: &str) -> String {
        let in_template: Vec<usize> = match self.needle.as_str() {
            "" => Vec::new(),
            needle => template.match_indices(needle).map(|(i, _)| i).collect(),
        };
        let nth = rendered[..self.at.min(rendered.len())].matches(self.needle.as_str()).count();
        let found = in_template.get(nth).or(in_template.first());
        match found {
            Some(&at) => {
                let (line, col) = line_col(template, at);
                format!("template line {line}, column {col}: {}", self.message)
            }
            None => {
                let (line, col) = line_col(rendered, self.at);
                let text = rendered.lines().nth(line - 1).unwrap_or_default().trim();
                format!("rendered line {line}, column {col}: {}\n  {text}", self.message)
            }
        }
    }
}

/// Components which have no children
const VOID: &[&str] = &["Image", "Input", "Checkbox", "Select"];

fn parse_xml(text: &str) -> Result<Vec<Node>, Error> {
    let mut at = 0;
    let nodes = children(text, &mut at, None)?;
    Ok(nodes)
}

/// The nodes until `</parent>`, or the end
fn children(text: &str, at: &mut usize, parent: Option<&Element>) -> Result<Vec<Node>, Error> {
    let mut nodes = Vec::new();
    loop {
        let rest = &text[*at..];
        if rest.is_empty() {
            return match parent {
                Some(parent) => error(parent.at, &format!("<{}", parent.name), format!("<{}> isn't closed", parent.name)),
                None => Ok(nodes),
            };
        }
        if let Some(comment) = rest.strip_prefix("<!--") {
            let end = comment.find("-->").ok_or(Error { at: *at, needle: "<!--".into(), message: "the comment isn't closed".into() })?;
            *at += 4 + end + 3;
        } else if let Some(closing) = rest.strip_prefix("</") {
            let end = closing.find('>').unwrap_or(closing.len());
            let name = closing[..end].trim();
            return match parent {
                Some(parent) if parent.name == name => {
                    *at += 2 + end + 1;
                    Ok(nodes)
                }
                Some(parent) => error(*at, &format!("</{name}"), format!("expected </{}>, found </{name}>", parent.name)),
                None => error(*at, &format!("</{name}"), format!("</{name}> closes nothing")),
            };
        } else if rest.starts_with('<') {
            nodes.push(Node::Element(element(text, at)?));
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            nodes.push(Node::Text(decode(&rest[..end]), *at));
            *at += end;
        }
    }
}

fn element(text: &str, at: &mut usize) -> Result<Element, Error> {
    let start = *at;
    *at += 1;
    let name = take_name(text, at);
    if name.is_empty() {
        return error(start, "", "expected a name after <, write &lt; for the sign");
    }
    let mut element = Element {
        name,
        attrs: Vec::new(),
        children: Vec::new(),
        at: start,
    };
    loop {
        *at += text[*at..].len() - text[*at..].trim_start().len();
        let rest = &text[*at..];
        if rest.starts_with("/>") {
            *at += 2;
            return Ok(element);
        }
        if rest.starts_with('>') {
            *at += 1;
            break;
        }
        let attr_at = *at;
        let attr = take_name(text, at);
        if attr.is_empty() {
            let found = rest.chars().next().map_or("the end".into(), |c| format!("\"{c}\""));
            let needle = format!("<{}", element.name);
            return error(attr_at, &needle, format!("expected an attribute or > in <{}>, found {found}", element.name));
        }
        let mut value = "true".to_string();
        if text[*at..].starts_with('=') {
            *at += 1;
            let quote = text[*at..].chars().next().filter(|c| matches!(c, '"' | '\''));
            let Some(quote) = quote else {
                return error(attr_at, &format!("{attr}="), format!("the value of {attr} needs quotes, like {attr}=\"…\""));
            };
            let end = text[*at + 1..].find(quote).ok_or(Error {
                at: attr_at,
                needle: format!("{attr}="),
                message: format!("the value of {attr} isn't closed"),
            })?;
            value = decode(&text[*at + 1..*at + 1 + end]);
            *at += end + 2;
        }
        element.attrs.push((attr, value, attr_at));
    }
    if !VOID.contains(&element.name.as_str()) {
        element.children = children(text, at, Some(&element))?;
    }
    Ok(element)
}

fn take_name(text: &str, at: &mut usize) -> String {
    let rest = &text[*at..];
    let end = rest
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')))
        .unwrap_or(rest.len());
    *at += end;
    rest[..end].to_string()
}

/// `&amp;`, `&lt;`, `&#39;`, `&#x2f;`…
fn decode(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        decoded.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest[1..].find(';').filter(|&end| end <= 8).and_then(|end| {
            let name = &rest[1..=end];
            let code = match name {
                "amp" => '&' as u32,
                "lt" => '<' as u32,
                "gt" => '>' as u32,
                "quot" => '"' as u32,
                "apos" => '\'' as u32,
                _ => match name.strip_prefix("#x").or(name.strip_prefix("#X")) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => name.strip_prefix('#')?.parse().ok()?,
                },
            };
            Some((char::from_u32(code)?, end + 2))
        });
        let (c, len) = entity.unwrap_or(('&', 1));
        decoded.push(c);
        rest = &rest[len..];
    }
    decoded.push_str(rest);
    decoded
}

// The components, from the XML

/// Each component and its attributes
const COMPONENTS: &[(&str, &[&str])] = &[
    ("Heading", &[]),
    ("Text", &[]),
    ("Image", &["src"]),
    ("Row", &["value", "file", "icon", "description", "selected", "disabled", "active", "urgent"]),
    ("Button", &["value", "key"]),
    ("Select", &["name", "label", "options", "value", "multiple"]),
    ("Checkbox", &["name", "label", "checked"]),
    ("Input", &["name", "label", "placeholder", "type", "value"]),
];

const TOP: &[&str] = &["Heading", "Text", "Image", "Row", "Button", "Select", "Checkbox", "Input"];

/// The edits from one to the other
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for j in 0..b.len() {
            let next = (row[j + 1] + 1).min(row[j] + 1).min(previous + usize::from(ca != b[j]));
            previous = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// `, did you mean X?` with the closest of the names, if it's close
fn suggest<'a>(name: &str, names: &[&'a str]) -> Option<&'a str> {
    let limit = name.chars().count().div_ceil(2).clamp(1, 2);
    let name = name.to_lowercase();
    names
        .iter()
        .map(|known| (distance(&name, &known.to_lowercase()), *known))
        .filter(|(d, _)| *d <= limit)
        .min_by_key(|(d, _)| *d)
        .map(|(_, known)| known)
}

/// Checks the element's name, place and attributes
fn check_element(element: &Element, allowed: &[&str], parent: &str) -> Result<(), Error> {
    let needle = format!("<{}", element.name);
    let Some((_, attrs)) = COMPONENTS.iter().find(|(name, _)| *name == element.name) else {
        let names: Vec<&str> = COMPONENTS.iter().map(|(name, _)| *name).collect();
        let hint = suggest(&element.name, &names).map_or(String::new(), |known| format!(", did you mean <{known}>?"));
        return error(element.at, &needle, format!("unknown component <{}>{hint}", element.name));
    };
    if !allowed.contains(&element.name.as_str()) {
        let message = format!("<{}> can't be in {parent}, it can have <{}>", element.name, allowed.join(">, <"));
        return error(element.at, &needle, message);
    }
    for (attr, _, at) in &element.attrs {
        if !attrs.contains(&attr.as_str()) {
            let can = match suggest(attr, attrs) {
                _ if attrs.is_empty() => String::new(),
                Some(known) => format!(", did you mean {known}?"),
                None => format!(", it can have {}", attrs.join(", ")),
            };
            return error(*at, attr, format!("<{}> has no attribute {attr}{can}", element.name));
        }
    }
    Ok(())
}

fn attr<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    element.attrs.iter().find(|(attr, ..)| attr == name).map(|(_, value, _)| value.as_str())
}

fn flag(element: &Element, name: &str) -> Result<bool, Error> {
    match element.attrs.iter().find(|(attr, ..)| attr == name) {
        None => Ok(false),
        Some((_, value, at)) => match value.as_str() {
            "true" | "" => Ok(true),
            "false" => Ok(false),
            _ => error(*at, name, format!("{name} is true or false, not \"{value}\"")),
        },
    }
}

/// The text in the element, whitespace collapsed, and the child elements
fn content(element: &Element) -> (String, Vec<&Element>) {
    let mut text = String::new();
    let mut elements = Vec::new();
    for child in &element.children {
        match child {
            Node::Text(part, _) => text.push_str(part),
            Node::Element(child) => {
                text.push(' ');
                elements.push(child);
            }
        }
    }
    (text.split_whitespace().collect::<Vec<_>>().join(" "), elements)
}

fn button(element: &Element) -> Result<Button, Error> {
    let (label, _) = content(element);
    let key = match attr(element, "key") {
        None => None,
        Some(key) => Some(Shortcut::parse(key).or_else(|message| error(element.at, &format!("\"{key}\""), message))?),
    };
    Ok(Button {
        value: attr(element, "value").map_or(label.clone(), str::to_string),
        label,
        key,
    })
}

/// The components of the rendered template
fn read(nodes: &[Node], dir: Option<&str>) -> Result<Vec<Component>, Error> {
    let mut components = Vec::new();
    for node in nodes {
        let element = match node {
            Node::Text(text, _) if text.trim().is_empty() => continue,
            Node::Text(text, at) => {
                let text = text.trim();
                return error(*at, text, format!("text must be in a component, like <Text>{text}</Text>"));
            }
            Node::Element(element) => element,
        };
        check_element(element, TOP, "the top")?;
        let name = element.name.as_str();
        let only_text = |element: &Element| -> Result<String, Error> {
            let (text, children) = content(element);
            match children.first() {
                Some(child) => error(child.at, &format!("<{}", child.name), format!("<{}> has only text", element.name)),
                None => Ok(text),
            }
        };
        let field = |kind, value| -> Result<Component, Error> {
            let field_name = attr(element, "name").filter(|n| !n.is_empty());
            let Some(field_name) = field_name else {
                return error(element.at, &format!("<{name}"), format!("<{name}> needs a name, the key of its answer"));
            };
            Ok(Component::Field(Field {
                name: field_name.into(),
                label: attr(element, "label").unwrap_or_default().into(),
                kind,
                value,
            }))
        };
        let component = match name {
            "Heading" => Component::Heading(only_text(element)?),
            "Text" => Component::Text(only_text(element)?),
            "Image" => Component::Image(attr(element, "src").unwrap_or_default().into()),
            "Button" => {
                let button = button(element)?;
                if let Some(Component::Buttons(buttons)) = components.last_mut() {
                    buttons.push(button);
                    continue;
                }
                Component::Buttons(vec![button])
            }
            "Row" => {
                let (label, children) = content(element);
                let mut buttons = Vec::new();
                for child in children {
                    check_element(child, &["Button"], "<Row>")?;
                    buttons.push(button(child)?);
                }
                let file = attr(element, "file").filter(|file| !file.is_empty());
                let value = attr(element, "value").or(file).map(str::to_string);
                let label = match (label.is_empty(), file) {
                    (true, Some(file)) => with_tilde(file),
                    (true, None) => value.clone().unwrap_or_default(),
                    (false, _) => label,
                };
                let icon = attr(element, "icon").filter(|i| !i.is_empty()).map(str::to_string);
                Component::Row(Row {
                    value: value.unwrap_or_else(|| label.clone()),
                    label,
                    icon: icon.or_else(|| file.map(|file| file_icon(file, dir))),
                    description: attr(element, "description").unwrap_or_default().into(),
                    selected: flag(element, "selected")?,
                    disabled: flag(element, "disabled")?,
                    active: flag(element, "active")?,
                    urgent: flag(element, "urgent")?,
                    buttons,
                })
            }
            "Select" => {
                let multiple = flag(element, "multiple")?;
                let list = |text: &str| -> Vec<String> {
                    text.split(',').map(str::trim).filter(|v| !v.is_empty()).map(str::to_string).collect()
                };
                let options = list(attr(element, "options").unwrap_or_default());
                let Some(first) = options.first().cloned() else {
                    return error(element.at, "<Select", "<Select> needs options, like options=\"Small,Large\"");
                };
                let value = match (multiple, attr(element, "value")) {
                    (true, value) => list(value.unwrap_or_default()).into(),
                    (false, value) => value.map_or(first, str::to_string).into(),
                };
                field(FieldKind::Select { options, multiple }, value)?
            }
            "Checkbox" => field(FieldKind::Checkbox, flag(element, "checked")?.into())?,
            _ => {
                let kind = attr(element, "type").unwrap_or("text");
                if !["text", "password", "number"].contains(&kind) {
                    return error(element.at, " type=", format!("type=\"{kind}\" is unknown, it can be text, password or number"));
                }
                let input = FieldKind::Input {
                    placeholder: attr(element, "placeholder").unwrap_or_default().into(),
                    password: kind == "password",
                    number: kind == "number",
                };
                field(input, attr(element, "value").unwrap_or_default().into())?
            }
        };
        components.push(component);
    }
    Ok(components)
}

/// The icons of the files' extensions: their MIME type's, then a generic one
const FILE_ICONS: &[(&str, &str)] = &[
    ("png", "image-png,image-x-generic"),
    ("jpg jpeg", "image-jpeg,image-x-generic"),
    ("gif webp bmp svg", "image-x-generic"),
    ("mp3 ogg opus flac wav m4a", "audio-x-generic"),
    ("mp4 mkv webm avi mov", "video-x-generic"),
    ("html htm", "text-html,text-x-generic"),
    ("sh py rs js ts c h cpp go", "text-x-script,text-x-generic"),
    ("pdf", "application-pdf,x-office-document"),
    ("odt doc docx rtf", "x-office-document"),
    ("ods xls xlsx csv", "x-office-spreadsheet"),
    ("odp ppt pptx", "x-office-presentation"),
    ("zip tar gz xz zst bz2 7z rar", "package-x-generic"),
];

/// A folder, or the icon of the file's type from its extension
fn file_icon(file: &str, dir: Option<&str>) -> String {
    let path = match (file.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::Path::new(&home).join(rest),
        _ => std::path::Path::new(dir.unwrap_or("")).join(file),
    };
    if path.is_dir() {
        return "folder".into();
    }
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let found = FILE_ICONS.iter().find(|(extensions, _)| extensions.split(' ').any(|e| e == extension));
    found.map_or("text-x-generic", |(_, icon)| icon).to_string()
}

/// The path with `~` for the home directory
fn with_tilde(path: &str) -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    match path.strip_prefix(home.trim_end_matches('/')) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("~{rest}"),
        _ => path.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(text: &str, loading: bool) -> Data {
        Data { text: text.into(), loading, ..Default::default() }
    }

    fn json(text: &str, loading: bool) -> Data {
        Data { json: true, ..data(text, loading) }
    }

    fn render_with(template: &str, text: &str) -> Vec<Component> {
        components(Some(template), &data(text, false))
    }

    fn labels(components: &[Component]) -> Vec<String> {
        components
            .iter()
            .map(|component| match component {
                Component::Row(row) => format!("{}={}", row.label, row.value),
                Component::Heading(text) => format!("# {text}"),
                Component::Text(text) => format!("text {text}"),
                Component::Error(text) => format!("error {text}"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn row(component: &Component) -> &Row {
        match component {
            Component::Row(row) => row,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn plain_lines_without_a_template() {
        let rows = components(None, &data("a\n\n b\tc \r\nTom & Jerry <1>\n", false));
        assert_eq!(labels(&rows), ["a=a", " b\tc = b\tc ", "Tom & Jerry <1>=Tom & Jerry <1>"]);
        // while loading, the last line may be cut
        assert_eq!(labels(&components(None, &data("a\nb", true))), ["a=a"]);
        assert_eq!(labels(&components(None, &data("a\nb", false))), ["a=a", "b=b"]);
    }

    #[test]
    fn each_kind_of_data() {
        let template = "{% for line in lines %}<Row>{{ line }}</Row>{% endfor %}<Text>{{ items|length }} {{ data|length }}</Text>";
        assert_eq!(labels(&render_with(template, "x\ny\n")), ["x=x", "y=y", "text 0 0"]);
        // only lines without --json, even if they look like JSON
        assert_eq!(labels(&render_with(template, "[draft] notes.txt\n{a}\n")), ["[draft] notes.txt=[draft] notes.txt", "{a}={a}", "text 0 0"]);
        let render_with = |template: &str, text: &str| components(Some(template), &json(text, false));
        // JSON Lines
        let template = "{% for item in items %}<Row value=\"{{ item.id }}\">{{ item.name }}</Row>{% endfor %}";
        let rows = render_with(template, "{\"id\": 1, \"name\": \"one\"}\n{\"id\": 2, \"name\": \"two\"}\n");
        assert_eq!(labels(&rows), ["one=1", "two=2"]);
        // one document: `data`, and its fields
        let template = "<Heading>{{ title }}</Heading>{% for k, v in data.places | items %}<Row value=\"{{ v }}\">{{ k }}</Row>{% endfor %}";
        let rows = render_with(template, "{\"title\": \"Places\", \"places\": {\"Home\": \"/home\"}}");
        assert_eq!(labels(&rows), ["# Places", "Home=/home"]);
        // `data | items` works before the data comes
        let template = "{% if loading %}<Text>Loading</Text>{% endif %}{% for k, v in data | items %}<Row>{{ k }}</Row>{% endfor %}";
        assert_eq!(labels(&components(Some(template), &json("", true))), ["text Loading"]);
        assert_eq!(labels(&components(Some(template), &json("{\"a\": 1, \"b\"", true))), ["text Loading"]);
        assert_eq!(labels(&render_with(template, "{\"a\": 1}")), ["a=a"]);
        // broken JSON, once it's all there
        let rows = render_with(template, "{\"a\": 1,");
        assert!(matches!(&rows[0], Component::Error(e) if e.starts_with("the data isn't JSON")), "{rows:?}");
    }

    #[test]
    fn rows_of_files() {
        let dir = std::env::temp_dir().join(format!("vonal-menu-files-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("photos.png")).unwrap();
        let home = std::env::var("HOME").unwrap();
        let template = "{% for f in lines %}<Row file=\"{{ f }}\"/>{% endfor %}\
                        <Row file=\"a.pdf\" value=\"v\" icon=\"star\">Mine</Row>";
        let text = format!("{home}/a.PNG\n{home}/notes.txt\nphotos.png\n/x/Report.pdf\n/x/{home}/music.flac\n/x/noext\n");
        let data = Data { dir: Some(dir.to_string_lossy().into()), ..data(&text, false) };
        let rows: Vec<(String, String, String)> = components(Some(template), &data)
            .iter()
            .map(|c| (row(c).label.clone(), row(c).value.clone(), row(c).icon.clone().unwrap()))
            .collect();
        let expected = [
            ("~/a.PNG".into(), format!("{home}/a.PNG"), "image-png,image-x-generic"),
            ("~/notes.txt".into(), format!("{home}/notes.txt"), "text-x-generic"),
            // relative to where vonalc runs: a directory
            ("photos.png".into(), "photos.png".into(), "folder"),
            ("/x/Report.pdf".into(), "/x/Report.pdf".into(), "application-pdf,x-office-document"),
            (format!("/x/{home}/music.flac"), format!("/x/{home}/music.flac"), "audio-x-generic"),
            ("/x/noext".into(), "/x/noext".into(), "text-x-generic"),
            ("Mine".into(), "v".into(), "star"),
        ];
        let expected: Vec<(String, String, String)> = expected.into_iter().map(|(l, v, i)| (l, v, i.to_string())).collect();
        assert_eq!(rows, expected);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn values_are_escaped() {
        let template = "{% for line in lines %}<Row value=\"{{ line }}\" description='{{ line }}'>{{ line }}</Row>{% endfor %}";
        let rows = render_with(template, "Tom & Jerry <1>.mp4\n\"quoted\" it's a/b\n");
        assert_eq!(row(&rows[0]).value, "Tom & Jerry <1>.mp4");
        assert_eq!(row(&rows[0]).label, "Tom & Jerry <1>.mp4");
        assert_eq!(row(&rows[1]).description, "\"quoted\" it's a/b");
        // even when it looks like markup
        let rows = render_with("<Row>{{ lines[0] }}</Row>", "</Row><Row>x\n");
        assert_eq!(labels(&rows), ["</Row><Row>x=</Row><Row>x"]);
    }

    #[test]
    fn every_component() {
        let template = r#"
            <!-- a comment -->
            <Heading>Places</Heading>
            <Text>Pick one</Text>
            <Image src="folder"/>
            <Row value="/home" icon="user-home" description="~" selected active="true" urgent="false">
              Home <Button value="term /home" key="Alt+t">Terminal</Button>
            </Row>
            <Row disabled>Trash</Row>
            <Button value="new">New</Button><Button>Quit</Button>
            <Select name="area" label="Area" options="Screen, Window" value="Window"/>
            <Select name="inc" multiple options="Shadow,Pointer" value="Shadow"/>
            <Checkbox name="copy" label="Copy" checked/>
            <Input name="delay" label="Delay" type="number" placeholder="seconds" value="3">
        "#;
        let c = render_with(template, "");
        assert_eq!(c[0], Component::Heading("Places".into()));
        assert_eq!(c[1], Component::Text("Pick one".into()));
        assert_eq!(c[2], Component::Image("folder".into()));
        let home = row(&c[3]);
        assert_eq!((home.label.as_str(), home.value.as_str(), home.description.as_str()), ("Home", "/home", "~"));
        assert_eq!(home.icon.as_deref(), Some("user-home"));
        assert!(home.selected && home.active && !home.urgent && !home.disabled);
        assert_eq!(home.buttons[0].value, "term /home");
        assert_eq!(home.buttons[0].key.unwrap().to_string(), "Alt+t");
        assert!(row(&c[4]).disabled);
        let Component::Buttons(buttons) = &c[5] else { panic!("{:?}", c[5]) };
        assert_eq!(buttons.iter().map(|b| b.value.as_str()).collect::<Vec<_>>(), ["new", "Quit"]);
        let fields: Vec<(&str, &Value)> = c[6..]
            .iter()
            .map(|c| match c {
                Component::Field(f) => (f.name.as_str(), &f.value),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            fields,
            [("area", &"Window".into()), ("inc", &vec!["Shadow"].into()), ("copy", &true.into()), ("delay", &"3".into())]
        );
        let Component::Field(Field { kind: FieldKind::Select { options, .. }, .. }) = &c[7] else { panic!() };
        assert_eq!(options, &["Shadow", "Pointer"]);
    }

    #[test]
    fn errors_point_into_the_template() {
        let error = |template: &str| match &render_with(template, "a\nb\n")[..] {
            [Component::Error(error)] => error.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            error("<Heading>x</Heading>\n{% for l in lines %}\n  <Rwo>{{ l }}</Rwo>\n{% endfor %}"),
            "template line 3, column 3: unknown component <Rwo>, did you mean <Row>?"
        );
        assert_eq!(error("<Row\n  icn=\"x\">a</Row>"), "template line 2, column 3: <Row> has no attribute icn, did you mean icon?");
        assert_eq!(error("<Row icn=\"x\">a</Row>"), "template line 1, column 6: <Row> has no attribute icn, did you mean icon?");
        assert_eq!(
            error("<Row zzz>a</Row>"),
            "template line 1, column 6: <Row> has no attribute zzz, it can have value, file, icon, description, selected, disabled, active, urgent"
        );
        assert_eq!(error("<Row disabled=\"no\">a</Row>"), "template line 1, column 6: disabled is true or false, not \"no\"");
        assert_eq!(error("<Row>a</Text>"), "template line 1, column 7: expected </Row>, found </Text>");
        assert_eq!(error("<Row>a"), "template line 1, column 1: <Row> isn't closed");
        assert_eq!(error("hello"), "template line 1, column 1: text must be in a component, like <Text>hello</Text>");
        assert_eq!(error("<Row>a <Text>b</Text></Row>"), "template line 1, column 8: <Text> can't be in <Row>, it can have <Button>");
        assert_eq!(error("<Row><Button key=\"t\">T</Button></Row>"), "template line 1, column 18: \"t\" needs Ctrl or Alt, the key is for typing");
        assert_eq!(error("<Input label=\"x\"/>"), "template line 1, column 1: <Input> needs a name, the key of its answer");
        assert_eq!(error("{% for %}"), "template line 1: syntax error: unexpected end of block, expected in");
        // made by the template: the rendered line
        assert_eq!(error("{{ '<' | safe }}{{ 'Bad/>' | safe }}"), "rendered line 1, column 1: unknown component <Bad>\n  <Bad/>");
        assert!(check("<Row>{% if loading %}</Text>{% endif %}</Row>").unwrap_err().contains("found </Text>"));
        assert!(check("<Row>a</Row>").is_ok());
        // the fields of JSON data are only there when it comes
        assert!(check("{% for k, v in places|items %}<Row>{{ k }}</Row>{% endfor %}").is_ok());
        assert!(check("{{ x|nofilter }}").is_err());
    }

    #[test]
    fn shortcuts() {
        let alt = Shortcut::parse("Alt+1").unwrap();
        assert!(alt.matches(Key::Num1, &Modifiers::ALT));
        assert!(!alt.matches(Key::Num1, &Modifiers::NONE));
        assert_eq!(Shortcut::parse("control+shift+Return").unwrap().to_string(), "Ctrl+Shift+enter");
        assert_eq!(Shortcut::parse("F2").unwrap().key, Key::F2);
        assert!(Shortcut::parse("Super+1").is_err());
        assert!(Shortcut::parse("Alt+Nope").is_err());
        assert!(Shortcut::parse("Shift+space").is_err());
    }
}
