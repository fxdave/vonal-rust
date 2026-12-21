//! The messages between vonal and a script plugin, one JSON object per line.
//! See `docs/plugin-protocol.md`.
//! Unknown fields are ignored, so newer scripts work with older vonal versions.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The protocol version vonal speaks. A script that needs a newer one is stopped.
pub const PROTOCOL_VERSION: u32 = 1;

/// vonal -> script
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToScript {
    /// The answer to `hello`, it's sent once before anything else
    Init {
        protocol: u32,
        name: String,
        config: Map<String, Value>,
    },
    /// The config of the plugin has changed
    Config { config: Map<String, Value> },
    /// The query has changed. `query` is without the prefix.
    Query {
        id: u64,
        query: String,
        full_query: String,
    },
    /// The user has activated an action that has an `id`
    Action {
        action: String,
        row: Option<String>,
        query_id: u64,
        query: String,
        full_query: String,
    },
}

impl ToScript {
    pub fn to_line(&self) -> String {
        let mut line = serde_json::to_string(self).expect("the messages are always serializable");
        line.push('\n');
        line
    }
}

/// script -> vonal
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromScript {
    /// The first message of the script
    Hello {
        protocol: u32,
        /// The default prefix, the user can change it in the config
        #[serde(default)]
        prefix: Option<String>,
        /// The config keys of the plugin with their defaults
        #[serde(default)]
        config: Map<String, Value>,
    },
    /// The results of a query. Without `id` they are for the current query.
    Rows {
        #[serde(default)]
        id: Option<u64>,
        #[serde(default)]
        rows: Vec<Row>,
        /// `false` lets the next plugins handle the query
        #[serde(default = "default_true", rename = "break")]
        claim: bool,
    },
    /// A line above the rows until the query changes
    Message {
        text: String,
        #[serde(default)]
        error: bool,
    },
    SetQuery {
        query: String,
    },
    Show,
    Hide,
    Toggle,
    Copy {
        text: String,
    },
    /// Starts a program in the background, the first item is the program
    Run {
        command: Vec<String>,
    },
    Notify {
        summary: String,
        #[serde(default)]
        body: Option<String>,
    },
}

fn default_true() -> bool {
    true
}

impl FromScript {
    pub fn parse(line: &str) -> Result<Self, String> {
        serde_json::from_str(line).map_err(|error| error.to_string())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Row {
    pub id: Option<String>,
    pub label: String,
    pub description: Option<String>,
    /// The first one runs when the label is activated, the others are buttons after it.
    /// A row without actions is plain text.
    pub actions: Vec<Action>,
    pub style: RowStyle,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Action {
    /// When it's set, vonal sends an `action` message to the script
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub label: String,
    /// Commands that vonal runs itself, e.g. `copy`
    #[serde(default, rename = "do")]
    pub commands: Vec<FromScript>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowStyle {
    #[default]
    Normal,
    Header,
    Dim,
    Error,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_to_the_script_are_single_lines() {
        let line = ToScript::Query {
            id: 3,
            query: "a\nb".into(),
            full_query: "t a\nb".into(),
        }
        .to_line();
        assert_eq!(line.matches('\n').count(), 1);
        let parsed: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            parsed,
            json!({"type": "query", "id": 3, "query": "a\nb", "full_query": "t a\nb"})
        );
    }

    #[test]
    fn init_and_action_are_serialized() {
        let mut config = Map::new();
        config.insert("limit".into(), json!(5));
        let init = ToScript::Init {
            protocol: 1,
            name: "todo".into(),
            config,
        };
        assert_eq!(
            serde_json::to_value(&init).unwrap(),
            json!({"type": "init", "protocol": 1, "name": "todo", "config": {"limit": 5}})
        );
        let action = ToScript::Action {
            action: "done".into(),
            row: Some("r1".into()),
            query_id: 2,
            query: "milk".into(),
            full_query: "todo milk".into(),
        };
        assert_eq!(
            serde_json::to_value(&action).unwrap(),
            json!({"type": "action", "action": "done", "row": "r1", "query_id": 2,
                   "query": "milk", "full_query": "todo milk"})
        );
    }

    #[test]
    fn hello_has_defaults() {
        assert_eq!(
            FromScript::parse(r#"{"type":"hello","protocol":1}"#).unwrap(),
            FromScript::Hello {
                protocol: 1,
                prefix: None,
                config: Map::new()
            }
        );
    }

    #[test]
    fn rows_are_parsed() {
        let message = FromScript::parse(
            r#"{"type":"rows","id":7,"rows":[
                {"label":"Title","style":"header"},
                {"id":"a","label":"Apple","description":"fruit","actions":[
                    {"id":"eat","label":"Eat"},
                    {"label":"Copy","do":[{"type":"copy","text":"Apple"},{"type":"hide"}]}
                ]}
            ]}"#,
        )
        .unwrap();
        let FromScript::Rows { id, rows, claim } = message else {
            panic!("not rows: {message:?}");
        };
        assert_eq!(id, Some(7));
        assert!(claim);
        assert_eq!(rows[0].style, RowStyle::Header);
        assert!(rows[0].actions.is_empty());
        assert_eq!(rows[1].description.as_deref(), Some("fruit"));
        assert_eq!(rows[1].actions[0].id.as_deref(), Some("eat"));
        assert_eq!(
            rows[1].actions[1].commands,
            vec![
                FromScript::Copy {
                    text: "Apple".into()
                },
                FromScript::Hide
            ]
        );
    }

    #[test]
    fn rows_can_continue_the_flow() {
        let message = FromScript::parse(r#"{"type":"rows","break":false}"#).unwrap();
        assert_eq!(
            message,
            FromScript::Rows {
                id: None,
                rows: vec![],
                claim: false
            }
        );
    }

    #[test]
    fn commands_are_parsed() {
        assert_eq!(
            FromScript::parse(r#"{"type":"run","command":["notify-send","hi; rm -rf /"]}"#)
                .unwrap(),
            FromScript::Run {
                command: vec!["notify-send".into(), "hi; rm -rf /".into()]
            }
        );
        assert_eq!(
            FromScript::parse(r#"{"type":"set_query","query":"x"}"#).unwrap(),
            FromScript::SetQuery { query: "x".into() }
        );
        assert_eq!(
            FromScript::parse(r#"{"type":"message","text":"oops","error":true}"#).unwrap(),
            FromScript::Message {
                text: "oops".into(),
                error: true
            }
        );
    }

    #[test]
    fn bad_messages_are_errors() {
        assert!(FromScript::parse("not json").is_err());
        assert!(FromScript::parse(r#"{"type":"explode"}"#).is_err());
        assert!(FromScript::parse(r#"{"type":"copy"}"#).is_err());
    }
}
