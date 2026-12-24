//! A lenient XML: attributes may be bare (`checked`), and a `&` which starts no
//! entity is a `&` itself.

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<Attribute>,
    pub children: Vec<Node>,
    pub at: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub name: String,
    pub value: String,
    pub at: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Element(Element),
    Text(String, usize),
}

/// A mistake at a byte of the rendered template. `needle` is looked up in
/// the template itself, to tell where the mistake is there.
#[derive(Debug)]
pub struct Error {
    pub at: usize,
    pub needle: String,
    pub message: String,
}

pub fn error<T>(at: usize, needle: &str, message: impl Into<String>) -> Result<T, Error> {
    Err(Error {
        at,
        needle: needle.into(),
        message: message.into(),
    })
}

fn line_col(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at.min(text.len())];
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    (before.matches('\n').count() + 1, before[line_start..].chars().count() + 1)
}

impl Error {
    /// Where it is in the template: the same occurrence of the needle as in
    /// the rendered text, or else its first one. Without it, the rendered line.
    pub fn locate(self, template: &str, rendered: &str) -> String {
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

const ELEMENTS_WITHOUT_CHILDREN: &[&str] = &["Image", "Input", "Checkbox", "Select"];

pub fn parse_xml(text: &str) -> Result<Vec<Node>, Error> {
    let mut at = 0;
    parse_children(text, &mut at, None)
}

fn parse_children(text: &str, at: &mut usize, parent: Option<&Element>) -> Result<Vec<Node>, Error> {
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
            nodes.push(Node::Element(parse_element(text, at)?));
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            nodes.push(Node::Text(decode_entities(&rest[..end]), *at));
            *at += end;
        }
    }
}

fn parse_element(text: &str, at: &mut usize) -> Result<Element, Error> {
    let start = *at;
    *at += 1;
    let name = take_name(text, at);
    if name.is_empty() {
        return error(start, "", "expected a name after <, write &lt; for the sign");
    }
    let mut element = Element {
        name,
        attributes: Vec::new(),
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
            value = decode_entities(&text[*at + 1..*at + 1 + end]);
            *at += end + 2;
        }
        element.attributes.push(Attribute { name: attr, value, at: attr_at });
    }
    if !ELEMENTS_WITHOUT_CHILDREN.contains(&element.name.as_str()) {
        element.children = parse_children(text, at, Some(&element))?;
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

fn decode_entities(text: &str) -> String {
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
