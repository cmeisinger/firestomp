//! Every block that the app can add, as it is when it was just added, for an app that changes presets while the server
//! is away.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::assignments::{Assignment, Controller, Travel};
use crate::device::Block;
use crate::models::Models;
use crate::sim::{ITS_SWITCH, given};

/// Goes up when an app would no longer understand what is in it.
const FORMAT: u8 = 1;

/// All of them, by the pedal's own numbers, which the ways to add a model have too.
#[derive(Debug, Serialize)]
pub struct NewBlocks {
    format: u8,
    blocks: BTreeMap<u32, NewBlock>,
}

/// One of them, and what the pedal gives it by itself.
#[derive(Debug, Serialize)]
struct NewBlock {
    block: Block,
    /// Whether it begins switched on.
    is_on: bool,
    /// For a block with the number 0, as nobody knows yet which one it gets.
    assignments: Vec<Assignment>,
}

impl NewBlocks {
    /// Whatever the list offers to add, and the cabs that come with its amps.
    pub fn of(models: &Models) -> Self {
        let choices = models.list().iter().flat_map(|listed| &listed.choices);
        let numbers = choices.flat_map(|choice| [Some(choice.model), choice.cab]);
        let blocks = numbers.flatten().map(|n| (n, NewBlock::of(models, n)));
        Self {
            format: FORMAT,
            blocks: blocks.collect(),
        }
    }
}

impl NewBlock {
    fn of(models: &Models, number: u32) -> Self {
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
        Self {
            is_on: given.is_none_or(|g| g.is_on),
            assignments: switch.into_iter().chain(moved).collect(),
            block,
        }
    }
}
