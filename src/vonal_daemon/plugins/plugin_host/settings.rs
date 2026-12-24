//! The settings of a plugin, in its section of the config

use super::{
    bindings::vonal::plugin::config::{self, Value},
    host::HostState,
};

impl config::Host for HostState {
    fn get_or_create(&mut self, key: String, default: Value) -> wasmtime::Result<Result<Value, String>> {
        let Some(builder) = self.config.as_mut() else {
            return Ok(Err("the config can only be read in configure".into()));
        };
        let Some(existing) = builder.get::<toml::Value>(&key) else {
            match to_toml(&default) {
                Ok(value) => builder.set(&key, value),
                Err(error) => return Ok(Err(error)),
            }
            return Ok(Ok(default));
        };
        Ok(convert_to_type_of(&existing, &default).ok_or_else(|| {
            format!(
                "Wrong config file entry at {}.{key}: it should be {}.",
                self.name,
                type_name(&default)
            )
        }))
    }

    fn get(&mut self, key: String) -> wasmtime::Result<Option<Value>> {
        let value = self.config.as_ref().and_then(|builder| builder.get::<toml::Value>(&key));
        Ok(value.map(|value| from_toml(&value)))
    }
}

fn to_toml(value: &Value) -> Result<toml::Value, String> {
    Ok(match value {
        Value::Boolean(value) => toml::Value::Boolean(*value),
        Value::Integer(value) => toml::Value::Integer(*value),
        Value::Float(value) => toml::Value::Float(*value),
        Value::Text(value) => toml::Value::String(value.clone()),
        Value::Texts(values) => {
            toml::Value::Array(values.iter().cloned().map(toml::Value::String).collect())
        }
        Value::Toml(text) => {
            let table: toml::Table = format!("value = {text}")
                .parse()
                .map_err(|error| format!("the default isn't a TOML value: {text}: {error}"))?;
            table
                .get("value")
                .cloned()
                .ok_or_else(|| format!("the default isn't a TOML value: {text}"))?
        }
    })
}

fn from_toml(value: &toml::Value) -> Value {
    match value {
        toml::Value::Boolean(value) => Value::Boolean(*value),
        toml::Value::Integer(value) => Value::Integer(*value),
        toml::Value::Float(value) => Value::Float(*value),
        toml::Value::String(value) => Value::Text(value.clone()),
        toml::Value::Array(values) if values.iter().all(toml::Value::is_str) => Value::Texts(
            values
                .iter()
                .filter_map(|value| value.as_str().map(str::to_string))
                .collect(),
        ),
        other => Value::Toml(other.to_string()),
    }
}

fn convert_to_type_of(value: &toml::Value, default: &Value) -> Option<Value> {
    let converted = from_toml(value);
    match (default, converted) {
        (Value::Boolean(_), value @ Value::Boolean(_)) => Some(value),
        (Value::Integer(_), value @ Value::Integer(_)) => Some(value),
        (Value::Float(_), value @ Value::Float(_)) => Some(value),
        (Value::Float(_), Value::Integer(value)) => Some(Value::Float(value as f64)),
        (Value::Text(_), value @ Value::Text(_)) => Some(value),
        (Value::Texts(_), value @ Value::Texts(_)) => Some(value),
        (Value::Toml(_), _) => Some(Value::Toml(value.to_string())),
        _ => None,
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Boolean(_) => "true or false",
        Value::Integer(_) => "an integer",
        Value::Float(_) => "a number",
        Value::Text(_) => "a string",
        Value::Texts(_) => "a list of strings",
        Value::Toml(_) => "a TOML value",
    }
}

#[cfg(test)]
mod tests {
    use wasmtime_wasi::WasiCtx;

    use super::{config::Host as _, *};
    use crate::{config::ConfigBuilder, plugins::plugin_host::capabilities::Capabilities};

    fn state_with_config(toml: &str) -> HostState {
        let mut state = HostState::new("todo", Capabilities::default(), WasiCtx::builder().build());
        let table: toml::Table = toml.parse().unwrap();
        let mut builder = ConfigBuilder::default();
        for (key, value) in table {
            builder.set(&key, value);
        }
        state.config = Some(builder);
        state
    }

    #[test]
    fn missing_settings_are_created() {
        let mut state = state_with_config("");
        let value = state.get_or_create("prefix".into(), Value::Text("todo ".into()));
        assert_eq!(value.unwrap(), Ok(Value::Text("todo ".into())));
        let value = state.get_or_create("sizes".into(), Value::Toml("[1, 2]".into()));
        assert_eq!(value.unwrap(), Ok(Value::Toml("[1, 2]".into())));
        let config = state.config.unwrap();
        assert_eq!(config.get::<String>("prefix"), Some("todo ".into()));
        assert_eq!(config.get::<Vec<i64>>("sizes"), Some(vec![1, 2]));
    }

    #[test]
    fn settings_are_read_with_their_type() {
        let mut state = state_with_config(
            "prefix = \"t \"\nlimit = 3\nscale = 2\nnames = []\nwrong = 1\nlist = [1]",
        );
        let mut get = |key: &str, default: Value| state.get_or_create(key.into(), default).unwrap();
        assert_eq!(get("prefix", Value::Text("todo".into())), Ok(Value::Text("t ".into())));
        assert_eq!(get("limit", Value::Integer(9)), Ok(Value::Integer(3)));
        assert_eq!(get("scale", Value::Float(1.5)), Ok(Value::Float(2.0)));
        assert_eq!(get("names", Value::Texts(vec!["a".into()])), Ok(Value::Texts(vec![])));
        assert_eq!(
            get("wrong", Value::Text("x".into())),
            Err("Wrong config file entry at todo.wrong: it should be a string.".into())
        );
        assert_eq!(get("list", Value::Toml("[]".into())), Ok(Value::Toml("[1]".into())));
        assert_eq!(state.get("limit".into()).unwrap(), Some(Value::Integer(3)));
        assert_eq!(state.get("nothing".into()).unwrap(), None);
    }

    #[test]
    fn settings_are_only_available_in_configure() {
        let mut state = state_with_config("");
        state.config = None;
        assert!(state
            .get_or_create("a".into(), Value::Boolean(true))
            .unwrap()
            .is_err());
    }
}
