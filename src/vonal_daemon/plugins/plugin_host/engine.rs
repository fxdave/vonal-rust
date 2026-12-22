//! The WebAssembly runtime, one for all plugins, and the watchdog which
//! stops a plugin's call when it takes too long.

use std::{
    sync::{Arc, Condvar, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use wasmtime::{
    component::{Component, HasSelf, Linker},
    Config, Engine,
};

use super::{bindings::VonalCompletingPlugin, host::HostState};

pub struct Runtime {
    pub engine: Engine,
    linker: Linker<HostState>,
    watchdog: Arc<Watchdog>,
    /// One call at a time: the watchdog has one deadline, and moving the
    /// epoch would stop every running call. vonal calls plugins from its
    /// event loop only, this makes sure.
    calls: Mutex<()>,
}

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

/// The runtime, made when the first plugin is loaded
pub fn runtime() -> Result<&'static Runtime, String> {
    RUNTIME
        .get_or_init(|| Runtime::new().map_err(|error| format!("{error:#}")))
        .as_ref()
        .map_err(Clone::clone)
}

impl Runtime {
    fn new() -> wasmtime::Result<Self> {
        let mut config = Config::new();
        // a call is stopped when the watchdog moves the epoch
        config.epoch_interruption(true);
        let engine = Engine::new(&config)?;

        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
        VonalCompletingPlugin::add_to_linker::<_, HasSelf<HostState>>(&mut linker, |state| state)?;

        let watchdog = Arc::new(Watchdog::default());
        let thread_watchdog = watchdog.clone();
        let thread_engine = engine.clone();
        thread::Builder::new()
            .name("plugin watchdog".into())
            .spawn(move || thread_watchdog.run(&thread_engine))?;

        Ok(Self {
            engine,
            linker,
            watchdog,
            calls: Mutex::new(()),
        })
    }

    /// The linker for a component. What vonal doesn't offer, e.g.
    /// `wasi:http` which a JavaScript runtime may import, only fails when
    /// it's called.
    pub fn linker(&self, component: &Component) -> wasmtime::Result<Linker<HostState>> {
        let mut linker = self.linker.clone();
        linker.define_unknown_imports_as_traps(component)?;
        Ok(linker)
    }

    /// Stops the calls into WebAssembly after `limit`, until the guard is
    /// dropped. The store has to have an epoch deadline of 1.
    pub fn watch(&self, limit: Duration) -> WatchGuard<'_> {
        let call = self.calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.watchdog.set(Some(Instant::now() + limit));
        WatchGuard {
            watchdog: &self.watchdog,
            _call: call,
        }
    }
}

/// Sleeps until the running call's deadline, then moves the epoch, which
/// makes the call trap. It doesn't wake up while nothing runs.
#[derive(Default)]
struct Watchdog {
    deadline: Mutex<Option<Instant>>,
    changed: Condvar,
}

impl Watchdog {
    fn set(&self, deadline: Option<Instant>) {
        if let Ok(mut current) = self.deadline.lock() {
            *current = deadline;
            self.changed.notify_one();
        }
    }

    fn run(&self, engine: &Engine) {
        let Ok(mut deadline) = self.deadline.lock() else {
            return;
        };
        loop {
            let guard = match *deadline {
                None => self.changed.wait(deadline).ok(),
                Some(at) => {
                    let now = Instant::now();
                    if now >= at {
                        engine.increment_epoch();
                        *deadline = None;
                        continue;
                    }
                    self.changed
                        .wait_timeout(deadline, at - now)
                        .ok()
                        .map(|(guard, _)| guard)
                }
            };
            match guard {
                Some(guard) => deadline = guard,
                // a call panicked while it held the lock: vonal is going down
                None => return,
            }
        }
    }
}

pub struct WatchGuard<'a> {
    watchdog: &'a Watchdog,
    _call: std::sync::MutexGuard<'a, ()>,
}

impl Drop for WatchGuard<'_> {
    fn drop(&mut self) {
        self.watchdog.set(None);
    }
}
