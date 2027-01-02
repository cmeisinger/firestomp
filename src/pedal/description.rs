//! Presets as a phone describes them, and how the bytes of one are changed until they fit such a description.
//!
//! A phone only knows what it shows. So the rest of a preset has to come from the pedal's own bytes.

use std::collections::BTreeMap;

use hx_proto::Preset;
use hx_proto::msgpack::Value;
use serde::{Deserialize, Deserializer};

use super::known::{Whole, empty, whole};
use super::layout::slot_at;
use super::values::{Knob, SECOND_HALF, in_kind, slot_contents, stored_value, values_of};
use crate::assignments::{self, Controller, Footswitch};
use crate::device::{Fork, snapshot_name};
use crate::edits::active_snapshot;
use crate::models::Models;

const OTHER_BLOCKS: &str =
    "This server cannot send presets with added, replaced, moved or removed blocks.";
pub(super) const ASSIGNED: &str = "What footswitches, pedals, MIDI or snapshots control was changed. \
    That cannot be sent yet. Change it back in Offline to send the rest.";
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
    pub(super) blocks: Vec<Block>,
    pub(super) fork: Option<Fork>,
    pub(super) snapshots: Vec<Snapshot>,
    pub(super) snapshot: usize,
    pub(super) assignments: Vec<Assignment>,
    footswitches: Vec<Footswitch>,
    is_damaged: bool,
    /// What a phone called each of its blocks, before they were `settled`.
    #[serde(skip)]
    pub(super) called: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(super) struct Block {
    pub(super) id: u32,
    pub(super) part_of: Option<u32>,
    pub(super) lane: u8,
    pub(super) position: u8,
    pub(super) name: String,
    pub(super) model: Option<String>,
    /// Phones only know this since blocks can be sent.
    #[serde(default)]
    pub(super) number: Option<u32>,
    pub(super) params: Vec<Param>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(super) struct Param {
    pub(super) id: u32,
    pub(super) value: f32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(super) struct Snapshot {
    name: String,
    pub(super) enabled: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(super) struct Assignment {
    pub(super) block: u32,
    pub(super) param: Option<u32>,
    pub(super) controller: Controller,
    travel: Option<Travel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub(super) struct Travel {
    min: f32,
    max: f32,
}

impl From<&assignments::Assignment> for Assignment {
    fn from(whole: &assignments::Assignment) -> Self {
        let ends = whole.travel.as_ref();
        Self {
            block: whole.block,
            param: whole.param,
            controller: whole.controller,
            travel: ends.map(|ends| Travel {
                min: ends.min,
                max: ends.max,
            }),
        }
    }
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
        let without = |one: &Self, other: &Self| Self {
            name: String::new(),
            assignments: vec![],
            called: vec![],
            blocks: one.blocks_as_known(other),
            ..one.clone()
        };
        without(self, other) == without(other, self) && self.has_assignments_of(other)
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
        let without = |one: &Self, other: &Self| -> Vec<Block> {
            let blocks = one.blocks_as_known(other).into_iter();
            blocks
                .map(|block| Block {
                    params: vec![],
                    ..block
                })
                .collect()
        };
        without(self, other) == without(other, self) && self.fork == other.fork
    }

    /// The blocks without their names, which can change with the app, and without the numbers that the other side does
    /// not know.
    fn blocks_as_known(&self, other: &Self) -> Vec<Block> {
        let blocks = self.blocks.iter().enumerate();
        blocks
            .map(|(place, block)| {
                let theirs = other.blocks.get(place).and_then(|b| b.number);
                Block {
                    name: String::new(),
                    number: block.number.filter(|_| theirs.is_some()),
                    ..block.clone()
                }
            })
            .collect()
    }

    /// With the blocks numbered and ordered as in a preset of the pedal, by where they are. What a phone moved or added
    /// has another number, and is at the end. If a place makes no sense, all stays as it was, and is refused later.
    #[must_use]
    pub fn settled(mut self) -> Self {
        self.called = self.blocks.iter().map(|block| block.id).collect();
        if self.blocks.iter().all(|block| block.lane == 0) {
            self.fork = None; // it may still say where there was one
        }
        let of_block = |block: &Block| match block.part_of {
            None => slot_at(block.lane, block.position),
            Some(_) => Some(slot_at(block.lane, block.position.checked_sub(1)?)? + SECOND_HALF),
        };
        // What moved a block that is gone must not move another one in its place.
        let called = self.called.clone();
        self.assignments.retain(|a| called.contains(&a.block));
        let places: Option<Vec<u32>> = self.blocks.iter().map(of_block).collect();
        let Some(places) = places else {
            return self;
        };
        let now: BTreeMap<u32, u32> = self.called.iter().copied().zip(places).collect();
        let number = |id: u32| now.get(&id).copied().unwrap_or(id);
        for block in &mut self.blocks {
            block.id = number(block.id);
            block.part_of = block.part_of.map(number);
        }
        for assignment in &mut self.assignments {
            assignment.block = number(assignment.block);
        }
        let fork = self.fork;
        let in_order = |block: &Block| {
            let part = match fork {
                _ if block.lane > 0 => 2,
                Some(fork) if block.position >= fork.join => 3,
                Some(fork) if block.position >= fork.split => 1,
                _ => 0,
            };
            (part, block.position)
        };
        let mut order: Vec<usize> = (0..self.blocks.len()).collect();
        order.sort_by_key(|&place| in_order(&self.blocks[place]));
        self.blocks = order.iter().map(|&p| self.blocks[p].clone()).collect();
        self.called = order.iter().map(|&p| self.called[p]).collect();
        for snapshot in &mut self.snapshots {
            if snapshot.enabled.len() == order.len() {
                snapshot.enabled = order.iter().map(|&p| snapshot.enabled[p]).collect();
            }
        }
        self
    }

    /// Call the blocks what they are called there, if it has the same ones in the same places.
    pub(super) fn take_numbers_of(&mut self, other: &Self) {
        if self.has_blocks_of(other) && other.called.len() == self.blocks.len() {
            self.called.clone_from(&other.called);
        }
    }

    /// What switches and moves the block in a slot, and its cab.
    pub(super) fn moved_by(&self, slot: u32) -> MovedBy {
        let halves = [slot, slot + SECOND_HALF];
        let of_it = self.assignments.iter().filter_map(|assignment| {
            let half = halves.iter().position(|half| *half == assignment.block)?;
            Some(Assignment {
                block: half as u32,
                ..assignment.clone()
            })
        });
        MovedBy(of_it.collect())
    }

    /// The same preset, as far as the pedal can tell after it has built it: it gives `new` blocks what it thinks they
    /// need, and snapshots that never played follow the one that plays. What else a phone did with footswitches and
    /// pedals was refused before.
    fn as_built(&self, built: &Preset, new: &[u32], models: &Models) -> Self {
        let found: Self = whole(&self.name, built, models).into();
        let mut wanted = self.clone();
        wanted.footswitches.clone_from(&found.footswitches);
        for &slot in new {
            let given = found.moved_by(slot);
            if !self.moved_by(slot).0.iter().all(|a| given.0.contains(a)) {
                continue; // this pedal does not give it all that was wanted, which is refused
            }
            let is_of_it = |a: &Assignment| [slot, slot + SECOND_HALF].contains(&a.block);
            wanted.assignments.retain(|a| !is_of_it(a));
            let given = found.assignments.iter().filter(|a| is_of_it(a));
            wanted.assignments.extend(given.cloned());
        }
        let plays = self.snapshots.get(self.snapshot).cloned();
        for index in never_played(built) {
            if let (Some(mine), Some(theirs), Some(plays)) = (
                wanted.snapshots.get_mut(index),
                found.snapshots.get(index),
                &plays,
            ) && mine.enabled == plays.enabled
            {
                mine.enabled.clone_from(&theirs.enabled);
            }
        }
        wanted
    }

    /// Find out before anything is built whether the rest of it can be sent at all. `began` came from these bytes, or
    /// from nothing. `kept` are the blocks that stay what they are, with the slots they come from and go to.
    pub(super) fn check_rest(
        &self,
        bytes: Option<&[u8]>,
        began: &Self,
        kept: &[(u32, u32)],
        models: &Models,
    ) -> Result<(), Unfit> {
        if self.footswitches != began.footswitches {
            return Err(ASSIGNED.into());
        }
        if self.snapshot != began.snapshot || self.snapshots.len() != began.snapshots.len() {
            return Err(SOMETHING_ELSE.into());
        }
        let is_whole = |s: &Snapshot| s.enabled.len() == self.blocks.len();
        if !self.snapshots.iter().all(is_whole) {
            return Err(SOMETHING_ELSE.into());
        }
        for snapshot in &self.snapshots {
            snapshot_name(&snapshot.name).map_err(Unfit::Never)?;
        }
        let Some(bytes) = bytes else { return Ok(()) };
        // All but the other blocks, as if nothing had to be built.
        let mut same = Self {
            name: self.name.clone(),
            tempo: self.tempo,
            ..began.clone()
        };
        for (mine, theirs) in same.snapshots.iter_mut().zip(&self.snapshots) {
            mine.name.clone_from(&theirs.name);
        }
        for (from, to) in kept {
            for half in [0, SECOND_HALF] {
                let mine = same.blocks.iter_mut().find(|b| b.id == from + half);
                let theirs = self.blocks.iter().find(|b| b.id == to + half);
                if let (Some(mine), Some(theirs)) = (mine, theirs) {
                    mine.params.clone_from(&theirs.params);
                }
            }
        }
        fit(bytes, &same, models).map(|_| ())
    }

    /// The slots of the blocks, and whether each is on in this snapshot. A cab goes with its amp.
    pub(super) fn switched_in(&self, snapshot: usize) -> Vec<(u32, bool)> {
        let Some(snapshot) = self.snapshots.get(snapshot) else {
            return vec![];
        };
        let all = self.blocks.iter().zip(&snapshot.enabled);
        let firsts = all.filter(|(block, _)| block.part_of.is_none());
        firsts.map(|(block, on)| (block.id, *on)).collect()
    }

    /// Whether something is on or off there and not in the snapshot that it is saved with.
    pub(super) fn is_switched_in(&self, snapshot: usize) -> bool {
        let enabled = |index: usize| self.snapshots.get(index).map(|s| &s.enabled);
        enabled(snapshot) != enabled(self.snapshot)
    }

    /// Whether a knob has another value in each snapshot.
    fn is_by_snapshot(&self, block: u32, param: u32) -> bool {
        self.assignments.iter().any(|a| {
            a.controller == Controller::Snapshots && (a.block, a.param) == (block, Some(param))
        })
    }
}

/// What switches and moves a block. The block is 0 in these, and its cab 1.
pub(super) struct MovedBy(Vec<Assignment>);

impl MovedBy {
    /// Whether all of it is in the other one, and nothing else, but for knobs of a block that became another one.
    pub(super) fn is_kept_in(&self, other: &Self) -> bool {
        let switches = |one: &Self| -> Vec<Assignment> {
            let all = one.0.iter().filter(|a| a.param.is_none());
            all.cloned().collect()
        };
        let (mine, theirs) = (switches(self), switches(other));
        mine.len() == theirs.len() && mine.iter().all(|a| theirs.contains(a))
    }

    pub(super) fn has_switch(&self) -> bool {
        self.0.iter().any(|a| a.param.is_none())
    }

    /// Whether both are the same.
    pub(super) fn is_all_of(&self, other: &Self) -> bool {
        let is_in = |one: &Self, other: &Self| one.0.iter().all(|a| other.0.contains(a));
        is_in(self, other) && is_in(other, self)
    }

    /// Whether the pedal gives a new block all of this by itself, or a block that it replaces has the switch already.
    pub(super) fn is_given(&self, given: &[assignments::Assignment], has_switch: bool) -> bool {
        let given: Vec<Assignment> = given.iter().map(Assignment::from).collect();
        let is_its_switch = |a: &Assignment| has_switch && a.param.is_none();
        let mut all = self.0.iter();
        all.all(|a| is_its_switch(a) || given.contains(a))
    }
}

/// Through the same words as to a phone, so that both are made alike.
impl From<Whole> for Description {
    fn from(whole: Whole) -> Self {
        let said = serde_json::to_value(whole);
        let heard = said.and_then(serde_json::from_value);
        let heard: Self = heard.expect("a preset is described with all that this has");
        heard.settled()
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

/// A preset as a phone describes it.
pub fn from_phone<'de, D: Deserializer<'de>>(said: D) -> Result<Option<Description>, D::Error> {
    Option::<Description>::deserialize(said).map(|heard| heard.map(Description::settled))
}

/// Turn and name what the pedal has built until it is as `wanted`, by the same rules as below.
pub(super) fn fit_built(
    built: &Preset,
    wanted: &Description,
    new: &[u32],
    models: &Models,
) -> Result<Preset, Unfit> {
    let wanted = wanted.as_built(built, new, models);
    fit(&built.encode(), &wanted, models)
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
