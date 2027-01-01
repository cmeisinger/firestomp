//! The presets as the newest backup has them, to look through while the pedal is away.

use std::path::Path;

use hx_proto::Preset;
use serde::Serialize;

use super::assigning::{footswitches_of, in_words};
use super::layout::{blocks_of, fork_of};
use super::values::Knob;
use crate::assignments::{Assignment, Footswitch};
use crate::backup::{Contents, Entry, stored_in};
use crate::device::{Block, Fork, PresetEntry, is_unnamed, slot_label};
use crate::edits::{active_snapshot, recalled};
use crate::fingerprint::fingerprint;
use crate::models::Models;
use crate::xl::{FOOTSWITCHES, PRESETS, SNAPSHOTS};

/// All of a pedal's presets, for the app to look through and to try things with by itself.
#[derive(Serialize)]
pub struct Known {
    /// When they were backed up, in seconds since 1970.
    taken: i64,
    presets: Vec<PresetEntry>,
    stored: Vec<Whole>,
    /// One for each slot, of what the backup has for it. `None` where that is not known.
    fingerprints: Vec<Option<String>>,
}

impl Known {
    /// Whether every one of them could be read.
    pub fn is_whole(&self) -> bool {
        self.stored.iter().all(|preset| !preset.is_damaged)
    }
}

/// A preset with all of its snapshots, in the words of `State`.
#[derive(Serialize)]
pub(super) struct Whole {
    name: String,
    tempo: f32,
    blocks: Vec<Block>,
    fork: Option<Fork>,
    snapshots: Vec<Snapshot>,
    /// The one that plays when it is loaded.
    snapshot: usize,
    assignments: Vec<Assignment>,
    /// All of them, whether they do anything or not.
    footswitches: Vec<Footswitch>,
    /// There was more in it, but the copy cannot be read.
    is_damaged: bool,
}

#[derive(Serialize)]
struct Snapshot {
    name: String,
    /// Whether each block is on, in block order.
    enabled: Vec<bool>,
}

/// Describe the presets of the backup in this `folder`.
pub fn known(folder: &Path, contents: &Contents, models: &Models) -> Known {
    let mut stored: Vec<Whole> = (0..PRESETS).map(|_| empty("New Preset", false)).collect();
    let mut fingerprints = vec![None; PRESETS];
    for entry in &contents.presets {
        // Whatever somebody may have written in its list.
        if let Some(place) = stored.get_mut(entry.index) {
            (*place, fingerprints[entry.index]) = read(folder, entry, models);
        }
    }
    let presets = stored.iter().enumerate().map(|(index, preset)| {
        let is_blank = preset.blocks.is_empty() && !preset.is_damaged;
        PresetEntry {
            index,
            label: slot_label(index),
            name: preset.name.clone(),
            unused: is_unnamed(&preset.name) && is_blank,
        }
    });
    Known {
        taken: contents.taken,
        presets: presets.collect(),
        stored,
        fingerprints,
    }
}

/// What a backup has for one slot, and its fingerprint if the file is there.
fn read(folder: &Path, entry: &Entry, models: &Models) -> (Whole, Option<String>) {
    let Ok(bytes) = stored_in(folder, entry) else {
        return (empty(&entry.name, true), None);
    };
    let shown = match bytes.as_deref().map(Preset::parse) {
        None => empty(&entry.name, false),
        Some(Some(preset)) => whole(&entry.name, &preset, models),
        Some(None) => empty(&entry.name, true),
    };
    (shown, Some(fingerprint(&entry.name, bytes.as_deref())))
}

pub(super) fn empty(name: &str, is_damaged: bool) -> Whole {
    let snapshots = (1..=SNAPSHOTS).map(|n| Snapshot {
        name: format!("SNAPSHOT {n}"),
        enabled: vec![],
    });
    Whole {
        name: name.into(),
        tempo: 120.0,
        blocks: vec![],
        fork: None,
        snapshots: snapshots.collect(),
        snapshot: 0,
        assignments: vec![],
        footswitches: (1..=FOOTSWITCHES).map(Footswitch::new).collect(),
        is_damaged,
    }
}

pub(super) fn whole(name: &str, preset: &Preset, models: &Models) -> Whole {
    let blocks = blocks_of(preset, models);
    let snapshots = preset.snapshots().into_iter().enumerate();
    let mut snapshots: Vec<Snapshot> = snapshots
        .map(|(index, name)| {
            let recalled = recalled(preset, index);
            let is_on = |block: &Block| {
                let slot = Knob::new(block.id, 0).slot;
                let switch = recalled.as_ref().and_then(|slots| *slots.get(slot)?);
                switch.unwrap_or(block.enabled)
            };
            Snapshot {
                name,
                enabled: blocks.iter().map(is_on).collect(),
            }
        })
        .collect();
    if snapshots.is_empty() {
        snapshots = empty(name, false).snapshots;
        for snapshot in &mut snapshots {
            snapshot.enabled = blocks.iter().map(|block| block.enabled).collect();
        }
    }
    // The app looks for them by their place.
    let changed = footswitches_of(preset);
    let footswitches = (1..=FOOTSWITCHES).map(|number| {
        let mut changed = changed.iter();
        let found = changed.find(|switch| switch.number == number);
        found.cloned().unwrap_or_else(|| Footswitch::new(number))
    });
    Whole {
        name: name.into(),
        tempo: preset.tempo().unwrap_or(120.0),
        fork: fork_of(preset),
        snapshot: active_snapshot(preset).min(snapshots.len() - 1),
        snapshots,
        assignments: in_words(preset, models),
        footswitches: footswitches.collect(),
        blocks,
        is_damaged: false,
    }
}
