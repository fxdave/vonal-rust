extern crate inotify;
use std::{error::Error, thread, time::Duration};

use inotify::{EventMask, Inotify, WatchMask};

use super::get_config_file_path;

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
            let mut last = self.read(true);
            // a save is often more than one event, e.g. the file is emptied,
            // then written: only the last one is reported, when the file is
            // whole again
            loop {
                thread::sleep(SETTLE_TIME);
                match self.read(false) {
                    Some(event) => last = Some(event),
                    None => break,
                }
            }
            last.unwrap_or(ConfigEvent::None)
        })
    }

    /// The last event that is waiting, or the next one when `block`
    fn read(&mut self, block: bool) -> Option<ConfigEvent> {
        let events = match block {
            true => self
                .inotify
                .read_events_blocking(&mut self.buffer)
                .expect("Failed to read inotify events"),
            false => match self.inotify.read_events(&mut self.buffer) {
                Ok(events) => events,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return None,
                Err(error) => panic!("Failed to read inotify events: {error}"),
            },
        };
        events
            .map(|event| {
                if event.mask.contains(EventMask::CREATE) {
                    ConfigEvent::Created
                } else if event.mask.contains(EventMask::DELETE) {
                    ConfigEvent::Deleted
                } else if event.mask.contains(EventMask::MODIFY) {
                    ConfigEvent::Modified
                } else {
                    ConfigEvent::None
                }
            })
            .last()
    }
}

/// How long a save may take
const SETTLE_TIME: Duration = Duration::from_millis(100);
