use super::*;

type NewPlugin = fn() -> Box<dyn Plugin>;

const COMPILED_PLUGINS: &[(&str, NewPlugin)] = &[
    #[cfg(feature = "menu_plugin")]
    ("menu_plugin", || Box::new(menu::Menu::new())),
    #[cfg(feature = "math_plugin")]
    ("math_plugin", || Box::new(math::Math::new())),
    #[cfg(feature = "pass_plugin")]
    ("pass_plugin", || Box::new(pass::Pass::new())),
    #[cfg(feature = "launcher_plugin")]
    ("launcher_plugin", || Box::new(launcher::Launcher::new())),
];

pub fn compiled_names() -> impl Iterator<Item = &'static str> {
    COMPILED_PLUGINS.iter().map(|(name, _)| *name)
}

pub fn is_compiled(name: &str) -> bool {
    compiled_names().any(|compiled| compiled == name)
}

pub fn exists(name: &str) -> bool {
    #[cfg(feature = "plugin_host")]
    if plugin_host::exists(name) {
        return true;
    }
    is_compiled(name)
}

pub fn create(name: &str) -> Option<Box<dyn Plugin>> {
    if let Some((_, new)) = COMPILED_PLUGINS.iter().find(|(compiled, _)| *compiled == name) {
        return Some(new());
    }
    #[cfg(feature = "plugin_host")]
    if plugin_host::exists(name) {
        return Some(Box::new(plugin_host::WasmPlugin::new(name)));
    }
    None
}

pub fn unknown_plugin_error(name: &str) -> ConfigError {
    let message = format!(
        "The plugin \"{name}\" in plugins is unknown. vonal is compiled with: {}.",
        compiled_names().collect::<Vec<_>>().join(", ")
    );
    #[cfg(feature = "plugin_host")]
    let message = format!("{message} {}", plugin_host::describe_available());
    ConfigError::BadEntryError {
        name: "plugins",
        message: Some(message),
    }
}
