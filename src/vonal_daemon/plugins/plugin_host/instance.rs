use std::{
    fs,
    path::Path,
    time::{Duration, Instant as Time},
};

use wasmtime::{component::Component, Store, Trap};

use super::{
    bindings::exports::vonal::plugin::{command, completion, plugin},
    capabilities::Capabilities,
    engine,
    host::HostState,
    output::GuestOutput,
};

const LOAD_LIMIT: Duration = Duration::from_secs(10);
const PLUGIN_INTERFACE: &str = "vonal:plugin/plugin@0.1.0";
const SHOWN_STDERR_LINES: usize = 3;

pub struct Instance {
    pub store: Store<HostState>,
    pub plugin: plugin::Guest,
    pub command: Option<command::Guest>,
    pub completion: Option<completion::Guest>,
    stderr: GuestOutput,
}

impl Instance {
    pub fn load(name: &str, path: &Path, data_dir: &Path, capabilities: &Capabilities) -> Result<Self, String> {
        let runtime = engine::runtime()?;
        let bytes = fs::read(path).map_err(|error| format!("couldn't read {}: {error}", path.display()))?;
        let started = Time::now();
        let component = Component::new(&runtime.engine, &bytes).map_err(|error| {
            format!("{} isn't a WebAssembly component: {error:#}", path.display())
        })?;
        eprintln!("Plugin {}: compiled in {:.2?}", name, started.elapsed());

        let linker = runtime
            .linker_for(&component)
            .map_err(|error| format!("it can't be linked: {error:#}"))?;
        let pre = linker
            .instantiate_pre(&component)
            .map_err(|error| format!("it can't be linked: {error:#}"))?;
        let plugin_indices = plugin::GuestIndices::new(&pre).map_err(|_| {
            format!(
                "it doesn't export {PLUGIN_INTERFACE}. Is it built for a world of vonal's wit/vonal.wit?"
            )
        })?;
        let command_indices = command::GuestIndices::new(&pre).ok();
        let completion_indices = completion::GuestIndices::new(&pre).ok();

        let stdout = GuestOutput::new(name, false);
        let stderr = GuestOutput::new(name, true);
        let wasi = capabilities.create_sandbox(
            name,
            data_dir,
            stdout,
            stderr.clone(),
        )?;
        let mut store = Store::new(
            &runtime.engine,
            HostState::new(name, capabilities.clone(), wasi),
        );
        store.limiter(|state| &mut state.limits);
        let failed = |error: wasmtime::Error| describe_error(&error, LOAD_LIMIT, &stderr);
        let instance = {
            let _watch = runtime.watch(LOAD_LIMIT);
            store.set_epoch_deadline(1);
            pre.instantiate(&mut store).map_err(failed)?
        };
        let plugin = plugin_indices.load(&mut store, &instance).map_err(failed)?;
        let command = command_indices
            .map(|indices| indices.load(&mut store, &instance))
            .transpose()
            .map_err(failed)?;
        let completion = completion_indices
            .map(|indices| indices.load(&mut store, &instance))
            .transpose()
            .map_err(failed)?;
        Ok(Self {
            store,
            plugin,
            command,
            completion,
            stderr,
        })
    }

    pub fn call<R>(
        &mut self,
        name: &str,
        limit: Duration,
        call: impl FnOnce(&mut Instance) -> wasmtime::Result<R>,
    ) -> Result<R, String> {
        let runtime = engine::runtime()?;
        self.stderr.forget_last_lines();
        let result = {
            let _watch = runtime.watch(limit);
            // relative to the epoch now, when no other call can move it
            self.store.set_epoch_deadline(1);
            call(self)
        };
        result.map_err(|error| {
            eprintln!("Plugin {name} failed: {error:?}");
            describe_error(&error, limit, &self.stderr)
        })
    }
}

/// The end of stderr may tell more, like the message of a Rust panic
fn describe_error(error: &wasmtime::Error, limit: Duration, stderr: &GuestOutput) -> String {
    if let Some(Trap::Interrupt) = error.downcast_ref::<Trap>() {
        return format!(
            "it took longer than {} ms, so it was stopped",
            limit.as_millis()
        );
    }
    let mut message = error.root_cause().to_string();
    let printed = stderr.last_lines();
    if !printed.is_empty() {
        let start = printed.len().saturating_sub(SHOWN_STDERR_LINES);
        message = format!("{message}\n{}", printed[start..].join("\n"));
    }
    message
}
