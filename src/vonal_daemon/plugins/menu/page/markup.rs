use super::{
    xml::{error, Attribute, Element, Error, Node},
    Button, Component, Field, FieldKind, Row, Shortcut,
};
use crate::plugins::menu::files;

const ATTRIBUTES_OF_COMPONENTS: &[(&str, &[&str])] = &[
    ("Heading", &[]),
    ("Text", &[]),
    ("Image", &["src"]),
    ("Row", &["value", "file", "icon", "description", "selected", "disabled", "active", "urgent"]),
    ("Button", &["value", "key"]),
    ("Select", &["name", "label", "options", "value", "multiple"]),
    ("Checkbox", &["name", "label", "checked"]),
    ("Input", &["name", "label", "placeholder", "type", "value"]),
];

pub fn read_components(nodes: &[Node], cwd: Option<&str>) -> Result<Vec<Component>, Error> {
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
        check_name_and_attributes(element)?;
        let component = match element.name.as_str() {
            "Heading" => Component::Heading(read_only_text(element)?),
            "Text" => Component::Text(read_only_text(element)?),
            "Image" => Component::Image(attribute(element, "src").unwrap_or_default().into()),
            "Button" => {
                let button = read_button(element)?;
                if let Some(Component::ButtonsInOneRow(buttons)) = components.last_mut() {
                    buttons.push(button);
                    continue;
                }
                Component::ButtonsInOneRow(vec![button])
            }
            "Row" => Component::Row(read_row(element, cwd)?),
            "Select" => Component::Field(read_select(element)?),
            "Checkbox" => {
                let is_checked = flag(element, "checked")?;
                Component::Field(named_field(element, FieldKind::Checkbox, is_checked.into())?)
            }
            _ => Component::Field(read_input(element)?),
        };
        components.push(component);
    }
    Ok(components)
}

fn read_row(element: &Element, cwd: Option<&str>) -> Result<Row, Error> {
    let (text, children) = text_and_elements(element);
    let mut buttons = Vec::new();
    for child in children {
        check_name_and_attributes(child)?;
        if child.name != "Button" {
            let message = format!("<{}> can't be in <Row>, it can have <Button>", child.name);
            return error(child.at, &opening(child), message);
        }
        buttons.push(read_button(child)?);
    }
    let file = attribute(element, "file").filter(|file| !file.is_empty());
    let value = attribute(element, "value").or(file);
    let label = match (text.is_empty(), file) {
        (false, _) => text,
        (true, Some(file)) => files::abbreviate_home(file),
        (true, None) => value.unwrap_or_default().to_string(),
    };
    let icon = attribute(element, "icon").filter(|icon| !icon.is_empty());
    Ok(Row {
        value: value.unwrap_or(&label).to_string(),
        label,
        icon_name_or_path: icon.or_else(|| file.map(|file| files::icon_names(file, cwd))).map(str::to_string),
        description: attribute(element, "description").unwrap_or_default().into(),
        selected: flag(element, "selected")?,
        disabled: flag(element, "disabled")?,
        active: flag(element, "active")?,
        urgent: flag(element, "urgent")?,
        buttons,
    })
}

fn read_button(element: &Element) -> Result<Button, Error> {
    let (label, _) = text_and_elements(element);
    let key = match attribute(element, "key") {
        None => None,
        Some(key) => Some(Shortcut::parse(key).or_else(|message| error(element.at, &format!("\"{key}\""), message))?),
    };
    Ok(Button {
        value: attribute(element, "value").unwrap_or(&label).to_string(),
        label,
        key,
    })
}

fn read_select(element: &Element) -> Result<Field, Error> {
    let options = split_list(attribute(element, "options").unwrap_or_default());
    let Some(first) = options.first().cloned() else {
        return error(element.at, "<Select", "<Select> needs options, like options=\"Small,Large\"");
    };
    let multiple = flag(element, "multiple")?;
    let value = attribute(element, "value");
    let initial_answer = match multiple {
        true => split_list(value.unwrap_or_default()).into(),
        false => value.map_or(first, str::to_string).into(),
    };
    named_field(element, FieldKind::Select { options, multiple }, initial_answer)
}

fn read_input(element: &Element) -> Result<Field, Error> {
    let kind = attribute(element, "type").unwrap_or("text");
    if !["text", "password", "number"].contains(&kind) {
        return error(element.at, " type=", format!("type=\"{kind}\" is unknown, it can be text, password or number"));
    }
    let input = FieldKind::Input {
        placeholder: attribute(element, "placeholder").unwrap_or_default().into(),
        password: kind == "password",
        is_number: kind == "number",
    };
    named_field(element, input, attribute(element, "value").unwrap_or_default().into())
}

fn named_field(element: &Element, kind: FieldKind, initial_answer: serde_json::Value) -> Result<Field, Error> {
    match attribute(element, "name").filter(|name| !name.is_empty()) {
        Some(name) => Ok(Field {
            name: name.into(),
            label: attribute(element, "label").unwrap_or_default().into(),
            kind,
            initial_answer,
        }),
        None => error(element.at, &opening(element), format!("<{}> needs a name, the key of its answer", element.name)),
    }
}

fn split_list(text: &str) -> Vec<String> {
    text.split(',').map(str::trim).filter(|item| !item.is_empty()).map(str::to_string).collect()
}

fn opening(element: &Element) -> String {
    format!("<{}", element.name)
}

fn check_name_and_attributes(element: &Element) -> Result<(), Error> {
    let name = &element.name;
    let Some((_, known_attributes)) = ATTRIBUTES_OF_COMPONENTS.iter().find(|(known, _)| known == name) else {
        let names: Vec<&str> = ATTRIBUTES_OF_COMPONENTS.iter().map(|(name, _)| *name).collect();
        let hint = closest_name(name, &names).map_or(String::new(), |known| format!(", did you mean <{known}>?"));
        return error(element.at, &opening(element), format!("unknown component <{name}>{hint}"));
    };
    for Attribute { name: given, at, .. } in &element.attributes {
        if !known_attributes.contains(&given.as_str()) {
            let hint = match closest_name(given, known_attributes) {
                _ if known_attributes.is_empty() => String::new(),
                Some(known) => format!(", did you mean {known}?"),
                None => format!(", it can have {}", known_attributes.join(", ")),
            };
            return error(*at, given, format!("<{name}> has no attribute {given}{hint}"));
        }
    }
    Ok(())
}

fn closest_name<'a>(name: &str, known_names: &[&'a str]) -> Option<&'a str> {
    let max_distance = name.chars().count().div_ceil(2).clamp(1, 2);
    let name = name.to_lowercase();
    known_names
        .iter()
        .map(|known| (edit_distance(&name, &known.to_lowercase()), *known))
        .filter(|(distance, _)| *distance <= max_distance)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, known)| known)
}

fn edit_distance(a: &str, b: &str) -> usize {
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

fn attribute<'a>(element: &'a Element, name: &str) -> Option<&'a str> {
    let attribute = element.attributes.iter().find(|attribute| attribute.name == name)?;
    Some(&attribute.value)
}

fn flag(element: &Element, name: &str) -> Result<bool, Error> {
    match element.attributes.iter().find(|attribute| attribute.name == name) {
        None => Ok(false),
        Some(Attribute { value, at, .. }) => match value.as_str() {
            "true" | "" => Ok(true),
            "false" => Ok(false),
            _ => error(*at, name, format!("{name} is true or false, not \"{value}\"")),
        },
    }
}

fn read_only_text(element: &Element) -> Result<String, Error> {
    let (text, children) = text_and_elements(element);
    match children.first() {
        Some(child) => error(child.at, &opening(child), format!("<{}> has only text", element.name)),
        None => Ok(text),
    }
}

fn text_and_elements(element: &Element) -> (String, Vec<&Element>) {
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
    let with_collapsed_spaces = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (with_collapsed_spaces, elements)
}
