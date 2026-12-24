//! The plugins are written in the WebAssembly text format

use std::{
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::*;

pub fn temp_dir() -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "vonal-plugin-host-test-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn plugin(name: &str, component: &str, config: &str) -> (WasmPlugin, Result<ConfigBuilder, ConfigError>) {
    let dir = temp_dir();
    fs::write(dir.join(format!("{name}.wasm")), component).unwrap();
    let mut plugin = WasmPlugin::with_dirs(name, vec![dir.clone()], dir.join("data"));
    let table: toml::Table = config.parse().unwrap();
    let mut builder = ConfigBuilder::default();
    for (key, value) in table {
        builder.set(&key, value);
    }
    let result = plugin.configure(builder);
    (plugin, result)
}

/// `search` is the body of the core function, which can call `$row`, `$primary` (with a string at
/// memory 16, of 2 bytes: "hi") and `$get_or_create`.
fn component(configure_result: u32, search: &str) -> String {
    format!(
        r#"
(component
  (import "vonal:plugin/ui@0.1.0" (instance $ui
    (export "row" (func))
    (export "primary-action" (func (param "text" string) (result bool)))
  ))
  (import "vonal:plugin/query@0.1.0" (instance $query
    (export "set" (func (param "text" string)))
  ))
  (core module $libc
    (memory (export "mem") 1)
    (global $next (mut i32) (i32.const 1024))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32)
      (local $at i32)
      (local.set $at (global.get $next))
      (global.set $next (i32.add (global.get $next) (local.get 3)))
      (local.get $at))
  )
  (core instance $libc (instantiate $libc))
  (core func $row (canon lower (func $ui "row")))
  (core func $primary (canon lower (func $ui "primary-action") (memory (core memory $libc "mem"))))
  (core func $set_query (canon lower (func $query "set") (memory (core memory $libc "mem"))))
  (core module $plugin
    (import "libc" "mem" (memory 1))
    (import "host" "row" (func $row))
    (import "host" "primary-action" (func $primary (param i32 i32) (result i32)))
    (import "host" "set-query" (func $set_query (param i32 i32)))
    (data (i32.const 16) "hi")
    ;; result<_, string>: Err("bad")
    (data (i32.const 32) "\01\00\00\00\30\00\00\00\03\00\00\00")
    (data (i32.const 48) "bad")
    (func (export "configure") (result i32) (i32.const {configure_result}))
    (func (export "search") {search})
  )
  (core instance $plugin (instantiate $plugin
    (with "libc" (instance $libc))
    (with "host" (instance
      (export "row" (func $row))
      (export "primary-action" (func $primary))
      (export "set-query" (func $set_query))
    ))
  ))
  (func $configure (result (result (error string)))
    (canon lift (core func $plugin "configure") (memory (core memory $libc "mem"))))
  (func $search (canon lift (core func $plugin "search")))
  (instance $exports
    (export "configure" (func $configure))
    (export "search" (func $search))
  )
  (export "vonal:plugin/plugin@0.1.0" (instance $exports))
)
"#
    )
}

const OK: u32 = 0;
const BAD: u32 = 32;

fn search(plugin: &mut WasmPlugin, query: &str) -> (Result<ui::Built, String>, String) {
    let mut result = None;
    egui::__run_test_ui(|ui| {
        result = Some(plugin.build_ui(ui, query));
    });
    let query = plugin
        .host_state()
        .filter(|state| state.effects.query_changed)
        .map_or(query.to_string(), |state| state.query.clone());
    (result.unwrap(), query)
}

fn failure(plugin: &WasmPlugin) -> Option<&str> {
    match &plugin.state {
        State::Failed { reason } => Some(reason),
        _ => None,
    }
}

#[test]
fn builds_its_ui() {
    let body = "(call $row) (drop (call $primary (i32.const 16) (i32.const 2))) (call $set_query (i32.const 16) (i32.const 2))";
    let (mut plugin, result) = plugin("hello", &component(OK, body), "");
    assert!(result.is_ok());
    assert_eq!(failure(&plugin), None);
    let (built, query) = search(&mut plugin, "x");
    assert_eq!(built.unwrap().keyboard_rows, 1);
    assert_eq!(query, "hi");
    assert_eq!(plugin.command_name(), None);
    assert!(plugin.data_home.join("hello").is_dir());
}

#[test]
fn a_loop_is_stopped() {
    let (mut plugin, _) = plugin("looping", &component(OK, "(loop $forever (br $forever))"), "");
    let started = std::time::Instant::now();
    let (built, _) = search(&mut plugin, "x");
    let error = built.unwrap_err();
    assert!(error.contains("took longer than 250 ms"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));
    plugin.stop(error);
    assert!(failure(&plugin).is_some());
    assert!(search(&mut plugin, "x").0.is_err());
    plugin.configure(ConfigBuilder::default()).unwrap();
    assert_eq!(failure(&plugin), None);
}

#[test]
fn a_trap_is_an_error() {
    let (mut plugin, _) = plugin("trapping", &component(OK, "(unreachable)"), "");
    let error = search(&mut plugin, "x").0.unwrap_err();
    assert!(error.contains("unreachable"), "{error}");
}

#[test]
fn ui_outside_search_is_an_error() {
    let configure = component(OK, "").replace(
        "(func (export \"configure\") (result i32) (i32.const 0))",
        "(func (export \"configure\") (result i32) (call $row) (i32.const 0))",
    );
    let (plugin, result) = plugin("early", &configure, "");
    assert!(result.is_ok());
    let error = failure(&plugin).unwrap();
    assert!(error.contains("only be built in search"), "{error}");
}

#[test]
fn its_config_error_is_a_config_error() {
    let (_, result) = plugin("picky", &component(BAD, ""), "");
    let Err(ConfigError::BadEntryError { message, .. }) = result else {
        panic!("expected a config error");
    };
    assert_eq!(message.as_deref(), Some("The plugin \"picky\": bad"));
}

#[test]
fn not_a_component() {
    let (broken, result) = plugin("broken", "not wasm", "");
    assert!(result.is_ok());
    assert!(failure(&broken).unwrap().contains("isn't a WebAssembly component"));

    let (empty, _) = plugin("empty", "(component)", "");
    let error = failure(&empty).unwrap();
    assert!(error.contains("doesn't export vonal:plugin/plugin@0.1.0"), "{error}");
}

#[test]
fn reloads_when_its_file_changes() {
    let (mut plugin, _) = plugin("changing", &component(OK, ""), "");
    assert!(search(&mut plugin, "x").0.is_ok());
    let path = plugin.loaded_file.as_ref().unwrap().path.clone();
    // the time may be the same, so the size has to be different
    fs::write(&path, component(OK, "(unreachable) (nop)")).unwrap();
    plugin.configure(ConfigBuilder::default()).unwrap();
    assert!(search(&mut plugin, "x").0.is_err());
}

#[test]
fn commands_cannot_shadow_vonals() {
    assert!(is_valid_command("todo"));
    assert!(!is_valid_command("show"));
    assert!(!is_valid_command("two words"));
    assert!(!is_valid_command(""));
    assert!(!is_valid_command("--help"));
}

#[test]
fn completes_with_its_optional_export() {
    let completing = component(OK, "")
        .replace(
            "    (func (export \"configure\")",
            "    (data (i32.const 64) \"\\50\\00\\00\\00\\01\\00\\00\\00\")
    (data (i32.const 80) \"\\60\\00\\00\\00\\06\\00\\00\\00\\68\\00\\00\\00\\07\\00\\00\\00\")
    (data (i32.const 96) \"--fast\\00\\00go fast\")
    (func (export \"complete\") (param i32 i32) (result i32) (i32.const 64))
    (func (export \"configure\")",
        )
        .replace(
            "  (export \"vonal:plugin/plugin@0.1.0\" (instance $exports))",
            "  (export \"vonal:plugin/plugin@0.1.0\" (instance $exports))
  (func $complete (param \"args\" (list string)) (result (list (tuple string string)))
    (canon lift (core func $plugin \"complete\") (memory (core memory $libc \"mem\")) (realloc (core func $libc \"realloc\"))))
  (instance $completion (export \"complete\" (func $complete)))
  (export \"vonal:plugin/completion@0.1.0\" (instance $completion))",
        );
    let (mut completing, result) = plugin("completing", &completing, "");
    assert!(result.is_ok() && failure(&completing).is_none(), "{:?}", failure(&completing));
    let args = ["--f".to_string()];
    assert_eq!(completing.complete_last_argument(&args, None), [Completion::new("--fast", "go fast")]);
    let (mut plain, _) = plugin("plain", &component(OK, ""), "");
    assert!(plain.complete_last_argument(&args, None).is_empty());
    assert!(failure(&plain).is_none());
}
