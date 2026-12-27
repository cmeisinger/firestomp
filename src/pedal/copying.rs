//! Copying what is on the pedal into a backup.

use std::collections::VecDeque;

use super::link::Link;
use super::settings::setting_json;
use crate::backup::{Backup, Kind, Library};
use crate::device::{Result, slot_label};
use crate::xl::{NOT_SETTINGS, SETTINGS};

/// Something to copy, or to read again and compare with its file.
enum Task {
    Copy(usize),
    Check(usize),
    Setting(i64),
    Response(i64, String),
    Favorite(i64, String),
}

/// A backup on its way. The presets can change meanwhile, so once every slot is
/// copied, every slot is read again and compared with its file.
pub(super) struct Copying {
    backup: Backup,
    /// Everything, not just presets.
    full: bool,
    /// Nobody asked for it, so it gives way to anything else and is not talked about.
    pub(super) automatic: bool,
    names: Vec<String>,
    /// Impulse responses and favorite blocks.
    lists: [Vec<(i64, String)>; 2],
    tasks: VecDeque<Task>,
    /// How many there were. None until the pedal was asked what it has.
    total: usize,
}

impl Copying {
    pub(super) fn new(backup: Backup, kind: Kind) -> Self {
        Self {
            backup,
            full: matches!(kind, Kind::Full | Kind::Automatic),
            automatic: kind == Kind::Automatic,
            names: vec![],
            lists: [vec![], vec![]],
            tasks: VecDeque::new(),
            total: 0,
        }
    }

    /// Whether nothing is left to copy or check.
    pub(super) fn is_done(&self) -> bool {
        self.tasks.is_empty()
    }

    pub(super) fn percent(&self) -> usize {
        (self.total - self.tasks.len()) * 100 / self.total.max(1)
    }

    /// Complete the backup. Gives when it was made, or `None` for an automatic one that has
    /// nothing new.
    pub(super) fn finish(self, library: &Library) -> Result<Option<i64>> {
        if self.automatic {
            library.finish_if_new(self.backup)
        } else {
            self.backup.finish().map(Some)
        }
    }

    /// Do one piece. The outer error is the pedal's, the inner one is for people.
    pub(super) fn next(&mut self, link: &mut Link) -> hx_usb::Result<Result<()>> {
        if self.total == 0 {
            // Someone may have saved under a new name since these were read.
            self.names = link.preset_names()?;
            if self.names.is_empty() {
                return Ok(Err("The pedal listed no presets.".into()));
            }
            let slots = 0..self.names.len();
            self.tasks.extend(slots.clone().map(Task::Copy));
            self.tasks.extend(slots.map(Task::Check));
            if self.full {
                self.lists = [link.responses()?, link.favorites()?];
                let [responses, favorites] = self.lists.clone();
                let settings = SETTINGS.filter(|id| !NOT_SETTINGS.contains(id));
                self.tasks.extend(settings.map(Task::Setting));
                let responses = responses
                    .into_iter()
                    .map(|(n, name)| Task::Response(n, name));
                self.tasks.extend(responses);
                let favorites = favorites
                    .into_iter()
                    .map(|(n, name)| Task::Favorite(n, name));
                self.tasks.extend(favorites);
            }
            self.total = self.tasks.len();
        }
        let Some(task) = self.tasks.pop_front() else {
            return Ok(Ok(()));
        };
        let outcome = self.copy(link, task)?;
        if outcome.is_ok() && self.tasks.is_empty() {
            let same = link.preset_names()? == self.names
                && (!self.full || [link.responses()?, link.favorites()?] == self.lists);
            if !same {
                return Ok(Err(
                    "Something was renamed during the backup. Try again.".into()
                ));
            }
        }
        Ok(outcome)
    }

    /// Copy one thing, or compare it with its copy.
    fn copy(&mut self, link: &mut Link, task: Task) -> hx_usb::Result<Result<()>> {
        Ok(match task {
            Task::Copy(index) => {
                let bytes = link.stored_bytes(index)?;
                self.backup.add(index, &self.names[index], bytes.as_deref())
            }
            Task::Check(index) => {
                let bytes = link.stored_bytes(index)?;
                let name = &self.names[index];
                match self.backup.holds(index, name, bytes.as_deref()) {
                    Ok(true) => Ok(()),
                    Ok(false) => Err(format!(
                        "{} changed while it was being copied. Try again.",
                        slot_label(index)
                    )),
                    Err(problem) => Err(problem),
                }
            }
            Task::Setting(id) => match link.setting(id)?.map(|value| setting_json(&value)) {
                Some(Some(value)) => {
                    self.backup.add_setting(id, value);
                    Ok(())
                }
                Some(None) => Err(format!("Setting {id} is of a kind the app does not know.")),
                None => Ok(()),
            },
            Task::Response(slot, name) => {
                let samples = link.response(slot)?;
                self.backup.add_response(slot, &name, &samples)
            }
            Task::Favorite(index, name) => {
                let block = link.favorite(index)?;
                self.backup.add_favorite(index, &name, &block)
            }
        })
    }
}
