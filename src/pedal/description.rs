//! Presets as a phone describes them, and how the bytes of one are changed until they fit such a description.
//!
//! A phone only knows what it shows. So the rest of a preset has to come from the pedal's own bytes.

use std::collections::BTreeMap;

use hx_proto::Preset;
use hx_proto::msgpack::Value;
use serde::Deserialize;

use super::known::{Whole, empty, whole};
use super::values::{Knob, in_kind, slot_contents, stored_value, values_of};
use crate::assignments::{Controller, Footswitch};
use crate::device::{Fork, snapshot_name};
use crate::edits::active_snapshot;
use crate::models::Models;

const OTHER_BLOCKS: &str =
    "Blocks were added, replaced, moved or removed. That cannot be sent yet.";
const ASSIGNED: &str =
    "What footswitches, pedals, MIDI or snapshots control was changed. That cannot be sent yet.";
const BY_SNAPSHOT: &str = "Knobs that snapshots change cannot be sent.";
const NEVER_PLAYED: &str =
    "A block was switched on or off in a snapshot that never played. That cannot be sent.";
const SOMETHING_ELSE: &str = "Something else was changed that cannot be sent yet.";

/// A preset in the words of `/own-presets`, as far as they say what it is. Names of gear, pictures and written values
/// can differ from one version of the app to the next, and mean nothing here.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Description {
    pub name: String,
    tempo: f32,
    blocks: Vec<Block>,
    fork: Option<Fork>,
    snapshots: Vec<Snapshot>,
    snapshot: usize,
    assignments: Vec<Assignment>,
    footswitches: Vec<Footswitch>,
    is_damaged: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Block {
    id: u32,
    part_of: Option<u32>,
    lane: u8,
    position: u8,
    model: Option<String>,
    params: Vec<Param>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Param {
    id: u32,
    value: f32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Snapshot {
    name: String,
    enabled: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Assignment {
    block: u32,
    param: Option<u32>,
    controller: Controller,
    travel: Option<Travel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Travel {
    min: f32,
    max: f32,
}

impl Description {
    /// Of what is in a slot.
    pub fn of(name: &str, bytes: Option<&[u8]>, models: &Models) -> Self {
        match bytes.map(Preset::parse) {
            None => empty(name, false).into(),
            Some(None) => empty(name, true).into(),
            Some(Some(preset)) => whole(name, &preset, models).into(),
        }
    }

    /// Whether it has no blocks. A damaged one may have had some.
    pub fn is_blank(&self) -> bool {
        self.blocks.is_empty() && !self.is_damaged
    }

    pub fn is_damaged(&self) -> bool {
        self.is_damaged
    }

    /// Whether both are the same. Assignments can be in any order, as a phone may not keep it.
    pub fn is_same(&self, other: &Self) -> bool {
        self.name == other.name && self.sounds_like(other)
    }

    /// The same, but for what is on in these snapshots: a phone leaves those that never played as they were.
    pub fn is_same_but_for(&self, other: &Self, snapshots: &[usize]) -> bool {
        let mut like = self.clone();
        for &index in snapshots {
            if let (Some(mine), Some(theirs)) =
                (like.snapshots.get_mut(index), other.snapshots.get(index))
            {
                mine.enabled.clone_from(&theirs.enabled);
            }
        }
        like.is_same(other)
    }

    /// Whether only their names can differ.
    pub fn sounds_like(&self, other: &Self) -> bool {
        let without = |one: &Self| Self {
            name: String::new(),
            assignments: vec![],
            ..one.clone()
        };
        without(self) == without(other) && self.has_assignments_of(other)
    }

    fn has_assignments_of(&self, other: &Self) -> bool {
        self.assignments.len() == other.assignments.len()
            && self
                .assignments
                .iter()
                .all(|a| other.assignments.contains(a))
            && other
                .assignments
                .iter()
                .all(|a| self.assignments.contains(a))
    }

    /// Whether both have the same blocks in the same places, whatever their knobs are.
    pub fn has_blocks_of(&self, other: &Self) -> bool {
        let without = |one: &Self| -> Vec<Block> {
            let blocks = one.blocks.iter().cloned();
            blocks
                .map(|block| Block {
                    params: vec![],
                    ..block
                })
                .collect()
        };
        without(self) == without(other) && self.fork == other.fork
    }

    /// Whether a knob has another value in each snapshot.
    fn is_by_snapshot(&self, block: u32, param: u32) -> bool {
        self.assignments.iter().any(|a| {
            a.controller == Controller::Snapshots && (a.block, a.param) == (block, Some(param))
        })
    }
}

/// Through the same words as to a phone, so that both are made alike.
impl From<Whole> for Description {
    fn from(whole: Whole) -> Self {
        let said = serde_json::to_value(whole);
        let heard = said.and_then(serde_json::from_value);
        heard.expect("a preset is described with all that this has")
    }
}

/// Why a preset cannot be made from these bytes.
#[derive(Debug, PartialEq)]
pub enum Unfit {
    /// It has other blocks. It may be a copy of another preset.
    OtherBlocks(&'static str),
    /// It cannot be sent, for this reason.
    Never(String),
}

impl From<&str> for Unfit {
    fn from(why: &str) -> Self {
        Self::Never(why.into())
    }
}

/// Change these bytes until they are as `wanted`. Everything that nobody changed stays exactly as it is, also what a
/// phone cannot show. What does not come out exactly as described is refused, and nothing is done by halves.
pub fn fit(bytes: &[u8], wanted: &Description, models: &Models) -> Result<Preset, Unfit> {
    let mut preset = Preset::parse(bytes).ok_or("The version you started from cannot be read.")?;
    let before: Description = whole(&wanted.name, &preset, models).into();
    if !wanted.has_blocks_of(&before) {
        return Err(Unfit::OtherBlocks(OTHER_BLOCKS));
    }
    if !wanted.has_assignments_of(&before) || wanted.footswitches != before.footswitches {
        return Err(ASSIGNED.into());
    }
    if wanted.snapshot != before.snapshot || wanted.snapshots.len() != before.snapshots.len() {
        return Err(SOMETHING_ELSE.into());
    }
    turn_knobs(&mut preset, &before, wanted, models)?;
    let never_played = switch(&mut preset, &before, wanted)?;
    for (index, (then, now)) in before.snapshots.iter().zip(&wanted.snapshots).enumerate() {
        if then.name == now.name {
            continue;
        }
        let name = snapshot_name(&now.name).map_err(Unfit::Never)?;
        if name != now.name || !preset.set_snapshot_name(index, name) {
            return Err("The pedal cannot keep the name of one of its snapshots.".into());
        }
    }
    if wanted.tempo.to_bits() != before.tempo.to_bits() && !set_tempo(&mut preset, wanted.tempo) {
        return Err("The pedal cannot keep that tempo.".into());
    }
    // As the pedal will have them, so that everything after this looks at the same.
    let preset = Preset::parse(&preset.encode()).ok_or(SOMETHING_ELSE)?;
    let mut after: Description = whole(&wanted.name, &preset, models).into();
    // These show the blocks as they are in the snapshot that plays. A phone left them as they were.
    for index in never_played {
        after.snapshots[index]
            .enabled
            .clone_from(&wanted.snapshots[index].enabled);
    }
    if after.is_same(wanted) {
        Ok(preset)
    } else {
        Err(SOMETHING_ELSE.into())
    }
}

/// Give the knobs that differ the values that are wanted.
fn turn_knobs(
    preset: &mut Preset,
    before: &Description,
    wanted: &Description,
    models: &Models,
) -> Result<(), Unfit> {
    let known = super::blocks_of(preset, models);
    for ((then, now), known) in before.blocks.iter().zip(&wanted.blocks).zip(&known) {
        if then.params.len() != now.params.len() {
            return Err(SOMETHING_ELSE.into());
        }
        for (was, param) in then.params.iter().zip(&now.params) {
            if was == param {
                continue;
            }
            let range = known.params.iter().find(|p| p.id == param.id);
            let range = range.filter(|_| was.id == param.id).ok_or(SOMETHING_ELSE)?;
            range.check(param.value).map_err(Unfit::Never)?;
            if before.is_by_snapshot(now.id, param.id) {
                return Err(BY_SNAPSHOT.into());
            }
            let knob = Knob::new(now.id, param.id);
            let value = stored_value(preset, knob).and_then(|v| in_kind(v, param.value));
            let place = values_of(&mut preset.tone, knob).and_then(|v| v.get_mut(knob.index));
            *place.ok_or(SOMETHING_ELSE)? = value.ok_or(SOMETHING_ELSE)?;
        }
    }
    Ok(())
}

/// Switch the blocks as they are wanted in each snapshot. Gives the snapshots that never played.
fn switch(
    preset: &mut Preset,
    before: &Description,
    wanted: &Description,
) -> Result<Vec<usize>, Unfit> {
    let active = active_snapshot(preset);
    let details = preset.snapshot_details();
    let mut never_played = vec![];
    for (index, (then, now)) in before.snapshots.iter().zip(&wanted.snapshots).enumerate() {
        let has_played = details.get(index).is_some_and(|d| d.valid);
        if index != active && !has_played {
            never_played.push(index);
        }
        if then.enabled == now.enabled {
            continue;
        }
        if index != active && !has_played {
            return Err(NEVER_PLAYED.into());
        }
        if now.enabled.len() != wanted.blocks.len() {
            return Err(SOMETHING_ELSE.into());
        }
        // An amp and its cab are one for the pedal, so the two cannot be wanted otherwise.
        let mut places = BTreeMap::new();
        for (block, on) in wanted.blocks.iter().zip(&now.enabled) {
            if places
                .insert(Knob::new(block.id, 0).slot, *on)
                .is_some_and(|other| other != *on)
            {
                return Err(SOMETHING_ELSE.into());
            }
        }
        for (slot, on) in places {
            if index == active {
                const IS_ON: i64 = 10;
                let place = slot_contents(&mut preset.tone, slot).and_then(|c| c.get_mut(IS_ON));
                *place.ok_or(SOMETHING_ELSE)? = Value::Bool(on);
            }
            // The one that plays may not have them here, and does not need to.
            let place = switch_in(&mut preset.tone, index, slot).filter(|_| has_played);
            match place {
                Some(place) => *place = Value::Bool(on),
                None if index == active => {}
                None => return Err(SOMETHING_ELSE.into()),
            }
        }
    }
    Ok(never_played)
}

/// The snapshots that never played. They show the blocks as they are in the one that plays.
pub fn never_played(preset: &Preset) -> Vec<usize> {
    let active = active_snapshot(preset);
    let details = preset.snapshot_details().into_iter().enumerate();
    let never = details.filter(|(index, one)| *index != active && !one.valid);
    never.map(|(index, _)| index).collect()
}

/// What the snapshot that plays has of its own, which nothing else compares: its tempo and its color.
pub fn own_of_active(preset: &Preset) -> [Option<Value>; 2] {
    const OWN: [i64; 2] = [5, 12];
    let mut tone = preset.tone.clone();
    let active = active_snapshot(preset);
    OWN.map(|key| snapshot_entry(&mut tone, active)?.get_mut(key).cloned())
}

/// An entry of a snapshot.
fn snapshot_entry(tone: &mut Value, snapshot: usize) -> Option<&mut Value> {
    const SNAPSHOTS: [i64; 2] = [10, 10];
    match tone.at_mut(&SNAPSHOTS)? {
        Value::Array(all) => all.get_mut(snapshot),
        _ => None,
    }
}

/// Where a snapshot keeps whether the block in a slot is on.
fn switch_in(tone: &mut Value, snapshot: usize, slot: usize) -> Option<&mut Value> {
    const SWITCHES: i64 = 3;
    let Value::Array(slots) = snapshot_entry(tone, snapshot)?.get_mut(SWITCHES)? else {
        return None;
    };
    match slots.get_mut(slot)? {
        // What the first of the two is for is not known.
        Value::Array(pair) => pair.get_mut(1).filter(|on| matches!(on, Value::Bool(_))),
        _ => None,
    }
}

/// Set the tempo, also in the snapshot that plays, as on the pedal. The others keep theirs.
fn set_tempo(preset: &mut Preset, bpm: f32) -> bool {
    const TEMPO: i64 = 5;
    let active = active_snapshot(preset);
    let entry = snapshot_entry(&mut preset.tone, active);
    let own = entry.and_then(|entry| entry.get_mut(TEMPO));
    // A zero says that the snapshot has none of its own, and follows the preset's.
    if let Some(tempo) = own.filter(|own| matches!(own, Value::F32(bpm) if *bpm != 0.0)) {
        *tempo = Value::F32(bpm);
    }
    preset.set_tempo(bpm)
}
