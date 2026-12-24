use serde_json::{Map, Value};

pub const VARIABLES_WITH_DATA: [&str; 3] = [LINES, ITEMS, DATA];
const LINES: &str = "lines";
const ITEMS: &str = "items";
const DATA: &str = "data";

#[derive(Debug, Clone, Default)]
pub struct Data {
    pub text: String,
    pub loading: bool,
    pub failure: Option<String>,
    pub is_json: bool,
    pub cwd: Option<String>,
}

impl Data {
    pub fn lines(&self) -> Vec<&str> {
        let whole_lines = match self.loading {
            true => self.text.rsplit_once('\n').map_or("", |(whole, _cut_line)| whole),
            false => &self.text,
        };
        whole_lines.lines().filter(|line| !line.is_empty()).collect()
    }

    /// The JSON before a mistake is still in the variables
    pub fn template_variables(&self) -> (Value, Option<String>) {
        let mut items = Vec::new();
        let mut error = None;
        if self.is_json {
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
        let mut variables = match &data {
            Value::Object(fields) => fields.clone(),
            _ => Map::new(),
        };
        variables.insert(LINES.into(), self.lines().into());
        variables.insert(ITEMS.into(), items.into());
        variables.insert(DATA.into(), data);
        variables.insert("loading".into(), self.loading.into());
        (Value::Object(variables), error)
    }
}
