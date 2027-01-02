//! Keeping a copy of the pedal's impulse responses up to date, without being told to
//! each time. Nobody waits for it, and it gives way to anything else.

use std::collections::VecDeque;

use super::Pedal;
use super::link::Link;
use crate::device::Result;
use crate::log;

/// The impulse responses, on their way into a copy.
pub(super) struct Keeping {
    listed: Vec<(i64, String)>,
    waiting: VecDeque<(i64, String)>,
    read: Vec<(i64, String, Vec<f32>)>,
}

impl Pedal {
    /// The copy may be out of date from now on, and so is one being made.
    pub(super) fn responses_changed(&mut self) {
        self.responses_kept = false;
        self.keeping = None;
    }

    /// Begin to look at them, unless nothing can have changed since the last copy. Only
    /// one program at a time can use the pedal, so others can only have changed
    /// something before it was connected.
    pub(super) fn start_keeping(&mut self) -> Result<()> {
        if self.responses_kept || self.keeping.is_some() || self.link.is_none() {
            return Ok(());
        }
        let listed = self.ask(Link::responses)?;
        self.keeping = Some(Keeping {
            waiting: listed.iter().cloned().collect(),
            listed,
            read: vec![],
        });
        Ok(())
    }

    /// Read one of them, or store what was read. True if it got further. It waits while it should be calm.
    pub(super) fn keep_next(&mut self, link: &mut Link) -> hx_usb::Result<bool> {
        if self.calm.is_on() {
            return Ok(false);
        }
        let Some(mut keeping) = self.keeping.take() else {
            return Ok(false);
        };
        if let Some((slot, name)) = keeping.waiting.pop_front() {
            match link.response(slot) {
                Ok(samples) => {
                    keeping.read.push((slot, name, samples));
                    self.keeping = Some(keeping);
                }
                Err(error) if error.loses_session() => return Err(error),
                // It is tried again the next time somebody asks.
                Err(error) => {
                    log::error(format_args!("The IR {name} could not be copied: {error}"));
                }
            }
            return Ok(true);
        }
        if link.responses()? != keeping.listed {
            return Ok(true);
        }
        match self
            .library
            .keep_responses(&self.state.device, &keeping.read)
        {
            Ok(is_new) => {
                self.responses_kept = true;
                self.backups().version += u64::from(is_new);
            }
            Err(problem) => log::error(format_args!("The IRs could not be copied: {problem}")),
        }
        Ok(true)
    }
}
