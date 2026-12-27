//! Whether the loaded preset has changes that are not saved.
//!
//! The pedal does not say. Its preset info has a flag that other pedals are
//! thought to use for this, but on a real XL (firmware 3.80) it stayed false
//! through every edit. So this follows what the pedal announces instead, and then
//! looks whether anything is really different.

use hx_proto::msgpack::{Key, Value};
use hx_proto::{Preset, rpc};

use crate::pedal::{assignments_of, footswitches_of};

/// Announcements by a real XL, recorded while it was used.
const LOADING: i64 = 8;
const LOADED: i64 = 4;
const SAVED: i64 = 5;
const SNAPSHOT_CHANGING: i64 = 42;
const SNAPSHOT_CHANGED: i64 = 46;
const KNOB: i64 = 30;
/// A block switched on or off, or given another model.
const BLOCK: i64 = 49;

/// Keeps track of unsaved changes.
#[derive(Default)]
pub struct Edits {
    edited: bool,
    /// Between the start and end of loading a preset or changing snapshot,
    /// blocks change without anyone editing them.
    switching: bool,
    /// Something announced since the last look accounts for a difference.
    explained: bool,
    last: Option<Heard>,
    /// The app changed something itself, so there is nothing to doubt.
    by_app: bool,
    /// The preset when it had no unsaved changes, as it was playing. Only if nothing else can have
    /// changed just then.
    clean: Option<Heard>,
    stored: Stored,
    /// It was found to be like one of these two, but only once so far.
    doubted: bool,
}

/// The stored copy of what is playing. It is only read if there is a reason.
#[derive(Default)]
enum Stored {
    #[default]
    Unread,
    Read(Option<Heard>),
}

/// What a preset has, and the snapshot it plays. The pedal may only take a change into the list of
/// snapshots when it leaves one, so two presets are the same only if both are.
type Heard = (Value, usize);

fn heard(preset: &Preset) -> Heard {
    (contents(preset), active_snapshot(preset))
}

impl Edits {
    /// Whether there are unsaved changes.
    pub fn edited(&self) -> bool {
        self.edited
    }

    /// Whether this is known to be something else than what is saved.
    pub fn is_unsaved(&self, preset: &Preset) -> bool {
        self.clean.as_ref().is_some_and(|c| *c != heard(preset))
    }

    /// Start on a preset that is already loaded, given its stored copy.
    pub fn start(&mut self, loaded: &Preset, stored: Option<&Preset>) {
        let edited = stored.is_none_or(|stored| differs(loaded, stored));
        let now = heard(loaded);
        *self = Self {
            edited,
            clean: (!edited).then(|| now.clone()),
            last: Some(now),
            stored: Stored::Read(stored.map(heard)),
            ..Self::default()
        };
    }

    /// The app had a preset loaded, or the same one again. What the pedal announces from
    /// here until it says that it is done is not an edit.
    pub fn loaded(&mut self) {
        self.forget();
        self.switching = true;
        self.explained = true;
    }

    /// The app saved the preset.
    pub fn saved(&mut self) {
        self.forget();
        self.explained = true;
    }

    /// The app changed something.
    pub fn made(&mut self) {
        self.edited = true;
        self.by_app = true;
    }

    /// There is nothing unsaved, and what it was compared with is out of date.
    fn forget(&mut self) {
        self.edited = false;
        self.by_app = false;
        self.clean = None;
        self.stored = Stored::Unread;
        self.doubted = false;
    }

    /// Take in one of the pedal's announcements.
    pub fn hear(&mut self, event: i64) {
        match event {
            LOADING => {
                self.forget();
                self.switching = true;
            }
            SNAPSHOT_CHANGING => self.switching = true,
            LOADED | SNAPSHOT_CHANGED => {
                self.switching = false;
                self.explained = true;
            }
            SAVED => {
                self.forget();
                self.explained = true;
            }
            KNOB | BLOCK if !self.switching => {
                self.edited = true;
                self.doubted = false;
            }
            _ => {}
        }
    }

    /// The preset as it is now. Catches edits that were announced in a way
    /// nobody has recorded yet. True if it was edited since the last look.
    pub fn look(&mut self, loaded: &Preset, another_preset: bool) -> bool {
        let now = heard(loaded);
        let mut changed = false;
        if another_preset {
            // Its announcement may still be on the way.
            self.forget();
        } else if !self.explained && !self.switching {
            changed = self.last.as_ref().is_some_and(|last| last.0 != now.0);
            self.edited |= changed;
        }
        // Somebody may have turned a knob in the same moment, and its announcement is on the way.
        let is_certain = !self.explained && !self.switching && !another_preset;
        self.explained = false;
        if !self.edited {
            self.clean = is_certain.then(|| now.clone());
        }
        self.last = Some(now);
        changed
    }

    /// Whether to look into the stored copy: the pedal announced an edit, but that may be wrong.
    pub fn wants_stored(&self) -> bool {
        self.edited
            && !self.by_app
            && matches!(self.stored, Stored::Unread)
            && self.last != self.clean
    }

    /// The stored copy, if there is one that can be read.
    pub fn take_stored(&mut self, stored: Option<&Preset>) {
        self.stored = Stored::Read(stored.map(heard));
    }

    /// Take back what the pedal announced, if nothing is different: a knob may have been turned back, or it
    /// spoke of a block while it was still loading. True if that needs another look, as the pedal
    /// can describe the old value for a moment after a change.
    pub fn doubt(&mut self) -> bool {
        if !self.edited || self.by_app || self.switching {
            return false;
        }
        let is_like = |other: &Option<Heard>| other.is_some() && *other == self.last;
        let is_stored = matches!(&self.stored, Stored::Read(stored) if is_like(stored));
        if !is_like(&self.clean) && !is_stored {
            self.doubted = false;
            return false;
        }
        if self.doubted {
            self.edited = false;
            self.clean.clone_from(&self.last);
        }
        self.doubted = !self.doubted;
        self.doubted
    }
}

/// Whether two presets sound the same and play the same snapshot.
pub fn is_same(one: &Preset, other: &Preset) -> bool {
    heard(one) == heard(other)
}

/// A preset without the parts that change just by using it: which block is
/// highlighted, and which snapshot is chosen.
fn contents(preset: &Preset) -> Value {
    const HIGHLIGHTED: Key = Key::Int(6);
    const SNAPSHOTS: Key = Key::Int(10);
    const CHOSEN: Key = Key::Int(6);
    let without = |value: &Value, key: Key| match value {
        Value::Map(entries) => {
            Value::Map(entries.iter().filter(|(k, _)| *k != key).cloned().collect())
        }
        other => other.clone(),
    };
    match without(&preset.tone, HIGHLIGHTED) {
        Value::Map(entries) => Value::Map(
            entries
                .into_iter()
                .map(|(key, value)| {
                    let value = if key == SNAPSHOTS {
                        without(&value, CHOSEN)
                    } else {
                        value
                    };
                    (key, value)
                })
                .collect(),
        ),
        other => other,
    }
}

/// Whether an announcement means another preset is taking over.
pub fn is_load(event: i64) -> bool {
    matches!(event, LOADING | LOADED)
}

/// Which snapshot a preset has chosen.
pub fn active_snapshot(preset: &Preset) -> usize {
    const SECTION: i64 = 10;
    const ACTIVE: i64 = 6;
    preset
        .tone
        .get(SECTION)
        .and_then(|section| section.get(ACTIVE))
        .and_then(Value::as_i64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
}

/// Which slots a snapshot switches on when it is played after the one that the preset has chosen. `None` if that
/// is the same one, or if it holds nothing yet.
///
/// A real XL was seen to leave everything as it is when a snapshot plays for the first time. That such a one is
/// marked as holding nothing is only known from sample presets. In those, its blocks all look on.
pub fn recalled(preset: &Preset, snapshot: usize) -> Option<Vec<Option<bool>>> {
    let details = preset.snapshot_details().into_iter().nth(snapshot)?;
    (details.valid && snapshot != active_snapshot(preset)).then_some(details.enabled)
}

/// Whether a loaded preset sounds different from its stored copy.
///
/// Only what is heard, what is assigned and the names of snapshots are compared, because
/// the pedal rewrites the rest of a preset that was saved by older firmware. Knobs that a
/// snapshot moves count as edits here: better one warning too many than lost work.
pub fn differs(loaded: &Preset, stored: &Preset) -> bool {
    let recalled = recalled(stored, active_snapshot(loaded));
    loaded.tempo() != stored.tempo()
        || assignments_of(loaded) != assignments_of(stored)
        || footswitches_of(loaded) != footswitches_of(stored)
        || loaded.snapshots() != stored.snapshots()
        || loaded.slots.len() != stored.slots.len()
        || loaded
            .slots
            .iter()
            .zip(&stored.slots)
            .enumerate()
            .any(|(index, (now, then))| {
                let on = recalled
                    .as_ref()
                    .and_then(|s| s.get(index).copied().flatten())
                    .unwrap_or(then.enabled);
                (now.model, now.paired) != (then.model, then.paired)
                    || now.values != then.values
                    || now.paired_values != then.paired_values
                    || (now.model.is_some() && now.enabled != on)
            })
}

/// Whether an announcement means the preset should be read again: everything
/// except finished requests, a block being highlighted, and a steady tick with
/// nothing in it.
pub fn matters(event: i64, args: &Value) -> bool {
    match event {
        20 | 21 | 39 => false,
        22 => !matches!(args.get(rpc::key::EVENT_ARGS), None | Some(Value::Nil)),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hx_proto::msgmap;

    fn after(events: &[i64]) -> bool {
        let mut edits = Edits::default();
        for &event in events {
            edits.hear(event);
        }
        edits.edited()
    }

    /// A knob that is back where it was is no change, once that was seen twice.
    #[test]
    fn what_makes_no_difference_is_no_edit() {
        let read = || Preset::parse(include_bytes!("../tests/fixtures/full-rig.hxpreset")).unwrap();
        let (preset, mut other) = (read(), read());
        other.set_tempo(77.0);
        let mut edits = Edits::default();
        edits.start(&preset, Some(&preset));
        edits.hear(KNOB);
        edits.look(&other, false);
        assert!(!edits.doubt() && edits.edited(), "it differs");
        edits.look(&preset, false);
        assert!(edits.doubt() && edits.edited(), "it may be out of date");
        edits.look(&preset, false);
        assert!(!edits.doubt() && !edits.edited());

        edits.made();
        edits.look(&preset, false);
        assert!(
            !edits.doubt() && edits.edited(),
            "the app knows what it did"
        );
    }

    /// A knob is turned right after a load. What is read then already has it, and only after that
    /// comes its announcement.
    #[test]
    fn a_change_in_the_moment_of_loading_stays() {
        let read = || Preset::parse(include_bytes!("../tests/fixtures/full-rig.hxpreset")).unwrap();
        let (stored, mut turned) = (read(), read());
        turned.set_tempo(77.0);
        for reason in [LOADED, SAVED, SNAPSHOT_CHANGED] {
            let mut edits = Edits::default();
            edits.start(&stored, Some(&stored));
            edits.hear(reason);
            edits.look(&turned, false);
            edits.hear(KNOB);
            edits.look(&turned, false);
            edits.take_stored(Some(&stored));
            assert!(!edits.doubt() && edits.edited(), "after {reason}");
            edits.look(&turned, false);
            assert!(!edits.doubt() && edits.edited(), "after {reason}");
        }
    }

    /// The orders a real XL sent these in.
    #[test]
    fn the_pedals_announcements_are_understood() {
        assert!(after(&[30, 30, 30]), "a knob");
        assert!(after(&[49, 49, 39]), "a model");
        assert!(
            !after(&[42, 23, 49, 46]),
            "a snapshot that switches a block"
        );
        assert!(after(&[30, 42, 23, 49, 46]), "an edit, then a snapshot");
        assert!(!after(&[30, 5, 6]), "saved");
        assert!(after(&[30, 5, 6, 30]), "saved, then edited again");
        assert!(!after(&[30, 8, 22, 22, 39, 22, 4]), "another preset");
        assert!(after(&[8, 22, 22, 39, 22, 4, 49]), "a block, after loading");
    }

    /// A slot that was just emptied, loaded by the app: nothing said that it began.
    #[test]
    fn what_is_announced_while_the_app_loads_is_no_edit() {
        let mut edits = Edits::default();
        edits.loaded();
        for event in [23, 25, 39, 27, 49, 22, 39, 4] {
            edits.hear(event);
        }
        assert!(!edits.edited());
        edits.hear(49);
        assert!(edits.edited(), "a block, after loading");
    }

    #[test]
    fn only_real_changes_are_read_again() {
        let change = |args| msgmap! { 82 => Value::Int(0), rpc::key::EVENT_ARGS => args };
        let tempo = msgmap! { 118 => Value::Int(16), 119 => Value::F32(90.0) };
        assert!(matters(22, &change(tempo)));
        assert!(!matters(22, &change(Value::Nil)), "the steady tick");
        assert!(!matters(20, &Value::Nil));
        assert!(matters(30, &change(Value::Nil)), "a knob");
        assert!(matters(49, &change(Value::Nil)), "a block switch");
        assert!(matters(42, &Value::Nil), "a snapshot");
        assert!(matters(999, &Value::Nil), "anything never seen before");
    }
}
