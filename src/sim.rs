//! A pretend HX Stomp XL, so the app can be built and tested with no pedal.
//!
//! Its block names are invented, because the real ones are not ours to ship.
//! Given the user's own copy of those, it uses them instead.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use serde::Serialize;

use crate::assignments::{
    Assignment, Controller, End, Footswitch, NO_TRAVEL, NOTHING_ON_IT, Travel, WITH_ITS_AMP,
};
use crate::device::{
    Block, Category, Compared, Device, Elsewhere, Fork, Gear, Move, NOT_A_COPY, NOT_EDITED,
    NOT_PATHS, NOT_THAT_COPY, NOT_THAT_ONE, NOT_THERE, NOTHING_SAVED, PanelAction, Param, Paths,
    PresetEntry, RELEASED, Result, Saved, Spot, State, Tries, arrange, gaps, in_use, is_unnamed,
    new_name, preset_name, slot_label, snapshot_name, with_cab,
};
use crate::models::Models;
use crate::pedal::LOOK_ONLY;
use crate::responses::{NOT_THAT_RESPONSE, NewResponse, Response, response_name};
use crate::settings::{self, NOT_A_CHOICE, Settings};
use crate::undo::{History, NOTHING_THERE, Turning, Way};
use crate::xl::{self, FOOTSWITCHES, MOST_BLOCKS, PRESETS, SNAPSHOTS};

/// The slowest and fastest tempo, in beats per minute.
pub const TEMPO: std::ops::RangeInclusive<f32> = 40.0..=240.0;

/// The footswitch that a real XL puts on some new blocks by itself.
pub const ITS_SWITCH: u8 = 8;

/// What a real XL gives a new block of some models by itself, besides footswitch 8.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Given {
    /// Whether the block begins switched on.
    pub is_on: bool,
    /// The pedal that moves one of its controls all the way, and the name of that control.
    pub pedal: Option<(u8, &'static str)>,
}

/// What that is for the model with this id. Only these were seen on a real one (firmware 3.80), each in an
/// otherwise empty preset. Others of their kind may be given something too, but nobody has looked.
pub fn given(model: &str) -> Option<Given> {
    let (is_on, pedal) = match model {
        "HD2_PitchPitchWham" => (false, Some((1, "Pedal Position"))),
        "HD2_WahUKWah846" | "HD2_WahTeardrop310" => (false, Some((1, "Position"))),
        "HD2_VolPanVol" => (true, Some((2, "Position"))),
        "HD2_VolPanGain" => (true, None),
        _ => return None,
    };
    Some(Given { is_on, pedal })
}

/// One of a preset's sets of switches.
#[derive(Clone, Serialize)]
struct Snapshot {
    name: String,
    /// Whether each block is on, in block order.
    enabled: Vec<bool>,
    /// Whether it ever played. One that never did takes everything over from the one before.
    #[serde(skip)]
    has_played: bool,
    /// The controls that snapshots move, each with its block, as they were when it last played.
    #[serde(skip)]
    controls: Vec<(u32, Param)>,
}

/// A preset as the pretend pedal stores it.
#[derive(Clone, Serialize)]
struct Preset {
    name: String,
    tempo: f32,
    blocks: Vec<Block>,
    /// Left as it was when the second path becomes empty.
    fork: Option<Fork>,
    snapshots: Vec<Snapshot>,
    /// The one that plays, or did when this was saved.
    #[serde(skip)]
    snapshot: usize,
    /// Whether anything was ever saved in its slot.
    #[serde(skip)]
    is_saved: bool,
    assignments: Vec<Assignment>,
    /// All of them, whether they do anything or not.
    footswitches: Vec<Footswitch>,
}

impl Preset {
    fn snapshot_names(&self) -> Vec<String> {
        self.snapshots.iter().map(|s| s.name.clone()).collect()
    }

    /// The one whose switches count in a snapshot: its own, or those that play if it never did.
    fn switches_of(&self, snapshot: usize) -> &Snapshot {
        let its_own = &self.snapshots[snapshot];
        if its_own.has_played {
            its_own
        } else {
            &self.snapshots[self.snapshot]
        }
    }

    /// Keep the controls that snapshots move in the one that plays.
    fn keep_controls(&mut self) {
        let moved = |block: u32, param: u32| {
            let is_it = |a: &Assignment| {
                (a.block, a.param, a.controller) == (block, Some(param), Controller::Snapshots)
            };
            self.assignments.iter().any(is_it)
        };
        let controls = self.blocks.iter().flat_map(|b| {
            let its = b.params.iter().filter(|p| moved(b.id, p.id));
            its.map(|p| (b.id, p.clone()))
        });
        self.snapshots[self.snapshot].controls = controls.collect();
    }

    /// Play another snapshot.
    fn play(&mut self, snapshot: usize) {
        self.keep_controls();
        let before = self.snapshots[self.snapshot].clone();
        self.snapshot = snapshot;
        let now = &mut self.snapshots[snapshot];
        if !now.has_played {
            now.has_played = true;
            now.enabled = before.enabled;
            now.controls = before.controls;
        }
        for (block, control) in &now.controls {
            let is_moved = self.assignments.iter().any(|a| {
                (a.block, a.param, a.controller)
                    == (*block, Some(control.id), Controller::Snapshots)
            });
            let blocks = self.blocks.iter_mut().filter(|b| b.id == *block);
            for param in blocks.flat_map(|b| &mut b.params) {
                if is_moved && param.id == control.id {
                    param.clone_from(control);
                }
            }
        }
    }

    /// Whether it sounds different from another one, in any snapshot.
    fn differs(&self, other: &Self) -> bool {
        let (mut one, mut other) = (self.clone(), other.clone());
        one.keep_controls();
        // Which one plays is no change.
        other.play(self.snapshot);
        other.keep_controls();
        let heard = |p: &Self| -> Vec<_> {
            let switches = (0..SNAPSHOTS).map(|n| p.switches_of(n).clone());
            switches.map(|s| (s.enabled, s.controls)).collect()
        };
        one.name != other.name
            || one.tempo != other.tempo
            || one.blocks != other.blocks
            || one.fork != other.fork
            || one.assignments != other.assignments
            || one.footswitches != other.footswitches
            || one.snapshot_names() != other.snapshot_names()
            || heard(&one) != heard(&other)
    }

    /// As a version to compare, with its blocks as in this snapshot.
    fn described(&self, snapshot: usize, elsewhere: Vec<Elsewhere>) -> Saved {
        Saved {
            tempo: self.tempo,
            snapshot: self.snapshot,
            snapshots: self.snapshot_names(),
            blocks: self.blocks_in(snapshot),
            fork: self.fork(),
            assignments: self.assignments.clone(),
            footswitches: self.used_footswitches(),
            elsewhere,
        }
    }

    /// What is different from the `saved` version in the snapshots that do not play now.
    fn elsewhere(&self, saved: &Self) -> Vec<Elsewhere> {
        let models = |preset: &Self| -> Vec<_> {
            preset
                .blocks
                .iter()
                .map(|b| (b.id, b.model.clone()))
                .collect()
        };
        if models(self) != models(saved) {
            return vec![];
        }
        let differences = (0..SNAPSHOTS).filter_map(|snapshot| {
            let (now, then) = (&self.snapshots[snapshot], &saved.snapshots[snapshot]);
            if snapshot == self.snapshot || !(now.has_played && then.has_played) {
                return None;
            }
            let pairs = self
                .blocks
                .iter()
                .zip(now.enabled.iter().zip(&then.enabled));
            let switched: Vec<_> = pairs
                .filter(|(block, (on, was))| block.part_of.is_none() && on != was)
                .map(|(block, (&on, _))| (block.id, on))
                .collect();
            let has_more = snapshot != saved.snapshot && now.controls != then.controls;
            (!switched.is_empty() || has_more).then_some(Elsewhere {
                snapshot,
                switched,
                has_more,
            })
        });
        differences.collect()
    }

    /// The blocks, switched on and off as in this snapshot.
    fn blocks_in(&self, snapshot: usize) -> Vec<Block> {
        let on = &self.switches_of(snapshot).enabled;
        let blocks = self.blocks.iter().zip(on);
        blocks
            .map(|(block, &enabled)| Block {
                enabled,
                ..block.clone()
            })
            .collect()
    }

    /// Where the two paths part and meet again, if there is anything on the second.
    fn fork(&self) -> Option<Fork> {
        let is_used = self.blocks.iter().any(|b| b.lane > 0);
        self.fork.filter(|_| is_used)
    }

    /// The footswitches that do something.
    fn used_footswitches(&self) -> Vec<Footswitch> {
        let is_used = |f: &&Footswitch| {
            let this = Controller::Footswitch(f.number);
            self.assignments.iter().any(|a| a.controller == this)
        };
        self.footswitches.iter().filter(is_used).cloned().collect()
    }
}

/// Something to look through when there is no pedal. The app keeps a copy and
/// changes that by itself, so it works without the server too.
#[derive(Clone, Serialize)]
pub struct Placeholder {
    presets: Vec<PresetEntry>,
    /// The first one, as it is when loaded.
    state: State,
    stored: Vec<Preset>,
}

impl Placeholder {
    /// Real names and pictures if there are any. The knobs stay the invented
    /// ones: only the server knows how the real ones word their values.
    pub fn new(models: Option<&Models>) -> Self {
        let mut presets = demo_presets();
        if let Some(models) = models {
            for block in presets.iter_mut().flat_map(|p| &mut p.blocks) {
                name_real(block, models);
            }
        }
        let pedal = SimulatedPedal::build(presets, None);
        Self {
            presets: pedal.presets(),
            state: State {
                // What is known about a new block is not in here.
                spots: vec![],
                // These are the pedal's own.
                firmware: None,
                settings: Settings::new(),
                responses: vec![],
                ..pedal.state()
            },
            stored: pedal.stored,
        }
    }
}

/// The pretend pedal. It forgets everything when the program ends.
pub struct SimulatedPedal {
    stored: Vec<Preset>,
    /// The copy being played and edited. As on the real pedal, loading another
    /// preset throws away anything not saved.
    buffer: Preset,
    preset: usize,
    edited: bool,
    /// Only look, and refuse to change anything.
    read_only: bool,
    /// What was playing around each change.
    history: History<Preset>,
    /// The version with the changes, while the saved one is playing.
    aside: Option<Preset>,
    /// What somebody kept to choose from.
    tries: Tries<Preset>,
    /// The blocks that were changed for others in this preset, each with its cab, as they were then.
    replaced: Vec<Vec<Block>>,
    released: bool,
    settings: Settings,
    responses: Vec<Response>,
    epoch: u64,
    moved: Option<Move>,
    panel: VecDeque<PanelAction>,
    models: Option<Arc<Models>>,
}

impl Default for SimulatedPedal {
    fn default() -> Self {
        Self::new()
    }
}

impl SimulatedPedal {
    /// One with invented blocks, for when there is no `line6-data`.
    pub fn new() -> Self {
        Self::build(demo_presets(), None)
    }

    /// The same presets, made of real models.
    pub fn with_models(models: Arc<Models>) -> Self {
        let mut presets = demo_presets();
        for block in presets.iter_mut().flat_map(|p| &mut p.blocks) {
            make_real(block, &models);
        }
        Self::build(presets, Some(models))
    }

    /// Fill up the slots that are left, and load the first.
    fn build(mut stored: Vec<Preset>, models: Option<Arc<Models>>) -> Self {
        stored.resize_with(PRESETS, empty_slot);
        assign_some(&mut stored[0]);
        Self {
            buffer: stored[0].clone(),
            stored,
            preset: 0,
            edited: false,
            read_only: false,
            history: History::default(),
            aside: None,
            tries: Tries::default(),
            replaced: vec![],
            released: false,
            settings: settings::new_pedal(),
            responses: vec![
                Response {
                    slot: 0,
                    name: "Big Room 4x12".into(),
                },
                Response {
                    slot: 2,
                    name: "Tight 2x12 Ribbon".into(),
                },
            ],
            epoch: 1,
            moved: None,
            panel: VecDeque::new(),
            models,
        }
    }

    /// The same, but refusing every change if it is only to be looked at.
    #[must_use]
    pub fn read_only(self, read_only: bool) -> Self {
        Self { read_only, ..self }
    }

    /// Refuse a change where a real one would, before anything else.
    fn check(&self) -> Result<()> {
        if self.read_only {
            return Err(LOOK_ONLY.into());
        }
        Ok(())
    }

    /// Load a slot, as its own footswitches do. It plays in the snapshot that was saved.
    fn load(&mut self, index: usize) {
        self.buffer = self.stored[index].clone();
        self.preset = index;
        self.edited = false;
        self.history.clear();
        self.replaced.clear();
        self.aside = None;
        self.tries.clear();
        self.epoch += 1;
    }

    /// A block's place in the preset.
    fn block_index(&self, id: u32) -> Result<usize> {
        self.buffer
            .blocks
            .iter()
            .position(|b| b.id == id)
            .ok_or_else(|| "That block is not in this preset.".into())
    }

    /// This block is about to be changed for another. Keep it, unless it is only one of several being tried.
    fn keep_replaced(&mut self, block: u32) {
        let Some(preset) = self.history.just_before() else {
            return;
        };
        let was = with_cab(preset.blocks.clone(), block);
        if let Some(first) = was.first() {
            let is_same = |r: &Vec<Block>| r[0].id == block && r[0].name == first.name;
            self.replaced.retain(|r| !is_same(r));
            self.replaced.push(was);
        }
    }

    /// Take blocks out of the preset, and out of its snapshots.
    fn take_out(&mut self, goes: impl Fn(&Block) -> bool) {
        for snapshot in &mut self.buffer.snapshots {
            let mut blocks = self.buffer.blocks.iter();
            snapshot
                .enabled
                .retain(|_| !blocks.next().is_some_and(&goes));
        }
        self.buffer.blocks.retain(|b| !goes(b));
        let blocks = &self.buffer.blocks;
        let is_there = |a: &Assignment| blocks.iter().any(|b| b.id == a.block);
        self.buffer.assignments.retain(is_there);
    }

    /// Assign something in place of whatever `is_old`.
    fn assign(&mut self, new: Option<Assignment>, is_old: impl Fn(&Assignment) -> bool) {
        let assignments = &mut self.buffer.assignments;
        assignments.retain(|a| !is_old(a));
        assignments.extend(new);
        assignments.sort_by_key(|a| (a.block, a.param, a.controller));
        self.edited = true;
    }

    /// Have something switch a block, in place of another thing of its kind.
    fn assign_bypass(
        &mut self,
        block: u32,
        controller: Option<Controller>,
        is_kind: impl Fn(Controller) -> bool,
    ) -> Result<()> {
        self.check()?;
        if self.buffer.blocks[self.block_index(block)?]
            .part_of
            .is_some()
        {
            return Err(WITH_ITS_AMP.into());
        }
        controller.map_or(Ok(()), Controller::check)?;
        let new = controller.map(|controller| Assignment {
            block,
            param: None,
            controller,
            travel: None,
        });
        self.assign(new, |a| {
            (a.block, a.param) == (block, None) && is_kind(a.controller)
        });
        Ok(())
    }

    /// Write both ends of a control's travel as the pedal would, if that is known.
    fn word_travel(&mut self, block: u32, param: u32) {
        let mut blocks = self.buffer.blocks.iter();
        let model = blocks.find(|b| b.id == block).and_then(|b| b.model.clone());
        let (Some(models), Some(model)) = (&self.models, model) else {
            return;
        };
        let assigned = self.buffer.assignments.iter_mut();
        for a in assigned.filter(|a| (a.block, a.param) == (block, Some(param))) {
            if let Some(travel) = &mut a.travel {
                travel.min_text = models.text(&model, param, travel.min);
                travel.max_text = models.text(&model, param, travel.max);
            }
        }
    }

    /// Runs of places with no path parting or joining in between, each with its path. As on the real pedal, a gap is
    /// two where one does.
    fn stretches(&self) -> Vec<(u8, Range<u8>)> {
        let most = MOST_BLOCKS as u8;
        match self.buffer.fork() {
            Some(Fork { split, join }) => vec![
                (0, 0..split),
                (0, split..join),
                (1, split..join),
                (0, join..most),
            ],
            None => vec![(0, 0..most)],
        }
    }

    /// Where a block can be added, worked out as for the real pedal.
    fn spots(&self) -> Vec<Spot> {
        let blocks = &self.buffer.blocks;
        let whole = || blocks.iter().filter(|b| b.part_of.is_none());
        if whole().count() >= MOST_BLOCKS {
            return vec![];
        }
        self.stretches()
            .into_iter()
            .flat_map(|(lane, places)| {
                let in_lane = |place, wanted: bool| {
                    whole().any(|b| b.position == place && (b.lane == lane) == wanted)
                };
                // A column has room for one block, on either path.
                let free = places.filter(|place| !in_lane(*place, false));
                gaps(free.map(|place| (place, !in_lane(place, true))))
                    .into_iter()
                    .map(move |position| {
                        // Clear of the numbers the demo blocks have. A block takes that of its place along
                        // when it moves, so the place then needs another one.
                        let mut id = 100 + u32::from(lane) * 10 + u32::from(position);
                        while blocks.iter().any(|b| b.id == id) {
                            id += 20; // no other place has this one
                        }
                        Spot { id, lane, position }
                    })
            })
            .collect()
    }
}

impl Device for SimulatedPedal {
    fn presets(&self) -> Vec<PresetEntry> {
        self.stored
            .iter()
            .enumerate()
            .map(|(index, p)| PresetEntry {
                index,
                label: slot_label(index),
                name: p.name.clone(),
                unused: is_unnamed(&p.name) && p.blocks.is_empty(),
            })
            .collect()
    }

    fn inside(&self) -> Vec<Option<Vec<Gear>>> {
        let gear = |p: &Preset| Some(p.blocks.iter().map(Gear::from).collect());
        self.stored.iter().map(gear).collect()
    }

    fn state(&self) -> State {
        State {
            device: xl::NAME.into(),
            firmware: Some("3.80".into()),
            simulated: true,
            read_only: self.read_only,
            released: self.released,
            problem: self.released.then(|| RELEASED.into()),
            epoch: self.epoch,
            preset: self.preset,
            edited: self.edited,
            comparing: self.aside.is_some(),
            can_undo: self.history.can(Way::Back),
            can_redo: self.history.can(Way::Forth),
            unsaved: None,
            version: None,
            tries: self.tries.numbers(),
            trying: self.tries.number_of(|kept| !kept.differs(&self.buffer)),
            tempo: self.buffer.tempo,
            snapshot: self.buffer.snapshot,
            snapshots: self.buffer.snapshot_names(),
            blocks: self.buffer.blocks_in(self.buffer.snapshot),
            spots: self.spots(),
            fork: self.buffer.fork(),
            assignments: self.buffer.assignments.clone(),
            footswitches: self.buffer.used_footswitches(),
            settings: self.settings.clone(),
            responses: self.responses.clone(),
            backups: None,
        }
    }

    fn select_preset(&mut self, index: usize) -> Result<()> {
        if index >= self.stored.len() {
            return Err("There is no such preset.".into());
        }
        self.check()?;
        self.load(index);
        Ok(())
    }

    fn select_snapshot(&mut self, index: usize) -> Result<()> {
        if index >= self.buffer.snapshots.len() {
            return Err("There is no such snapshot.".into());
        }
        self.check()?;
        self.buffer.play(index);
        Ok(())
    }

    fn set_enabled(&mut self, block: u32, enabled: bool) -> Result<()> {
        self.check()?;
        let i = self.block_index(block)?;
        if self.buffer.blocks[i].part_of.is_some() {
            return Err("A cab switches on and off with its amp.".into());
        }
        let switches = &mut self.buffer.snapshots[self.buffer.snapshot].enabled;
        for (b, on) in self.buffer.blocks.iter().zip(switches) {
            if b.id == block || b.part_of == Some(block) {
                *on = enabled;
            }
        }
        self.edited = true;
        Ok(())
    }

    fn set_param(&mut self, block: u32, param: u32, value: f32) -> Result<()> {
        self.check()?;
        let i = self.block_index(block)?;
        let block = &mut self.buffer.blocks[i];
        let param = block
            .params
            .iter_mut()
            .find(|p| p.id == param)
            .ok_or("That block has no such control.")?;
        param.check(value)?;
        param.value = value;
        if let (Some(models), Some(model)) = (&self.models, &block.model) {
            param.text = models.text(model, param.id, value);
        }
        self.edited = true;
        Ok(())
    }

    fn set_tempo(&mut self, bpm: f32) -> Result<()> {
        self.check()?;
        if !TEMPO.contains(&bpm) {
            return Err(format!(
                "Tempo must be between {} and {}.",
                TEMPO.start(),
                TEMPO.end()
            ));
        }
        self.buffer.tempo = bpm;
        self.edited = true;
        Ok(())
    }

    fn add_block(&mut self, spot: u32, model: u32, cab: Option<u32>) -> Result<()> {
        self.check()?;
        let spots = self.spots();
        let spot = spots
            .iter()
            .find(|s| s.id == spot)
            .ok_or("There is no room there.")?;
        let models = self.models.as_ref().ok_or("There are no models to add.")?;
        if !models.can_add(model, cab) {
            return Err("The app cannot add that.".into());
        }
        let halves = [(Some(model), None), (cab, Some(spot.id))];
        let new = models.new_block(model);
        let given = new.model.as_deref().and_then(given);
        let is_on = given.is_none_or(|g| g.is_on);
        for (half, (number, part_of)) in halves.into_iter().enumerate() {
            let Some(number) = number else { continue };
            self.buffer.blocks.push(Block {
                id: spot.id + half as u32 * 1000,
                part_of,
                lane: spot.lane,
                position: spot.position,
                ..models.new_block(number)
            });
            for snapshot in &mut self.buffer.snapshots {
                snapshot.enabled.push(is_on);
            }
        }
        let block = spot.id;
        if let Some(Given { pedal, .. }) = given {
            let switch = Some(Controller::Footswitch(ITS_SWITCH));
            self.assign_bypass(block, switch, |_| false)?;
            let moved = pedal.and_then(|(pedal, name)| {
                let control = new.params.iter().find(|p| p.name == name)?;
                Some((control.id, Controller::Pedal(pedal)))
            });
            if let Some((control, pedal)) = moved {
                self.assign_control(block, control, Some(pedal))?;
            }
        }
        self.edited = true;
        self.epoch += 1;
        Ok(())
    }

    fn change_block(&mut self, block: u32, model: u32, cab: Option<u32>) -> Result<()> {
        self.check()?;
        let i = self.block_index(block)?;
        if self.buffer.blocks[i].part_of.is_some() {
            return Err("A cab changes with its amp.".into());
        }
        let models = self.models.clone().ok_or("There are no models to add.")?;
        if !models.can_add(model, cab) {
            return Err("The app cannot add that.".into());
        }
        self.keep_replaced(block);
        self.take_out(|b| b.part_of == Some(block));
        let i = self.block_index(block)?;
        let Block { lane, position, .. } = self.buffer.blocks[i];
        let new = |id, part_of, number| Block {
            id,
            part_of,
            lane,
            position,
            ..models.new_block(number)
        };
        self.buffer.blocks[i] = new(block, None, model);
        self.buffer.snapshots[self.buffer.snapshot].enabled[i] = true;
        // It has other controls. What switches it stays.
        let assignments = &mut self.buffer.assignments;
        assignments.retain(|a| a.block != block || a.param.is_none());
        if let Some(cab) = cab {
            self.buffer.blocks.push(new(block + 1000, Some(block), cab));
            // On where its amp is.
            for snapshot in &mut self.buffer.snapshots {
                snapshot.enabled.push(snapshot.enabled[i]);
            }
        }
        self.edited = true;
        self.epoch += 1;
        Ok(())
    }

    fn cab_called(&self, id: &str) -> Option<u32> {
        self.models.as_ref()?.cab_called(id)
    }

    fn remove_block(&mut self, block: u32) -> Result<()> {
        self.check()?;
        let i = self.block_index(block)?;
        if self.buffer.blocks[i].part_of.is_some() {
            return Err("A cab goes with its amp.".into());
        }
        self.replaced.clear();
        self.take_out(|b| b.id == block || b.part_of == Some(block));
        self.edited = true;
        self.epoch += 1;
        Ok(())
    }

    fn move_block(&mut self, block: u32, to: u32) -> Result<()> {
        self.check()?;
        let place = |b: &Block| (b.lane, b.position);
        let moving = &self.buffer.blocks[self.block_index(block)?];
        if moving.part_of.is_some() {
            return Err("A cab moves with its amp.".into());
        }
        let from = place(moving);
        let spots = self.spots();
        let mut places = (self.buffer.blocks.iter())
            .filter(|b| b.part_of.is_none())
            .map(|b| (b.id, place(b)))
            .chain(spots.iter().map(|s| (s.id, (s.lane, s.position))));
        let (_, to) = places
            .find(|(id, _)| *id == to && *id != block)
            .ok_or("That is not a place to move it to.")?;
        // Over columns where the other path has a block, one goes past.
        let others = self.buffer.blocks.iter().filter(|b| b.lane != from.0);
        let taken: Vec<u8> = others.map(|b| b.position).collect();
        self.replaced.clear();
        let mut steps: Vec<u8> = (from.1.min(to.1)..=from.1.max(to.1))
            .filter(|column| !taken.contains(column))
            .collect();
        if from.1 > to.1 {
            steps.reverse();
        }
        // Past where a path parts or joins, others would move in or out of it. So the two change places there.
        let is_one_stretch = self.stretches().iter().any(|(lane, places)| {
            [from, to]
                .iter()
                .all(|at| at.0 == *lane && places.contains(&at.1))
        });
        for b in &mut self.buffer.blocks {
            let now = place(b);
            (b.lane, b.position) = if now == from {
                to
            } else if !is_one_stretch {
                if now == to { from } else { now }
            } else {
                let step = steps.iter().position(|column| now == (from.0, *column));
                step.map_or(now, |step| (now.0, steps[step - 1]))
            };
        }
        self.edited = true;
        self.epoch += 1;
        Ok(())
    }

    fn set_paths(&mut self, paths: &Paths) -> Result<()> {
        self.check()?;
        // Also if it is refused, as whoever drives a real pedal has to read it first.
        self.epoch += 1;
        let fork = self.buffer.fork();
        self.replaced.clear();
        // In the order the signal meets them.
        let along = |b: &Block| {
            let part = match fork {
                Some(fork) if b.position < fork.split => 0,
                Some(fork) if b.position >= fork.join => 2,
                _ => 1,
            };
            (part, b.lane, b.position)
        };
        let mut whole: Vec<&Block> = (self.buffer.blocks.iter())
            .filter(|b| b.part_of.is_none())
            .collect();
        whole.sort_by_key(|b| along(b));
        let (second, main): (Vec<u32>, Vec<u32>) = whole
            .iter()
            .map(|b| b.id)
            .partition(|id| paths.second.contains(id));
        let places = arrange(MOST_BLOCKS, main.len(), paths)
            .filter(|_| second.len() == paths.second.len())
            .ok_or(NOT_PATHS)?;
        let lanes = [(0, main, places.main), (1, second, places.second)];
        for (lane, ids, columns) in lanes {
            for (id, column) in ids.into_iter().zip(columns) {
                let blocks = self.buffer.blocks.iter_mut();
                for b in blocks.filter(|b| b.id == id || b.part_of == Some(id)) {
                    (b.lane, b.position) = (lane, column as u8);
                }
            }
        }
        self.buffer.fork = Some(Fork {
            split: places.split as u8,
            join: places.join as u8,
        });
        self.edited = true;
        Ok(())
    }

    fn assign_switch(&mut self, block: u32, number: Option<u8>) -> Result<()> {
        self.assign_bypass(block, number.map(Controller::Footswitch), |c| {
            matches!(c, Controller::Footswitch(_))
        })
    }

    fn assign_midi(&mut self, block: u32, cc: Option<u8>) -> Result<()> {
        self.assign_bypass(block, cc.map(Controller::Midi), |c| {
            matches!(c, Controller::Midi(_))
        })
    }

    fn assign_control(
        &mut self,
        block: u32,
        param: u32,
        controller: Option<Controller>,
    ) -> Result<()> {
        self.check()?;
        let mut params = self.buffer.blocks[self.block_index(block)?].params.iter();
        let control = params
            .find(|p| p.id == param)
            .ok_or("That block has no such control.")?;
        controller.map_or(Ok(()), Controller::check)?;
        let of_this = |a: &Assignment| (a.block, a.param) == (block, Some(param));
        // Another pedal moves it as far as the last one did.
        let mut before = self.buffer.assignments.iter().filter(|a| of_this(a));
        let travel = before.find_map(|a| a.travel.clone());
        let travel = travel.unwrap_or_else(|| Travel::whole(control));
        let new = controller.map(|controller| Assignment {
            block,
            param: Some(param),
            controller,
            travel: (controller != Controller::Snapshots).then_some(travel),
        });
        self.assign(new, of_this);
        self.word_travel(block, param);
        Ok(())
    }

    fn set_travel(&mut self, block: u32, param: u32, end: End, value: f32) -> Result<()> {
        self.check()?;
        let mut params = self.buffer.blocks[self.block_index(block)?].params.iter();
        let control = params
            .find(|p| p.id == param)
            .ok_or("That block has no such control.")?;
        control.check(value)?;
        let mut assigned = self.buffer.assignments.iter_mut();
        let travel = assigned
            .find(|a| (a.block, a.param) == (block, Some(param)))
            .and_then(|a| a.travel.as_mut())
            .ok_or(NO_TRAVEL)?;
        match end {
            End::Min => travel.min = value,
            End::Max => travel.max = value,
        }
        self.edited = true;
        self.word_travel(block, param);
        Ok(())
    }

    fn set_footswitch(&mut self, wanted: Footswitch) -> Result<()> {
        self.check()?;
        let wanted = wanted.checked()?;
        let this = Controller::Footswitch(wanted.number);
        if !self.buffer.assignments.iter().any(|a| a.controller == this) {
            return Err(NOTHING_ON_IT.into());
        }
        let place = usize::from(wanted.number) - 1;
        self.buffer.footswitches[place] = wanted;
        self.edited = true;
        Ok(())
    }

    fn rename(&mut self, name: &str) -> Result<()> {
        self.check()?;
        let name = preset_name(name)?;
        if !self.stored[self.preset].is_saved {
            return Err("Nothing is saved in this slot yet. Save it first, then rename it.".into());
        }
        self.stored[self.preset].name = name.into();
        self.buffer.name = name.into();
        Ok(())
    }

    fn rename_snapshot(&mut self, index: usize, name: &str) -> Result<()> {
        self.check()?;
        let name = snapshot_name(name)?;
        // Also if it is refused, as for the paths.
        self.epoch += 1;
        let snapshot = self.buffer.snapshots.get_mut(index);
        snapshot.ok_or("There is no such snapshot.")?.name = name.into();
        self.edited = true;
        Ok(())
    }

    fn copy_snapshot(&mut self, from: usize, to: usize) -> Result<()> {
        self.check()?;
        self.epoch += 1;
        self.buffer.keep_controls();
        let snapshots = &mut self.buffer.snapshots;
        if from == to || to == self.buffer.snapshot || from.max(to) >= snapshots.len() {
            return Err(NOT_A_COPY.into());
        }
        snapshots[to] = Snapshot {
            name: snapshots[to].name.clone(),
            ..snapshots[from].clone()
        };
        self.edited = true;
        Ok(())
    }

    fn delete_preset(&mut self, index: usize, name: &str) -> Result<()> {
        self.check()?;
        let stored = self.stored.get_mut(index).filter(|p| p.name == name);
        *stored.ok_or(NOT_THAT_ONE)? = empty_slot();
        if index == self.preset {
            self.load(index);
        }
        Ok(())
    }

    fn move_preset(&mut self, going: Move, name: &str) -> Result<()> {
        self.check()?;
        going.check()?;
        if self.stored[going.from].name != name {
            return Err(NOT_THERE.into());
        }
        let before = self.stored.clone();
        for (slot, source) in going.sources() {
            self.stored[slot] = before[source].clone();
        }
        let now = going.now_in(self.preset);
        if now != self.preset {
            self.load(now);
        }
        self.moved = Some(going);
        Ok(())
    }

    fn copy_preset(&mut self, from: usize, to: usize, name: &str) -> Result<()> {
        self.check()?;
        if self.stored[from].name != name {
            return Err(NOT_THAT_COPY.into());
        }
        if !is_unnamed(&self.stored[to].name) || !self.stored[to].blocks.is_empty() {
            return Err(in_use(to, "copied"));
        }
        self.stored[to] = self.stored[from].clone();
        if to == self.preset {
            self.load(to);
        }
        Ok(())
    }

    fn moved(&mut self) -> Option<Move> {
        self.moved.take()
    }

    fn read_settings(&mut self) -> Result<()> {
        Ok(())
    }

    fn set_setting(&mut self, id: u32, value: u8) -> Result<()> {
        self.check()?;
        if !settings::has_choice(id, value) {
            return Err(NOT_A_CHOICE.into());
        }
        self.settings.insert(id, value);
        Ok(())
    }

    fn read_responses(&mut self) -> Result<()> {
        Ok(())
    }

    fn install_responses(&mut self, new: Vec<NewResponse>) -> Result<()> {
        self.check()?;
        for NewResponse { slot, name, .. } in new {
            self.responses.retain(|response| response.slot != slot);
            self.responses.push(Response { slot, name });
        }
        self.responses.sort_by_key(|response| response.slot);
        Ok(())
    }

    fn rename_response(&mut self, slot: u8, was: &str, name: &str) -> Result<()> {
        self.check()?;
        let name = response_name(name)?;
        let mut there = self.responses.iter_mut();
        let response = there.find(|r| r.slot == slot && r.name == was);
        response.ok_or(NOT_THAT_RESPONSE)?.name = name.into();
        Ok(())
    }

    fn delete_response(&mut self, slot: u8, name: &str) -> Result<()> {
        self.check()?;
        let mut there = self.responses.iter();
        let place = there.position(|r| r.slot == slot && r.name == name);
        self.responses.remove(place.ok_or(NOT_THAT_RESPONSE)?);
        Ok(())
    }

    fn set_connected(&mut self, connected: bool) -> Result<()> {
        self.released = !connected;
        Ok(())
    }

    fn before_change(&mut self, turning: Option<Turning>) {
        if !self.history.goes_on(turning, Instant::now()) {
            self.history.begin(Some(self.buffer.clone()));
        }
    }

    fn params_before(&self, block: u32) -> Vec<Param> {
        let blocks = self.history.start().map(|preset| &preset.blocks);
        let block = blocks.and_then(|all| all.iter().find(|b| b.id == block));
        block.map_or_else(Vec::new, |b| b.params.clone())
    }

    fn began_with(&self, block: u32, model: u32) -> bool {
        let began = self.history.before_run(Turning::Model(block));
        let block = began.and_then(|preset| preset.blocks.iter().find(|b| b.id == block));
        let models = self.models.as_ref();
        block.is_some_and(|b| models.is_some_and(|m| m.new_block(model).name == b.name))
    }

    fn as_left(&self, block: u32, model: u32, cab: Option<u32>) -> Option<Vec<Block>> {
        let name = self.models.as_ref()?.new_block(model).name;
        let is_it = |was: &&Vec<Block>| {
            was[0].id == block && was[0].name == name && (was.len() > 1) == cab.is_some()
        };
        self.replaced.iter().find(is_it).cloned()
    }

    fn after_change(&mut self, worked: bool) {
        self.history.end(worked);
        // What was changed back is no change. A slot that nothing was saved in has nothing to compare with.
        let stored = &self.stored[self.preset];
        if self.edited && stored.is_saved && self.aside.is_none() {
            self.edited = self.buffer.differs(stored);
        }
    }

    fn step(&mut self, way: Way) -> Result<()> {
        self.check()?;
        let mut wanted = self.history.next(way).cloned().ok_or(NOTHING_THERE)?;
        // A new name is stored at once, and is no part of this.
        wanted.name.clone_from(&self.buffer.name);
        let was = std::mem::replace(&mut self.buffer, wanted);
        self.history.went(way, was);
        self.edited = self.buffer.differs(&self.stored[self.preset]);
        self.epoch += 1;
        Ok(())
    }

    fn compare(&mut self, saved: bool) -> Result<()> {
        self.check()?;
        if saved == self.aside.is_some() {
            return Ok(());
        }
        if saved && !self.edited {
            return Err(NOT_EDITED.into());
        }
        let stored = &self.stored[self.preset];
        if saved && !stored.is_saved {
            return Err(NOTHING_SAVED.into());
        }
        let mut next = self.aside.take().unwrap_or_else(|| stored.clone());
        next.name.clone_from(&self.buffer.name);
        next.play(self.buffer.snapshot);
        let was = std::mem::replace(&mut self.buffer, next);
        self.aside = saved.then_some(was);
        self.epoch += 1;
        Ok(())
    }

    fn saved(&mut self) -> Result<Saved> {
        let stored = &self.stored[self.preset];
        if !stored.is_saved {
            return Err(NOTHING_SAVED.into());
        }
        Ok(stored.described(self.buffer.snapshot, self.buffer.elsewhere(stored)))
    }

    fn keep_try(&mut self) -> Result<()> {
        self.check()?;
        let playing = &self.buffer;
        let is_it = |kept: &Preset| !kept.differs(playing);
        self.tries.add(playing.clone(), is_it).map(|_| ())
    }

    fn hear_try(&mut self, number: u32) -> Result<()> {
        self.check()?;
        let mut wanted = self.tries.get(number)?.clone();
        // A new name is stored at once, and is no part of this.
        wanted.name.clone_from(&self.buffer.name);
        self.buffer = wanted;
        self.edited = self.buffer.differs(&self.stored[self.preset]);
        self.epoch += 1;
        Ok(())
    }

    fn drop_try(&mut self, number: u32) {
        self.tries.remove(number);
    }

    fn compared_try(&mut self, number: u32) -> Result<Compared> {
        let then = self.tries.get(number)?;
        Ok(Compared {
            now: self
                .buffer
                .described(then.snapshot, then.elsewhere(&self.buffer)),
            then: then.described(then.snapshot, vec![]),
        })
    }

    fn save(&mut self) -> Result<()> {
        self.check()?;
        self.buffer.is_saved = true;
        self.stored[self.preset] = self.buffer.clone();
        self.edited = false;
        self.history.rest();
        Ok(())
    }

    fn save_as(&mut self, to: usize, name: &str) -> Result<()> {
        self.check()?;
        let name = new_name(name)?;
        if !is_unnamed(&self.stored[to].name) || !self.stored[to].blocks.is_empty() {
            return Err(in_use(to, "saved"));
        }
        self.buffer.name = name.into();
        self.buffer.is_saved = true;
        self.stored[to] = self.buffer.clone();
        self.load(to);
        Ok(())
    }

    fn poll(&mut self) -> Result<bool> {
        let Some(action) = self.panel.pop_front() else {
            return Ok(false);
        };
        match action {
            PanelAction::NextPreset => self.load((self.preset + 1) % PRESETS),
            PanelAction::NextSnapshot => {
                let next = (self.buffer.snapshot + 1) % SNAPSHOTS;
                self.buffer.play(next);
            }
        }
        Ok(true)
    }

    fn press_panel(&mut self, action: PanelAction) -> Result<()> {
        self.panel.push_back(action);
        Ok(())
    }
}

/// What is in a slot that holds nothing.
fn empty_slot() -> Preset {
    Preset {
        is_saved: false,
        ..preset("New Preset", 120.0, vec![])
    }
}

/// Give the first preset something for the feet: a switch for its second block, and a
/// pedal for the first control of its last one.
fn assign_some(preset: &mut Preset) {
    let last = preset.blocks.last();
    let moved = last.and_then(|b| b.params.first().map(|param| (b.id, param)));
    let mut assignments: Vec<Assignment> = (preset.blocks.get(1).into_iter())
        .map(|block| Assignment {
            block: block.id,
            param: None,
            controller: Controller::Footswitch(1),
            travel: None,
        })
        .collect();
    assignments.extend(moved.map(|(block, param)| Assignment {
        block,
        param: Some(param.id),
        controller: Controller::Pedal(1),
        travel: Some(Travel::whole(param)),
    }));
    preset.assignments = assignments;
}

/// Swap an invented block for the real model closest to it.
fn make_real(block: &mut Block, models: &Models) {
    if let Some(id) = name_real(block, models) {
        block.params = models.params(id);
    }
}

/// The same, but leave its knobs. Says which model it was.
fn name_real(block: &mut Block, models: &Models) -> Option<&'static str> {
    let id = match block.name.as_str() {
        "Quiet Gate" => "HD2_GateNoiseGate",
        "Soft Squeeze" => "HD2_CompressorRedSqueeze",
        "Green Push" => "HD2_DistScream808",
        "Velvet Fuzz" => "HD2_DistTriangleFuzz",
        "Clean Tweed" => "HD2_AmpTweedBluesNrm",
        "Brit Stack" => "HD2_AmpBritPlexiNrm",
        "1x12 Open" => "HD2_CabMicIr_1x12USDeluxe",
        "4x12 Closed" => "HD2_CabMicIr_4x12Greenback25",
        "Three Band" => "HD2_EQSimple3Band",
        "Slow Chorus" => "HD2_Chorus70sChorus",
        "Tape Echo" => "HD2_DelayTransistorTape",
        "Big Hall" => "HD2_ReverbHall",
        "Sweep Wah" => "HD2_WahUKWah846",
        _ => return None,
    };
    // Another version of HX Edit may not have it.
    block.name = models.name(id)?.into();
    block.based_on = models.based_on(id).map(Into::into);
    block.picture = models.picture(id).map(Into::into);
    block.drawing = models.drawing(id).map(Into::into);
    block.model = Some(id.into());
    Some(id)
}

/// A block that has no place yet: its name, kind and controls.
type Model = (&'static str, Category, Vec<Param>);

/// A preset from its blocks: lane, position, whether it is on, and the model.
fn preset(name: &str, tempo: f32, chain: Vec<(u8, u8, bool, Model)>) -> Preset {
    let enabled: Vec<bool> = chain.iter().map(|(_, _, on, _)| *on).collect();
    let blocks: Vec<Block> = chain
        .into_iter()
        .enumerate()
        .map(
            |(id, (lane, position, enabled, (name, category, mut params)))| {
                for (id, param) in params.iter_mut().enumerate() {
                    param.id = id as u32;
                }
                Block {
                    id: id as u32,
                    part_of: None,
                    lane,
                    position,
                    name: name.into(),
                    based_on: None,
                    model: None,
                    number: None,
                    picture: None,
                    drawing: None,
                    category,
                    enabled,
                    params,
                }
            },
        )
        .collect();
    let snapshots = (1..=SNAPSHOTS)
        .map(|n| Snapshot {
            name: format!("SNAPSHOT {n}"),
            enabled: enabled.clone(),
            has_played: n == 1,
            controls: vec![],
        })
        .collect();
    Preset {
        name: name.into(),
        tempo,
        fork: None,
        blocks,
        snapshots,
        snapshot: 0,
        is_saved: true,
        assignments: vec![],
        footswitches: (1..=FOOTSWITCHES).map(Footswitch::new).collect(),
    }
}

/// Name a preset's snapshots, and say which blocks each one flips.
fn with_snapshots(mut preset: Preset, snapshots: [(&str, &[usize]); SNAPSHOTS]) -> Preset {
    for (slot, (name, flips)) in preset.snapshots.iter_mut().zip(snapshots) {
        slot.name = name.into();
        slot.has_played = true;
        for &i in flips {
            slot.enabled[i] = !slot.enabled[i];
        }
    }
    preset
}

/// A control that is a number.
fn amount(name: &str, value: f32, min: f32, max: f32, step: f32, unit: &str) -> Param {
    Param {
        id: 0,
        name: name.into(),
        value,
        min,
        max,
        step,
        unit: unit.into(),
        options: vec![],
        text: None,
    }
}

/// One that goes from 0 to 10, as on an amp.
fn knob(name: &str, value: f32) -> Param {
    amount(name, value, 0.0, 10.0, 0.1, "")
}

fn mix(value: f32) -> Param {
    amount("Mix", value, 0.0, 100.0, 1.0, "%")
}

fn level(value: f32) -> Param {
    amount("Level", value, -60.0, 12.0, 0.5, "dB")
}

/// A control that is a choice from a few.
fn choice(name: &str, value: usize, options: &[&str]) -> Param {
    Param {
        options: options.iter().map(ToString::to_string).collect(),
        ..amount(name, value as f32, 0.0, (options.len() - 1) as f32, 1.0, "")
    }
}

fn gate() -> Model {
    let params = vec![
        amount("Threshold", -52.0, -96.0, 0.0, 1.0, "dB"),
        amount("Decay", 120.0, 10.0, 1000.0, 10.0, "ms"),
    ];
    ("Quiet Gate", Category::Dynamics, params)
}

fn compressor() -> Model {
    let params = vec![
        knob("Sustain", 4.5),
        knob("Attack", 3.0),
        mix(80.0),
        level(0.0),
    ];
    ("Soft Squeeze", Category::Dynamics, params)
}

fn drive(gain: f32) -> Model {
    let params = vec![knob("Gain", gain), knob("Tone", 5.2), knob("Level", 6.0)];
    ("Green Push", Category::Drive, params)
}

fn fuzz() -> Model {
    let params = vec![
        knob("Fuzz", 7.5),
        knob("Level", 5.5),
        choice("Voice", 0, &["Round", "Sharp"]),
    ];
    ("Velvet Fuzz", Category::Drive, params)
}

fn amp(name: &'static str, gain: f32) -> Model {
    let params = vec![
        knob("Drive", gain),
        knob("Bass", 4.6),
        knob("Mid", 5.8),
        knob("Treble", 5.4),
        knob("Presence", 4.0),
        knob("Master", 6.5),
        knob("Channel Vol", 7.0),
        choice("Bright", 1, &["Off", "On"]),
    ];
    (name, Category::Amp, params)
}

fn cab(name: &'static str) -> Model {
    let params = vec![
        choice("Mic", 0, &["Dynamic", "Ribbon", "Condenser"]),
        knob("Position", 2.5),
        amount("Distance", 2.0, 1.0, 12.0, 0.5, "in"),
        amount("Low Cut", 90.0, 20.0, 500.0, 5.0, "Hz"),
        amount("High Cut", 8000.0, 1000.0, 20000.0, 100.0, "Hz"),
        level(0.0),
    ];
    (name, Category::Cab, params)
}

fn eq() -> Model {
    let params = vec![
        amount("Low", 0.0, -12.0, 12.0, 0.5, "dB"),
        amount("Mid", 2.0, -12.0, 12.0, 0.5, "dB"),
        amount("High", 1.0, -12.0, 12.0, 0.5, "dB"),
    ];
    ("Three Band", Category::Eq, params)
}

fn chorus() -> Model {
    let params = vec![
        knob("Speed", 2.8),
        knob("Depth", 4.5),
        mix(35.0),
        choice("Output", 1, &["Mono", "Stereo"]),
    ];
    ("Slow Chorus", Category::Modulation, params)
}

fn delay(time: f32, wet: f32) -> Model {
    let params = vec![
        amount("Time", time, 20.0, 2000.0, 5.0, "ms"),
        amount("Feedback", 32.0, 0.0, 100.0, 1.0, "%"),
        mix(wet),
        choice("Trails", 1, &["Off", "On"]),
    ];
    ("Tape Echo", Category::Delay, params)
}

fn reverb(decay: f32, wet: f32) -> Model {
    let params = vec![
        amount("Decay", decay, 0.2, 20.0, 0.1, "s"),
        amount("Pre-delay", 20.0, 0.0, 200.0, 5.0, "ms"),
        mix(wet),
        choice("Trails", 1, &["Off", "On"]),
    ];
    ("Big Hall", Category::Reverb, params)
}

fn wah() -> Model {
    let params = vec![knob("Position", 0.0), mix(100.0), level(0.0)];
    ("Sweep Wah", Category::Wah, params)
}

/// The first slots. The others are "New Preset", as on a new pedal.
fn demo_presets() -> Vec<Preset> {
    vec![
        with_snapshots(
            preset(
                "Glass Morning",
                92.0,
                vec![
                    (0, 0, true, compressor()),
                    (0, 1, false, drive(3.0)),
                    (0, 2, true, amp("Clean Tweed", 3.2)),
                    (0, 3, true, cab("1x12 Open")),
                    (0, 4, true, chorus()),
                    (0, 5, true, delay(420.0, 24.0)),
                    (0, 6, true, reverb(3.4, 28.0)),
                ],
            ),
            [
                ("Verse", &[]),
                ("Chorus", &[1]),
                ("Solo", &[1, 4]),
                ("Dry", &[4, 5, 6]),
            ],
        ),
        with_snapshots(
            preset(
                "Brick House",
                138.0,
                vec![
                    (0, 0, true, gate()),
                    (0, 1, true, drive(5.5)),
                    (0, 2, true, amp("Brit Stack", 6.8)),
                    (0, 3, true, cab("4x12 Closed")),
                    (0, 4, true, eq()),
                    (0, 5, false, delay(360.0, 30.0)),
                    (0, 6, false, reverb(1.6, 18.0)),
                ],
            ),
            [
                ("Rhythm", &[]),
                ("Lead", &[5, 6]),
                ("Crunch", &[1]),
                ("Quiet", &[1, 6]),
            ],
        ),
        with_snapshots(
            Preset {
                fork: Some(Fork { split: 2, join: 6 }),
                ..preset(
                    "Two Amps",
                    110.0,
                    vec![
                        (0, 0, true, compressor()),
                        (0, 1, false, drive(4.0)),
                        (0, 2, true, amp("Clean Tweed", 4.0)),
                        (1, 4, true, amp("Brit Stack", 5.0)),
                        (0, 3, true, cab("1x12 Open")),
                        (1, 5, true, cab("4x12 Closed")),
                        (0, 6, true, delay(500.0, 20.0)),
                        (0, 7, true, reverb(2.2, 22.0)),
                    ],
                )
            },
            [
                ("Both", &[]),
                ("Clean", &[3]),
                ("Dirty", &[2]),
                ("Pushed", &[1]),
            ],
        ),
        preset(
            "Velvet Room",
            76.0,
            vec![
                (0, 0, false, wah()),
                (0, 1, true, fuzz()),
                (0, 2, true, amp("Clean Tweed", 4.8)),
                (0, 3, true, cab("1x12 Open")),
                (0, 5, true, reverb(8.0, 42.0)),
            ],
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_run_from_01a_to_32d() {
        let presets = SimulatedPedal::new().presets();
        assert_eq!(presets.len(), 128);
        assert_eq!(presets[0].label, "01A");
        assert_eq!(presets[4].label, "02A");
        assert_eq!(presets[127].label, "32D");
    }

    #[test]
    fn demo_presets_fit_an_xl() {
        for p in demo_presets() {
            assert!(p.blocks.len() <= 8, "{} has too many blocks", p.name);
            let mut places: Vec<_> = p.blocks.iter().map(|b| b.position).collect();
            places.sort_unstable();
            places.dedup();
            assert_eq!(places.len(), p.blocks.len(), "{} overlaps", p.name);
            for param in p.blocks.iter().flat_map(|b| &b.params) {
                param.check(param.value).unwrap();
            }
        }
    }

    #[test]
    fn it_refuses_what_a_pedal_would() {
        let mut pedal = SimulatedPedal::new();
        let block = pedal.state().blocks[0].id;
        for (outcome, wanted) in [
            (pedal.select_preset(PRESETS), "no such preset"),
            (pedal.select_snapshot(99), "no such snapshot"),
            (pedal.set_enabled(77, true), "not in this preset"),
            (pedal.set_param(block, 77, 0.5), "no such control"),
            (pedal.set_tempo(f32::NAN), "Tempo must be between"),
            (pedal.add_block(77, 0, None), "no room there"),
            (
                pedal.delete_preset(1, "Glass Morning"),
                "Another preset is in",
            ),
            (
                pedal.move_preset(
                    Move {
                        from: 1,
                        to: 2,
                        swap: false,
                    },
                    "Glass Morning",
                ),
                "Nothing was moved",
            ),
            (
                pedal.delete_preset(PRESETS, "New Preset"),
                "Another preset is in",
            ),
            (pedal.change_block(77, 0, None), "not in this preset"),
            (pedal.change_block(block, 0, None), "no models to add"),
            (pedal.remove_block(77), "not in this preset"),
            (pedal.move_block(block, 77), "not a place to move it"),
        ] {
            let error = outcome.unwrap_err();
            assert!(error.contains(wanted), "{error:?} should say {wanted:?}");
        }
        let spot = pedal.state().spots[0].id;
        let none = pedal.add_block(spot, 0, None).unwrap_err();
        assert!(none.contains("no models to add"), "{none}");
    }

    #[test]
    fn the_placeholder_can_be_used_without_the_server() {
        let all = serde_json::to_value(Placeholder::new(None)).unwrap();
        assert_eq!(all["presets"].as_array().unwrap().len(), 128);
        assert_eq!(all["state"]["spots"], serde_json::json!([]));
        let stored = all["stored"].as_array().unwrap();
        assert_eq!(stored.len(), 128);
        for (preset, listed) in stored.iter().zip(all["presets"].as_array().unwrap()) {
            assert_eq!(preset["name"], listed["name"]);
            assert_eq!(preset["snapshots"].as_array().unwrap().len(), SNAPSHOTS);
            let blocks = preset["blocks"].as_array().unwrap();
            for snapshot in preset["snapshots"].as_array().unwrap() {
                assert_eq!(snapshot["enabled"].as_array().unwrap().len(), blocks.len());
            }
            for param in blocks.iter().flat_map(|b| b["params"].as_array().unwrap()) {
                assert!(param["text"].is_null(), "only the server could update it");
            }
        }
    }

    /// With the practice set.
    fn with_gear() -> (SimulatedPedal, Arc<Models>) {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
        let models = Arc::new(Models::load(&folder).unwrap());
        (SimulatedPedal::with_models(models.clone()), models)
    }

    /// The number of a model in its first version.
    fn number_of(models: &Models, id: &str) -> u32 {
        let is_it = |n: &u32| models.new_block(*n).model.as_deref() == Some(id);
        (0..5000).find(is_it).unwrap()
    }

    #[test]
    fn a_snapshot_that_never_played_takes_over_what_plays() {
        let mut pedal = SimulatedPedal::new();
        pedal.select_preset(3).unwrap(); // its snapshots have no names of their own
        let on = |pedal: &SimulatedPedal| -> Vec<_> {
            pedal.state().blocks.iter().map(|b| b.enabled).collect()
        };
        pedal.set_enabled(1, false).unwrap();
        let first = on(&pedal);
        pedal.select_snapshot(1).unwrap();
        assert_eq!(on(&pedal), first);
        pedal.set_enabled(1, true).unwrap();
        pedal.select_snapshot(0).unwrap();
        assert_eq!(on(&pedal), first, "from now on each has its own");
        pedal.select_snapshot(1).unwrap();
        assert!(on(&pedal)[1]);
    }

    #[test]
    fn a_preset_is_loaded_in_the_snapshot_it_was_saved_in() {
        let mut pedal = SimulatedPedal::new();
        pedal.select_snapshot(2).unwrap();
        pedal.save().unwrap();
        pedal.select_snapshot(1).unwrap();
        pedal.select_preset(0).unwrap();
        assert_eq!(pedal.state().snapshot, 2);
        assert_eq!(pedal.saved().unwrap().snapshot, 2);
    }

    #[test]
    fn each_snapshot_has_its_own_value_of_a_control_it_moves() {
        let mut pedal = SimulatedPedal::new();
        pedal
            .assign_control(0, 0, Some(Controller::Snapshots))
            .unwrap();
        let value = |pedal: &SimulatedPedal| pedal.state().blocks[0].params[0].value;
        let first = value(&pedal);
        pedal.select_snapshot(1).unwrap();
        pedal.set_param(0, 0, 9.0).unwrap();
        pedal.set_param(0, 1, 8.0).unwrap();
        pedal.select_snapshot(0).unwrap();
        assert_eq!(value(&pedal), first);
        let other = pedal.state().blocks[0].params[1].value;
        assert_eq!(other, 8.0, "nothing moves that one");
        pedal.select_snapshot(1).unwrap();
        assert_eq!(value(&pedal), 9.0);
    }

    #[test]
    fn some_new_blocks_come_with_a_switch_and_a_pedal() {
        let (mut pedal, models) = with_gear();
        pedal.select_preset(9).unwrap();
        for (id, is_on, number) in [
            ("HD2_PitchPitchWham", false, Some(1)),
            ("HD2_WahUKWah846", false, Some(1)),
            ("HD2_WahTeardrop310", false, Some(1)),
            ("HD2_VolPanVol", true, Some(2)),
            ("HD2_VolPanGain", true, None),
        ] {
            let spot = pedal.state().spots[0].id;
            pedal.add_block(spot, number_of(&models, id), None).unwrap();
            let state = pedal.state();
            assert_eq!(state.blocks[0].enabled, is_on, "{id}");
            assert_eq!(state.footswitches, [Footswitch::new(8)], "{id}");
            let by: Vec<_> = state.assignments.iter().map(|a| a.controller).collect();
            let pedals = number.map(Controller::Pedal);
            let expected: Vec<_> = [Controller::Footswitch(8)]
                .into_iter()
                .chain(pedals)
                .collect();
            assert_eq!(by, expected, "{id}");
            pedal.remove_block(state.blocks[0].id).unwrap();
            assert!(pedal.state().footswitches.is_empty(), "{id}");
        }
        let spot = pedal.state().spots[0].id;
        let drive = number_of(&models, "HD2_DistScream808");
        pedal.add_block(spot, drive, None).unwrap();
        assert!(pedal.state().blocks[0].enabled && pedal.state().assignments.is_empty());
    }

    #[test]
    fn a_block_that_is_changed_for_another_is_on() {
        let (mut pedal, models) = with_gear();
        assert!(!pedal.state().blocks[1].enabled);
        let other = number_of(&models, "HD2_DelaySimpleDelay");
        pedal.change_block(1, other, None).unwrap();
        assert!(pedal.state().blocks[1].enabled);
    }

    #[test]
    fn a_slot_nothing_was_saved_in_has_no_name_to_change() {
        let mut pedal = SimulatedPedal::new();
        pedal.select_preset(9).unwrap();
        assert!(pedal.saved().unwrap_err().contains("no saved version"));
        let refused = pedal.rename("Mine").unwrap_err();
        assert!(refused.contains("Save it first"), "{refused}");
        pedal.save().unwrap();
        pedal.rename("Mine").unwrap();
        assert_eq!(pedal.presets()[9].name, "Mine");
        assert!(pedal.saved().is_ok());
    }

    #[test]
    fn when_it_is_only_to_be_looked_at_it_refuses_every_change() {
        let mut pedal = SimulatedPedal::new().read_only(true);
        let before = (pedal.state(), pedal.presets());
        assert!(before.0.read_only);
        let gone = |swap| Move {
            from: 0,
            to: 1,
            swap,
        };
        let none = Footswitch::new(1);
        for refused in [
            pedal.select_preset(1),
            pedal.select_snapshot(1),
            pedal.set_enabled(0, false),
            pedal.set_param(0, 0, 1.0),
            pedal.set_tempo(99.0),
            pedal.add_block(before.0.spots[0].id, 1, None),
            pedal.change_block(0, 1, None),
            pedal.remove_block(0),
            pedal.move_block(0, 1),
            pedal.set_paths(&Paths::default()),
            pedal.assign_switch(0, Some(2)),
            pedal.assign_midi(0, Some(2)),
            pedal.assign_control(0, 0, None),
            pedal.set_travel(0, 0, End::Min, 0.0),
            pedal.set_footswitch(none),
            pedal.rename("Other"),
            pedal.rename_snapshot(0, "Other"),
            pedal.copy_snapshot(0, 1),
            pedal.delete_preset(0, "Glass Morning"),
            pedal.move_preset(gone(true), "Glass Morning"),
            pedal.copy_preset(0, 9, "Glass Morning"),
            pedal.save(),
            pedal.save_as(9, "Other"),
            pedal.step(Way::Back),
            pedal.compare(true),
            pedal.set_setting(1, 1),
            pedal.install_responses(vec![]),
            pedal.rename_response(0, "Big Room 4x12", "Other"),
            pedal.delete_response(0, "Big Room 4x12"),
        ] {
            assert_eq!(refused.unwrap_err(), LOOK_ONLY);
        }
        assert_eq!((pedal.state(), pedal.presets()), before);
        // Somebody at the pedal can still use it, and it can be let go of.
        pedal.press_panel(PanelAction::NextPreset).unwrap();
        assert!(pedal.poll().unwrap());
        assert_eq!(pedal.state().preset, 1);
        pedal.set_connected(false).unwrap();
    }

    #[test]
    fn a_snapshot_is_renamed_and_copied() {
        let mut pedal = SimulatedPedal::new();
        pedal.rename_snapshot(1, " Loud ").unwrap();
        assert_eq!(pedal.state().snapshots[1], "Loud");
        pedal.copy_snapshot(0, 1).unwrap();
        let on = |pedal: &SimulatedPedal| -> Vec<_> {
            pedal.state().blocks.iter().map(|b| b.enabled).collect()
        };
        let first = on(&pedal);
        pedal.select_snapshot(1).unwrap();
        assert_eq!(on(&pedal), first);
        assert_eq!(pedal.state().snapshots[1], "Loud", "it keeps its name");
        assert!(pedal.state().edited);

        assert!(pedal.rename_snapshot(4, "Other").is_err());
        assert!(pedal.rename_snapshot(0, "Eleven char").is_err());
        for (from, to) in [(0, 0), (0, 1), (0, 4), (4, 0)] {
            assert!(pedal.copy_snapshot(from, to).is_err(), "{from} to {to}");
        }
    }

    #[test]
    fn removing_a_block_leaves_the_others_switches_alone() {
        let mut pedal = SimulatedPedal::new();
        let on = |pedal: &SimulatedPedal| -> Vec<_> {
            let blocks = pedal.state().blocks;
            blocks.iter().map(|b| (b.id, b.enabled)).collect()
        };
        let before: Vec<_> = (0..4)
            .map(|s| {
                pedal.select_snapshot(s).unwrap();
                on(&pedal)
            })
            .collect();
        let epoch = pedal.state().epoch;
        pedal.remove_block(1).unwrap();
        assert!(pedal.state().edited && pedal.state().epoch > epoch);
        assert!(pedal.state().spots.iter().any(|s| s.position == 1));
        for (snapshot, mut expected) in before.into_iter().enumerate() {
            pedal.select_snapshot(snapshot).unwrap();
            expected.retain(|(id, _)| *id != 1);
            assert_eq!(on(&pedal), expected);
        }
        assert!(pedal.remove_block(1).is_err());
    }

    #[test]
    fn a_moved_block_shifts_the_ones_between() {
        let order = |pedal: &SimulatedPedal| -> Vec<_> {
            let mut blocks = pedal.state().blocks;
            blocks.sort_by_key(|b| (b.lane, b.position));
            blocks.iter().map(|b| b.id).collect()
        };
        let mut pedal = SimulatedPedal::new();
        let epoch = pedal.state().epoch;
        pedal.move_block(1, 4).unwrap();
        assert_eq!(order(&pedal), [0, 2, 3, 4, 1, 5, 6]);
        assert!(pedal.state().edited && pedal.state().epoch > epoch);
        assert!(!pedal.state().blocks[1].enabled, "still off");
        pedal.move_block(1, 2).unwrap();
        assert_eq!(order(&pedal), [0, 1, 2, 3, 4, 5, 6]);
        let end = pedal.state().spots[0].id;
        pedal.move_block(0, end).unwrap();
        assert_eq!(order(&pedal), [1, 2, 3, 4, 5, 6, 0]);

        // From one path to the other, the two change places.
        pedal.select_preset(2).unwrap();
        pedal.move_block(0, 3).unwrap();
        assert_eq!(order(&pedal), [3, 1, 2, 4, 6, 7, 0, 5]);

        // So do they where a path parts on the way, as on the real pedal: nobody else gets in or out of that part.
        pedal.select_preset(2).unwrap();
        let places = |pedal: &SimulatedPedal| -> Vec<_> {
            let blocks = pedal.state().blocks;
            blocks.iter().map(|b| (b.lane, b.position)).collect()
        };
        let Fork { split, join } = pedal.state().fork.unwrap();
        let mut expected = places(&pedal);
        let first = expected.iter().position(|p| p.0 == 0 && p.1 < split);
        let last = expected.iter().rposition(|p| p.0 == 0 && p.1 >= join);
        let (first, last) = (first.unwrap(), last.unwrap());
        expected.swap(first, last);
        let id = |place: usize| pedal.state().blocks[place].id;
        let (moving, to) = (id(first), id(last));
        pedal.move_block(moving, to).unwrap();
        assert_eq!(places(&pedal), expected);

        let before = pedal.state();
        for (block, to) in [(0, 0), (0, 99), (99, 0)] {
            assert!(pedal.move_block(block, to).is_err());
        }
        assert_eq!(pedal.state(), before);
    }

    #[test]
    fn blocks_are_divided_over_two_paths_and_back() {
        let mut pedal = SimulatedPedal::new();
        let order = |pedal: &SimulatedPedal, lane: u8| -> Vec<u32> {
            let mut blocks = pedal.state().blocks;
            blocks.retain(|b| b.lane == lane);
            blocks.sort_by_key(|b| b.position);
            blocks.iter().map(|b| b.id).collect()
        };
        assert_eq!(pedal.state().fork, None);
        let paths = |second: &[u32], split, join| Paths {
            second: second.to_vec(),
            split,
            join,
        };
        let epoch = pedal.state().epoch;
        pedal.set_paths(&paths(&[3, 4], 2, 3)).unwrap();
        let state = pedal.state();
        assert!(state.edited && state.epoch > epoch);
        assert_eq!(order(&pedal, 0), [0, 1, 2, 5, 6]);
        assert_eq!(order(&pedal, 1), [3, 4]);
        let fork = state.fork.unwrap();
        let at = |id: u32| {
            let block = state.blocks.iter().find(|b| b.id == id).unwrap();
            block.position
        };
        assert!(at(1) < fork.split && fork.split <= at(2));
        assert!(at(2) < fork.join && fork.join <= at(5));
        assert!(fork.split <= at(3) && at(4) < fork.join);
        assert!(state.spots.iter().filter(|s| s.lane == 1).all(|s| {
            (fork.split..fork.join).contains(&s.position) && ![at(3), at(4)].contains(&s.position)
        }));

        for refused in [
            paths(&[3], 3, 2),
            paths(&[3], 0, 7),
            paths(&[99], 0, 1),
            paths(&[3, 3], 0, 1),
        ] {
            assert!(pedal.set_paths(&refused).is_err(), "{refused:?}");
        }
        let epoch = pedal.state().epoch;
        assert!(epoch > state.epoch, "as on the real one");
        assert_eq!(pedal.state(), State { epoch, ..state });

        pedal.set_paths(&Paths::default()).unwrap();
        assert_eq!(pedal.state().fork, None);
        assert_eq!(order(&pedal, 0), [0, 1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn every_way_to_divide_the_blocks_fits() {
        for all in 1..=MOST_BLOCKS {
            for second in 0..=all {
                let main = all - second;
                for split in 0..=main {
                    for join in split..=main {
                        let paths = Paths {
                            second: vec![0; second],
                            split,
                            join,
                        };
                        let places = arrange(MOST_BLOCKS, main, &paths).unwrap();
                        assert!(places.main.is_sorted_by(|a, b| a < b));
                        let of_main = |column| places.main.contains(column);
                        assert!(!places.second.iter().any(of_main), "{paths:?}");
                        assert!(places.main.iter().all(|column| *column < MOST_BLOCKS));
                        if second == 0 {
                            continue;
                        }
                        let between = places.split..places.join;
                        assert!(places.second.iter().all(|c| between.contains(c)));
                        assert!(places.join <= MOST_BLOCKS);
                        for (place, column) in places.main.iter().enumerate() {
                            let is_between = (split..join).contains(&place);
                            assert_eq!(between.contains(column), is_between, "{paths:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_new_name_is_kept_without_saving_the_sound() {
        let mut pedal = SimulatedPedal::new();
        pedal.set_param(0, 0, 9.0).unwrap();
        pedal.rename(" Morning ").unwrap();
        assert_eq!(pedal.presets()[0].name, "Morning");
        assert!(pedal.state().edited);
        assert!(pedal.rename("").is_err());
        pedal.save().unwrap();
        assert_eq!(pedal.presets()[0].name, "Morning");
    }

    #[test]
    fn a_step_back_brings_back_the_blocks_and_the_snapshot_but_not_the_name() {
        let mut pedal = SimulatedPedal::new();
        let before = pedal.state();
        pedal.before_change(None);
        pedal.remove_block(0).unwrap();
        pedal.after_change(true);
        pedal.select_snapshot(2).unwrap();
        pedal.rename("Other").unwrap();
        pedal.step(Way::Back).unwrap();
        let after = pedal.state();
        assert_eq!((&after.blocks, after.snapshot), (&before.blocks, 0));
        assert!(!after.edited && after.epoch > before.epoch);
        assert_eq!(pedal.presets()[0].name, "Other");
        assert!(pedal.step(Way::Back).is_err());
        pedal.step(Way::Forth).unwrap();
        assert_eq!(pedal.state().snapshot, 2);
        assert!(pedal.state().blocks.len() < before.blocks.len());
        pedal.select_preset(1).unwrap();
        assert!(!pedal.state().can_undo, "it was another preset");
    }

    #[test]
    fn bad_values_are_refused_and_change_nothing() {
        let mut pedal = SimulatedPedal::new();
        let before = pedal.state();
        assert!(pedal.set_param(0, 0, 10.5).is_err());
        assert!(pedal.set_param(0, 0, f32::NAN).is_err());
        assert!(pedal.set_param(0, 99, 1.0).is_err());
        assert!(pedal.set_param(99, 0, 1.0).is_err());
        assert!(pedal.set_param(3, 0, 0.5).is_err(), "half a microphone");
        assert!(pedal.set_enabled(99, true).is_err());
        assert!(pedal.set_tempo(500.0).is_err());
        assert!(pedal.select_preset(128).is_err());
        assert!(pedal.select_snapshot(4).is_err());
        assert_eq!(pedal.state(), before);
    }
}
