//! Every block that the app can add, as it is when it was just added, for an app that changes presets while the server
//! is away.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use crate::assignments::{Assignment, Controller, Travel};
use crate::device::Block;
use crate::models::Models;
use crate::sim::{ITS_SWITCH, given};
use crate::ways::Way;

/// Goes up when an app would no longer understand what is in it.
const FORMAT: u8 = 1;

/// All of them, by the pedal's own numbers, which the ways to add a model have too.
#[derive(Debug, Serialize)]
pub struct NewBlocks {
    format: u8,
    blocks: BTreeMap<u32, NewBlock>,
    /// How values are written. Most knobs share a few ways.
    ways: Vec<Way>,
}

/// One of them, and what the pedal gives it by itself.
#[derive(Debug, Serialize)]
struct NewBlock {
    block: Block,
    /// Whether it begins switched on.
    is_on: bool,
    /// For a block with the number 0, as nobody knows yet which one it gets.
    assignments: Vec<Assignment>,
    /// For each knob of the block, its place in the list of ways.
    ways: Vec<Option<usize>>,
}

/// Ways to write values, each of them once.
#[derive(Default)]
struct Shared {
    list: Vec<Way>,
    /// Where each of them is in the list, by what it looks like in the answer.
    places: HashMap<String, usize>,
}

impl Shared {
    /// Where this one is in the list. A new one goes to the end.
    fn place(&mut self, way: Way) -> Option<usize> {
        let looks = serde_json::to_string(&way).ok()?;
        let place = *self.places.entry(looks).or_insert(self.list.len());
        if place == self.list.len() {
            self.list.push(way);
        }
        Some(place)
    }
}

impl NewBlocks {
    /// Whatever the list offers to add, and the cabs that come with its amps.
    pub fn of(models: &Models) -> Self {
        let choices = models.list().iter().flat_map(|listed| &listed.choices);
        let numbers = choices.flat_map(|choice| [Some(choice.model), choice.cab]);
        let mut ways = Shared::default();
        let blocks = numbers
            .flatten()
            .map(|n| (n, NewBlock::of(models, n, &mut ways)))
            .collect();
        Self {
            format: FORMAT,
            blocks,
            ways: ways.list,
        }
    }
}

/// What a real XL switches and moves a new block with by itself, as far as anybody has seen.
pub fn assignments_given(models: &Models, number: u32) -> Vec<Assignment> {
    NewBlock::of(models, number, &mut Shared::default()).assignments
}

impl NewBlock {
    /// `known` are the ways to write values so far, and gets what is new.
    fn of(models: &Models, number: u32, known: &mut Shared) -> Self {
        let block = models.new_block(number);
        let id = block.model.clone().unwrap_or_default();
        let given = given(&id);
        let switch = given.map(|_| Assignment {
            block: 0,
            param: None,
            controller: Controller::Footswitch(ITS_SWITCH),
            travel: None,
        });
        let moved = given.and_then(|g| g.pedal).and_then(|(pedal, name)| {
            let param = block.params.iter().find(|p| p.name == name)?;
            let text = |value| models.text(&id, param.id, value);
            Some(Assignment {
                block: 0,
                param: Some(param.id),
                controller: Controller::Pedal(pedal),
                travel: Some(Travel {
                    min_text: text(param.min),
                    max_text: text(param.max),
                    ..Travel::whole(param)
                }),
            })
        });
        let ways = block.params.iter().map(|param| {
            let way = models.way(&id, param.id)?;
            known.place(way)
        });
        Self {
            ways: ways.collect(),
            is_on: given.is_none_or(|g| g.is_on),
            assignments: switch.into_iter().chain(moved).collect(),
            block,
        }
    }
}
