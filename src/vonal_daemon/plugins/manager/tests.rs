use std::os::unix::net::UnixStream;

use super::*;
use crate::common::{PluginReply, EXIT_ERROR};
#[cfg(feature = "menu_plugin")]
use crate::plugins::menu;

impl PluginManager {
    fn push(&mut self, name: &str, plugin: Box<dyn Plugin>) {
        self.listed_plugins.push(NamedPlugin {
            name: name.into(),
            plugin,
        });
    }
}

struct Echo;
impl Plugin for Echo {
    fn search(&mut self, _ui: &mut Ui, _ctx: &mut PluginContext<'_>) {}
    fn command_name(&self) -> Option<&str> {
        Some("echo")
    }
    fn run_command(
        &mut self,
        args: Vec<String>,
        _stdin: Option<String>,
        client: PluginClient,
        ctx: &mut CommandContext<'_>,
    ) {
        *ctx.query = "echoed".into();
        ctx.show_window();
        client.reply(PluginOutput::stdout(args.join(" ")));
    }
}

#[cfg(feature = "menu_plugin")]
fn is_waiting_for_reply(mut stream: &UnixStream) -> bool {
    stream.set_nonblocking(true).unwrap();
    let read = std::io::Read::read(&mut stream, &mut [0; 1]);
    read.is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock)
}

fn reply_and_wants_window(manager: &mut PluginManager, name: &str, args: &[&str]) -> (PluginReply, bool) {
    let (mut stream, daemon) = UnixStream::pair().unwrap();
    let mut query = String::new();
    let mut ctx = CommandContext::new(&mut query);
    let args = args.iter().map(|arg| arg.to_string()).collect();
    manager.run_command(name, args, None, PluginClient::new(daemon), &mut ctx);
    let wants_window = ctx.wants_window();
    (bincode::deserialize_from(&mut stream).unwrap(), wants_window)
}

#[test]
fn routes_commands_by_name() {
    let mut manager = PluginManager::new();
    manager.push("echo_plugin", Box::new(Echo));
    let (reply, wants_window) = reply_and_wants_window(&mut manager, "echo", &["a", "b"]);
    assert_eq!(reply, PluginReply::Output(PluginOutput::stdout("a b".into())));
    assert!(wants_window);
}

#[cfg(feature = "menu_plugin")]
#[test]
fn completes_the_commands_and_their_arguments() {
    let mut manager = PluginManager::new();
    manager.push("echo_plugin", Box::new(Echo));
    manager.push("menu_plugin", Box::new(menu::Menu::new()));
    let words = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
    let names: Vec<String> = manager.complete_last_word(&words(&[""]), None).into_iter().map(|command| command.text).collect();
    assert_eq!(names, ["echo", "menu"]);
    let options = manager.complete_last_word(&words(&["menu", "--"]), None);
    assert!(options.contains(&Completion::new("--multi", "pick several items")), "{options:?}");
    assert!(manager.complete_last_word(&words(&["echo", ""]), None).is_empty());
    assert!(manager.complete_last_word(&words(&["nope", ""]), None).is_empty());
}

#[test]
fn unknown_command() {
    let mut manager = PluginManager::new();
    manager.push("echo_plugin", Box::new(Echo));
    let (reply, wants_window) = reply_and_wants_window(&mut manager, "nope", &[]);
    let PluginReply::Output(output) = reply else {
        panic!("expected an output");
    };
    assert_eq!(output.exit_code, EXIT_ERROR);
    assert!(output.stderr.contains("\"nope\""));
    assert!(!wants_window);
}

#[cfg(feature = "menu_plugin")]
#[test]
fn commands_work_without_the_plugin_in_the_config() {
    let mut config_without_menu = ConfigBuilder::default();
    config_without_menu.set("plugins", Vec::<String>::new());
    let mut manager = PluginManager::new();
    manager.configure(config_without_menu).unwrap();
    assert!(manager.listed_plugins.is_empty());

    let (reply, _) = reply_and_wants_window(&mut manager, "menu", &["--help"]);
    let PluginReply::Output(output) = reply else {
        panic!("expected an output");
    };
    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.starts_with("Usage: vonalc menu"));
    assert_eq!(reply_and_wants_window(&mut manager, "menu", &[]).0, PluginReply::StreamStdin);
}

#[cfg(feature = "menu_plugin")]
#[test]
fn an_open_menu_stays_when_the_plugins_change() {
    let configure = |manager: &mut PluginManager, plugins: &[&str]| {
        let mut builder = ConfigBuilder::default();
        let plugins: Vec<String> = plugins.iter().map(|p| p.to_string()).collect();
        builder.set("plugins", plugins);
        manager.configure(builder).unwrap();
    };
    let mut manager = PluginManager::new();
    configure(&mut manager, &[]);
    let (stream, daemon) = UnixStream::pair().unwrap();
    let mut query = String::new();
    let mut ctx = CommandContext::new(&mut query);
    let args = vec!["--".to_string(), "a".to_string(), "b".to_string()];
    manager.run_command("menu", args, None, PluginClient::new(daemon), &mut ctx);
    assert!(manager.is_modal());

    configure(&mut manager, &["menu_plugin"]);
    assert!(manager.is_modal());
    configure(&mut manager, &[]);
    assert!(manager.is_modal());
    assert!(is_waiting_for_reply(&stream));
}

#[cfg(feature = "menu_plugin")]
#[test]
fn an_unknown_plugin_changes_nothing() {
    let configure = |manager: &mut PluginManager, plugins: &[&str]| {
        let mut builder = ConfigBuilder::default();
        let plugins: Vec<String> = plugins.iter().map(|p| p.to_string()).collect();
        builder.set("plugins", plugins);
        manager.configure(builder).map(|_| ())
    };
    let mut manager = PluginManager::new();
    configure(&mut manager, &["menu_plugin", "menu_plugin"]).unwrap();
    assert_eq!(manager.listed_plugins.len(), 2);
    let (_stream, daemon) = UnixStream::pair().unwrap();
    let mut query = String::new();
    let mut ctx = CommandContext::new(&mut query);
    let args = vec!["--".to_string(), "a".to_string()];
    manager.run_command("menu", args, None, PluginClient::new(daemon), &mut ctx);
    assert!(manager.is_modal());

    let Err(ConfigError::BadEntryError { message: Some(message), .. }) =
        configure(&mut manager, &["no_such_plugin", "menu_plugin"])
    else {
        panic!("expected an error about the unknown plugin");
    };
    assert!(message.contains("\"no_such_plugin\""), "{message}");
    assert!(manager.is_modal());
    assert_eq!(manager.listed_plugins.len(), 2);
    assert_eq!(manager.listed_names(), ["menu_plugin", "menu_plugin"]);
    configure(&mut manager, &["menu_plugin"]).unwrap();
    assert!(manager.is_modal());
    assert_eq!(manager.listed_plugins.len(), 1);
}

#[cfg(feature = "menu_plugin")]
#[test]
fn the_known_plugins_start_with_a_wrong_list() {
    let mut builder = ConfigBuilder::default();
    builder.set("plugins", vec!["no_such_plugin".to_string(), "menu_plugin".to_string()]);
    let mut manager = PluginManager::new();
    assert!(manager.configure(builder.clone()).is_err());
    assert_eq!(manager.listed_names(), ["menu_plugin"]);
    let (reply, _) = reply_and_wants_window(&mut manager, "menu", &["--help"]);
    let PluginReply::Output(output) = reply else {
        panic!("expected an output");
    };
    assert_eq!(output.exit_code, 0);
    let saved_again = builder;
    assert!(manager.configure(saved_again).is_err());
    assert_eq!(manager.listed_plugins.len(), 1);
}
