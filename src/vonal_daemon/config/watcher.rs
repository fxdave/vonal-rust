extern crate inotify;
use std::{error::Error, io::ErrorKind, thread, time::Duration};

use inotify::{EventMask, Events, Inotify, WatchMask};

use super::get_config_file_path;

const MAX_PAUSE_IN_SAVE: Duration = Duration::from_millis(100);

pub struct Watcher {
    inotify: Inotify,
    buffer: [u8; 4096],
}

#[derive(Debug)]
pub enum ConfigEvent {
    Created,
    Deleted,
    Modified,
    None,
}

impl Watcher {
    pub fn new() -> Result<Self, Box<dyn Error>> {
        let inotify = Inotify::init().expect("Failed to initialize inotify");
        let path = get_config_file_path();
        inotify
            .watches().add(
                path,
                WatchMask::MODIFY | WatchMask::CREATE | WatchMask::DELETE,
            )
            .expect("Failed to add inotify watch");

        Ok(Self {
            inotify,
            buffer: [0; 4096],
        })
    }

    pub fn get_stream(&mut self) -> impl Iterator<Item = ConfigEvent> + '_ {
        std::iter::repeat(()).map(|_nothing| {
            let first_event = self.wait_for_event();
            self.wait_for_end_of_save(first_event)
        })
    }

    fn wait_for_event(&mut self) -> ConfigEvent {
        let events = self
            .inotify
            .read_events_blocking(&mut self.buffer)
            .expect("Failed to read inotify events");
        last_config_event(events).unwrap_or(ConfigEvent::None)
    }

    /// Editors often empty the file before they write it, so it's only whole
    /// after the last event of a save.
    fn wait_for_end_of_save(&mut self, first_event: ConfigEvent) -> ConfigEvent {
        let mut last_event = first_event;
        loop {
            thread::sleep(MAX_PAUSE_IN_SAVE);
            match self.take_pending_event() {
                Some(event) => last_event = event,
                None => return last_event,
            }
        }
    }

    fn take_pending_event(&mut self) -> Option<ConfigEvent> {
        match self.inotify.read_events(&mut self.buffer) {
            Ok(events) => last_config_event(events),
            Err(error) if error.kind() == ErrorKind::WouldBlock => None,
            Err(error) => panic!("Failed to read inotify events: {error}"),
        }
    }
}

fn last_config_event(events: Events) -> Option<ConfigEvent> {
    let mask = events.last()?.mask;
    Some(if mask.contains(EventMask::CREATE) {
        ConfigEvent::Created
    } else if mask.contains(EventMask::DELETE) {
        ConfigEvent::Deleted
    } else if mask.contains(EventMask::MODIFY) {
        ConfigEvent::Modified
    } else {
        ConfigEvent::None
    })
}
