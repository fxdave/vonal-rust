//! `vonalc menu`: asks the user, and sends back the answer. An open menu owns
//! the window: the other plugins don't run, and the query filters its rows.

use std::time::{Duration, Instant};

use egui::{Event, Ui};

use super::{CommandContext, Plugin, PluginClient, PluginContext};
use crate::{
    common::{Completion, PluginOutput},
    config::{ConfigBuilder, ConfigError},
    theme::list::ListState,
};
use active_menu::ActiveMenu;
use output::Reply;
use request::Invocation;
use view::Action;

mod active_menu;
mod data_stream;
mod files;
mod options;
mod output;
mod page;
mod request;
mod view;

const DEFAULT_LIST_LENGTH: usize = 10;
const CLIENT_CHECK_INTERVAL: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Menu {
    active: Option<ActiveMenu>,
    config_list_length: usize,
}

impl Menu {
    pub fn new() -> Self {
        Self {
            config_list_length: DEFAULT_LIST_LENGTH,
            ..Default::default()
        }
    }

    fn reply(&mut self, reply: Reply) {
        if let Some(menu) = self.active.take() {
            menu.client.reply(output::output(&menu.request, reply));
        }
    }

    fn reply_and_hide_window(&mut self, ctx: &mut PluginContext<'_>, reply: Reply) {
        self.reply(reply);
        ctx.query.clear();
        ctx.gl_window.set_visible(false);
    }

    fn close_without_reply(&mut self, ctx: &mut PluginContext<'_>) {
        if let Some(menu) = self.active.take() {
            menu.client.close_without_reply();
        }
        ctx.query.clear();
        ctx.gl_window.set_visible(false);
    }
}

impl Plugin for Menu {
    fn command_name(&self) -> Option<&str> {
        Some("menu")
    }

    fn run_command(&mut self, args: Vec<String>, _stdin: Option<String>, client: PluginClient, ctx: &mut CommandContext<'_>) {
        match request::parse(&args, std::mem::take(&mut ctx.caller)) {
            Ok(Invocation::Menu(request)) => {
                self.reply(Reply::Cancelled);
                ctx.query.clear();
                self.active = Some(ActiveMenu::new(request, client));
                ctx.show_window();
            }
            Ok(Invocation::Help) => client.reply(PluginOutput::stdout(options::usage())),
            Err(error) => client.reply(PluginOutput::error(format!("vonalc menu: {error}"))),
        }
    }

    fn complete_last_argument(&mut self, args: &[String], cwd: Option<&str>) -> Vec<Completion> {
        options::complete_last_argument(args, cwd)
    }

    fn is_modal(&self) -> bool {
        self.active.is_some()
    }

    fn window_hidden(&mut self, ctx: &mut CommandContext<'_>) {
        if self.is_modal() {
            self.reply(Reply::Cancelled);
            ctx.query.clear();
        }
    }

    fn configure(&mut self, mut builder: ConfigBuilder) -> Result<ConfigBuilder, ConfigError> {
        builder.group("menu_plugin", |builder| {
            self.config_list_length = builder.get_or_create("list_length", DEFAULT_LIST_LENGTH)?;
            Ok(())
        })?;
        Ok(builder)
    }

    fn before_search(&mut self, ctx: &mut PluginContext<'_>) {
        let now = Instant::now();
        let Some(menu) = self.active.as_mut() else {
            return;
        };
        if menu.client.is_gone() {
            return self.close_without_reply(ctx);
        }
        if menu.deadline.is_some_and(|deadline| now >= deadline) {
            return self.reply_and_hide_window(ctx, Reply::Cancelled);
        }
        if let Ok(mut waker) = menu.stream.waker.lock() {
            waker.get_or_insert_with(|| ctx.egui_ctx.clone());
        }
        if std::mem::take(&mut menu.is_first_frame) {
            prepare_first_frame(menu, ctx);
        }
        handle_query_change(menu, ctx, now);

        let until_data_update = menu.update_data(ctx.query, now);
        let until_deadline = menu.deadline.map(|deadline| deadline - now);
        let next_frame = until_data_update.into_iter().chain(until_deadline).fold(CLIENT_CHECK_INTERVAL, Duration::min);
        ctx.egui_ctx.request_repaint_after(next_frame);

        prepare_search_bar(menu, ctx);
        if !menu.buttons_pressed_by_key(ctx.egui_ctx).is_empty() {
            let is_typed_text = |event: &Event| matches!(event, Event::Text(_));
            ctx.egui_ctx.input_mut(|input| input.events.retain(|event| !is_typed_text(event)));
        }
    }

    fn search(&mut self, ui: &mut Ui, ctx: &mut PluginContext<'_>) {
        let Some(menu) = self.active.as_mut() else {
            return;
        };
        let picked = match view::show(ui, menu, ctx.query, self.config_list_length.max(1)) {
            None => None,
            Some(Action::Toggle(value)) => {
                menu.toggle(value);
                None
            }
            Some(Action::PickChecked) => Some(menu.checked_values.clone()),
            Some(Action::Pick(value)) => Some(vec![value]),
        };
        match picked.map(|picked| menu.answer(picked)) {
            None => {}
            Some(Ok(reply)) => self.reply_and_hide_window(ctx, reply),
            Some(Err(error)) => menu.answer_error = Some(error),
        }
        ctx.break_flow();
    }
}

fn prepare_first_frame(menu: &mut ActiveMenu, ctx: &mut PluginContext<'_>) {
    if menu.request.accepts_typed_text && !menu.request.password {
        *ctx.query = menu.request.defaults.first().cloned().unwrap_or_default();
        ctx.move_cursor_to_end();
    }
    menu.previous_query = ctx.query.clone();
    ListState::reset(ctx.egui_ctx, 0);
}

fn handle_query_change(menu: &mut ActiveMenu, ctx: &mut PluginContext<'_>, now: Instant) {
    if menu.has_text_fields() {
        ctx.query.clear();
    }
    if *ctx.query == menu.previous_query {
        return;
    }
    menu.previous_query = ctx.query.clone();
    menu.answer_error = None;
    if menu.request.runs_command_for_each_query() {
        menu.schedule_command_rerun(now);
    } else {
        ListState::reset(ctx.egui_ctx, 0);
        menu.should_restore_focus = false;
    }
}

fn prepare_search_bar(menu: &ActiveMenu, ctx: &mut PluginContext<'_>) {
    let placeholder = match menu.request.prompt.as_str() {
        "" if menu.request.password => Some("Password"),
        "" if menu.request.accepts_typed_text && !menu.has_rows() => Some("Type something"),
        "" => None,
        prompt => Some(prompt),
    };
    if let Some(placeholder) = placeholder {
        ctx.set_placeholder(placeholder.to_string());
    }
    if menu.request.password {
        ctx.mask_query();
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::{
        active_menu::tests::{add_data_and_render, row_values},
        *,
    };
    use crate::common::{Caller, Env};

    #[test]
    fn the_data_command_runs_where_vonalc_does() {
        let (stream, daemon) = UnixStream::pair().unwrap();
        let (mut query, mut plugin) = (String::new(), Menu::new());
        let mut ctx = CommandContext::new(&mut query);
        ctx.caller = Caller {
            cwd: Some("/".into()),
            env: Env(vec![("VONAL_TEST_CALLER".into(), "hi".into())]),
        };
        let args = ["--data", "echo \"$VONAL_TEST_CALLER $(pwd)\""].map(String::from).to_vec();
        plugin.run_command(args, None, PluginClient::new(daemon), &mut ctx);
        let menu = plugin.active.as_mut().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while menu.data.loading && Instant::now() < deadline {
            let events = menu.stream.take_events();
            add_data_and_render(menu, events);
        }
        assert_eq!(row_values(menu), ["hi /"]);
        drop(stream);
    }
}
