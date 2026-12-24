//! What vonal offers a plugin, besides its UI and settings

use std::time::Duration;

use wasmtime::component::{Resource, ResourceTable};
use wasmtime::{StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use super::{
    bindings::vonal::plugin::{
        client,
        host::{self, ProcessOutput},
        query, types,
    },
    capabilities::Capabilities,
    process::{self, Process},
};
use crate::{common::PluginOutput, config::ConfigBuilder, plugins::PluginClient, utils::clipboard};

const MEMORY_LIMIT: usize = 512 << 20;

/// What a plugin asked for in a call, applied after the call
#[derive(Default)]
pub struct Effects {
    pub query_changed: bool,
    pub break_flow: bool,
    pub placeholder: Option<String>,
    pub mask: bool,
    pub cursor_to_end: bool,
    pub error: Option<String>,
    pub hide_window: bool,
    pub show_window: bool,
}

pub struct HostState {
    wasi: WasiCtx,
    pub table: ResourceTable,
    pub limits: StoreLimits,
    pub name: String,
    capabilities: Capabilities,
    /// For repaints from other threads, known after the first frame
    pub egui: Option<egui::Context>,
    /// Only while the plugin is configured
    pub config: Option<ConfigBuilder>,
    pub query: String,
    pub effects: Effects,
    pub modal: bool,
    pub client: Option<PluginClient>,
    pub image_pixels: usize,
}

impl HostState {
    pub fn new(name: &str, capabilities: Capabilities, wasi: WasiCtx) -> Self {
        Self {
            wasi,
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build(),
            name: name.to_string(),
            capabilities,
            egui: None,
            config: None,
            query: String::new(),
            effects: Effects::default(),
            modal: false,
            client: None,
            image_pixels: 0,
        }
    }
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl types::Host for HostState {}

impl query::Host for HostState {
    fn get(&mut self) -> wasmtime::Result<String> {
        Ok(self.query.clone())
    }

    fn set(&mut self, text: String) -> wasmtime::Result<()> {
        self.query = text;
        self.effects.query_changed = true;
        Ok(())
    }

    fn break_flow(&mut self) -> wasmtime::Result<()> {
        self.effects.break_flow = true;
        Ok(())
    }

    fn set_placeholder(&mut self, text: String) -> wasmtime::Result<()> {
        self.effects.placeholder = Some(text);
        Ok(())
    }

    fn mask(&mut self) -> wasmtime::Result<()> {
        self.effects.mask = true;
        Ok(())
    }

    fn move_cursor_to_end(&mut self) -> wasmtime::Result<()> {
        self.effects.cursor_to_end = true;
        Ok(())
    }

    fn set_error(&mut self, message: String) -> wasmtime::Result<()> {
        self.effects.error = Some(message);
        self.effects.break_flow = true;
        Ok(())
    }
}

impl host::Host for HostState {
    fn copy(&mut self, text: String) -> wasmtime::Result<()> {
        // the copying program would take from the time limit of the call
        std::thread::spawn(move || clipboard::copy_to_clipboard(&text));
        Ok(())
    }

    fn open_url(&mut self, url: String) -> wasmtime::Result<Result<(), String>> {
        // file:// and other schemes could run a program without permission
        let scheme = url.split_once(':').map(|(scheme, _)| scheme.to_ascii_lowercase());
        if !matches!(scheme.as_deref(), Some("http" | "https" | "mailto")) {
            return Ok(Err(format!("only http, https and mailto URLs can be opened: {url}")));
        }
        Ok(process::spawn_detached("xdg-open", &[url])
            .map_err(|error| format!("couldn't run xdg-open: {error}")))
    }

    fn hide_window(&mut self) -> wasmtime::Result<()> {
        self.effects.hide_window = true;
        Ok(())
    }

    fn show_window(&mut self) -> wasmtime::Result<()> {
        self.effects.show_window = true;
        Ok(())
    }

    fn set_modal(&mut self, modal: bool) -> wasmtime::Result<()> {
        self.modal = modal;
        Ok(())
    }

    fn repaint_after(&mut self, milliseconds: u32) -> wasmtime::Result<()> {
        if let Some(egui) = &self.egui {
            egui.request_repaint_after(Duration::from_millis(milliseconds.into()));
        }
        Ok(())
    }

    fn spawn(&mut self, program: String, args: Vec<String>) -> wasmtime::Result<Result<(), String>> {
        if let Err(error) = self.capabilities.check_may_run(&self.name, &program) {
            return Ok(Err(error));
        }
        Ok(process::spawn_detached(&program, &args).map_err(|error| format!("couldn't run {program}: {error}")))
    }

    fn run(
        &mut self,
        program: String,
        args: Vec<String>,
        stdin: Option<String>,
    ) -> wasmtime::Result<Result<Resource<Process>, String>> {
        if let Err(error) = self.capabilities.check_may_run(&self.name, &program) {
            return Ok(Err(error));
        }
        let egui = self.egui.clone();
        let repaint = move || {
            if let Some(egui) = egui {
                egui.request_repaint();
            }
        };
        match Process::start(&program, &args, stdin, repaint) {
            Ok(process) => Ok(Ok(self.table.push(process)?)),
            Err(error) => Ok(Err(format!("couldn't run {program}: {error}"))),
        }
    }
}

impl host::HostProcess for HostState {
    fn poll(&mut self, process: Resource<Process>) -> wasmtime::Result<Option<ProcessOutput>> {
        let finished = self.table.get(&process)?.result_if_finished();
        Ok(finished.map(|finished| ProcessOutput {
            status: finished.status,
            stdout: finished.stdout,
            stderr: finished.stderr,
        }))
    }

    fn kill(&mut self, process: Resource<Process>) -> wasmtime::Result<()> {
        self.table.get(&process)?.kill_if_running();
        Ok(())
    }

    fn drop(&mut self, process: Resource<Process>) -> wasmtime::Result<()> {
        self.table.delete(process)?;
        Ok(())
    }
}

impl client::Host for HostState {
    fn waiting(&mut self) -> wasmtime::Result<bool> {
        Ok(self.client.as_ref().is_some_and(|client| !client.is_gone()))
    }

    fn reply(&mut self, output: client::Output) -> wasmtime::Result<()> {
        if let Some(client) = self.client.take() {
            client.reply(PluginOutput {
                stdout: output.stdout,
                stderr: output.stderr,
                exit_code: output.exit_code,
            });
        }
        Ok(())
    }

    fn ask_for_stdin(&mut self) -> wasmtime::Result<()> {
        if let Some(client) = self.client.take() {
            client.ask_for_stdin();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{host::Host as _, *};

    fn state() -> HostState {
        HostState::new("todo", Capabilities::default(), WasiCtx::builder().build())
    }

    #[test]
    fn only_web_urls_are_opened() {
        let mut state = state();
        let error = state.open_url("file:///etc/passwd".into()).unwrap().unwrap_err();
        assert!(error.contains("only http"), "{error}");
        assert!(state.open_url("javascript:alert(1)".into()).unwrap().is_err());
        assert!(state.open_url("no scheme".into()).unwrap().is_err());
    }

    #[test]
    fn programs_need_the_users_permission() {
        let mut state = state();
        let error = state.spawn("true".into(), vec![]).unwrap().unwrap_err();
        assert!(error.contains("[plugin_host.todo]"), "{error}");
        assert!(state.run("true".into(), vec![], None).unwrap().is_err());
    }
}
