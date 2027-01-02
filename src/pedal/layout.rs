//! Which blocks a preset has, where they are, and where there is room for more.

use std::ops::Range;

use hx_proto::Preset;
use hx_proto::msgpack::Value;
use hx_proto::preset::{Kind, Layout};

use super::values::SECOND_HALF;
use crate::device::{Block, Fork, NOT_PATHS, Paths, Result, Spot, arrange, gaps};
use crate::models::Models;
use crate::xl::MOST_BLOCKS;

/// Where a preset keeps the slots of its first path. An XL has no other.
const SLOTS: [i64; 2] = [0, 22];
/// In a split or a join: whether there is a second path. It was so in all 128
/// presets of a real XL.
const IN_USE: [i64; 2] = [20, 18];

/// How many columns an XL has, and the slot of the first one on each path.
const COLUMNS: u8 = 8;
const FIRST: [u32; 2] = [1, 11];

/// The slot of a place, as the app numbers places. `None` if an XL has no such place.
pub(super) fn slot_at(lane: u8, position: u8) -> Option<u32> {
    let column = position / 2;
    let first = FIRST.get(usize::from(lane))?;
    (position.is_multiple_of(2) && column < COLUMNS).then(|| first + u32::from(column))
}

/// Whether anything is in a preset.
pub fn has_blocks(preset: &Preset) -> bool {
    let layout = preset.layout();
    let mut slots = layout.paths.iter().flat_map(|wiring| {
        let lanes = wiring.lanes.iter().flat_map(|lane| &lane.blocks);
        wiring.head.iter().chain(lanes).chain(&wiring.tail)
    });
    slots.any(|&slot| preset.slots[slot].model.is_some())
}

/// A preset's blocks, in the order the signal meets them.
pub fn blocks_of(preset: &Preset, models: &Models) -> Vec<Block> {
    let layout = preset.layout();
    let mut blocks = vec![];
    for (path, wiring) in layout.paths.iter().enumerate() {
        let lanes = wiring.lanes.iter().flat_map(|lane| &lane.blocks);
        for &slot in wiring.head.iter().chain(lanes).chain(&wiring.tail) {
            let Some((branch, column)) = layout.position_of(path, slot) else {
                continue;
            };
            let place = &preset.slots[slot];
            let halves = [
                (place.model, &place.values, 0),
                (place.paired, &place.paired_values, 1),
            ];
            for (model, values, half) in halves {
                let Some(model) = model else { continue };
                blocks.push(Block {
                    id: slot as u32 + half * SECOND_HALF,
                    part_of: (half > 0).then_some(slot as u32),
                    lane: (path * 2 + branch) as u8,
                    position: (column * 2) as u8 + half as u8,
                    enabled: place.enabled,
                    ..models.block(model, values)
                });
            }
        }
    }
    blocks
}

/// Runs of places with no parallel path starting or ending in between, and the
/// path each is in. An unused parallel path is left out: the pedal would join it
/// on in a place nobody chose.
pub(super) fn stretches(preset: &Preset) -> Vec<(usize, Range<usize>)> {
    let mut stretches = vec![];
    for (path, wiring) in preset.layout().paths.iter().enumerate() {
        let (Some(input), Some(output)) = (wiring.input, wiring.output) else {
            continue;
        };
        let mut start = input + 1;
        let mut beside = 0..0;
        for lane in &wiring.lanes {
            let first = lane.span.start;
            if lane.branch == 0 {
                stretches.push((path, start..first));
                // While the app builds a second path, its first lane can begin before the row does.
                beside = first.saturating_sub(start)..lane.span.end.saturating_sub(start);
                start = lane.span.end;
                stretches.push((path, lane.span.clone()));
            } else {
                // Its row goes on, but nothing can be there before the split or after the join.
                stretches.push((path, first + beside.start..first + beside.end));
            }
        }
        stretches.push((path, start..output));
    }
    stretches
}

/// Whether the other path has a block in the same column. The pedal has room for
/// one of the two: in all 20 presets of a real XL with two paths, no column has
/// both, and it did not show the second of a pair the app had made.
fn is_beside_block(preset: &Preset, layout: &Layout, path: usize, slot: usize) -> bool {
    let place = layout.position_of(path, slot);
    let across = place.and_then(|(branch, column)| layout.slot_of(path, 1 - branch, column));
    across.is_some_and(|slot| preset.slots[slot].model.is_some())
}

/// Move a block within a stretch, and the ones in between up. Columns where the
/// other path has a block are passed over.
pub(super) fn shift(preset: &mut Preset, path: usize, from: usize, to: usize) -> bool {
    let layout = preset.layout();
    let mut steps: Vec<usize> = (from.min(to)..=from.max(to))
        .filter(|s| [from, to].contains(s) || !is_beside_block(preset, &layout, path, *s))
        .collect();
    if from > to {
        steps.reverse();
    }
    steps
        .windows(2)
        .all(|pair| preset.swap_slots(pair[0], pair[1]))
}

/// Where blocks can be added. A gap that a parallel path starts or ends in is
/// two gaps, because the sides sound different.
pub fn spots_of(preset: &Preset) -> Vec<Spot> {
    if preset.blocks().count() >= MOST_BLOCKS {
        return vec![];
    }
    let layout = preset.layout();
    let mut spots = vec![];
    for (path, stretch) in stretches(preset) {
        let empty = |slot: usize| preset.slots[slot].kind == Kind::Empty;
        let stretch =
            stretch.filter(|s| !(empty(*s) && is_beside_block(preset, &layout, path, *s)));
        for slot in gaps(stretch.map(|slot| (slot, empty(slot)))) {
            if let Some((branch, column)) = layout.position_of(path, slot) {
                spots.push(Spot {
                    id: slot as u32,
                    lane: (path * 2 + branch) as u8,
                    position: (column * 2) as u8,
                });
            }
        }
    }
    spots
}

/// Where the two paths part and meet again, if both have something on them.
pub fn fork_of(preset: &Preset) -> Option<Fork> {
    let layout = preset.layout();
    let path = layout.paths.first()?;
    let span = &path.lanes.first()?.span;
    let position = |slot: usize| Some(((slot.checked_sub(path.input? + 1)?) * 2) as u8);
    Some(Fork {
        split: position(span.start)?,
        join: position(span.end)?,
    })
}

/// Move blocks from these slots to those, all at once. False if there is no such slot.
pub(super) fn move_all(preset: &mut Preset, mut moves: Vec<(usize, usize)>) -> bool {
    for done in 0..moves.len() {
        let (from, to) = moves[done];
        if from == to {
            continue;
        }
        if !preset.swap_slots(from, to) {
            return false;
        }
        // Whatever was there is now where this one came from.
        for (place, _) in &mut moves[done + 1..] {
            if *place == to {
                *place = from;
            }
        }
    }
    true
}

/// Divide a preset's blocks over two paths, or put them all on one. A block
/// takes its settings, snapshots, footswitches and pedals along.
pub(super) fn divide(preset: &mut Preset, paths: &Paths) -> Result<()> {
    let layout = preset.layout();
    let path = layout.paths.first().ok_or(NOT_PATHS)?;
    let (Some(input), Some(output), Some(split)) = (path.input, path.output, path.split) else {
        return Err(NOT_PATHS.into());
    };
    let beside = path.lanes.iter().flat_map(|lane| &lane.blocks);
    let in_order = path.head.iter().chain(beside).chain(&path.tail).copied();
    let (second, main): (Vec<usize>, Vec<usize>) =
        in_order.partition(|slot| paths.second.contains(&(*slot as u32)));
    let places = arrange(output - input - 1, main.len(), paths)
        .filter(|_| second.len() == paths.second.len())
        .ok_or(NOT_PATHS)?;
    let first = input + 1;
    let main = main
        .into_iter()
        .zip(places.main.iter().map(|column| first + column));
    let second = second
        .into_iter()
        .zip(places.second.iter().map(|column| split + 1 + column));
    if !move_all(preset, main.chain(second).collect()) {
        return Err(NOT_PATHS.into());
    }
    let fork = (!paths.second.is_empty()).then_some((places.split, places.join));
    set_fork(preset, fork)
}

/// Say between which columns there is a second path. The pedal has zeros for none.
pub(super) fn set_fork(preset: &mut Preset, fork: Option<(usize, usize)>) -> Result<()> {
    let layout = preset.layout();
    let path = layout.paths.first().ok_or(NOT_PATHS)?;
    let (Some(input), Some(split), Some(join)) = (path.input, path.split, path.join) else {
        return Err(NOT_PATHS.into());
    };
    let before = |column: usize| input + 1 + column;
    let (from, to) = fork.map_or((0, 0), |(from, to)| (before(from), before(to)));
    let mut is_set = preset.set_attach(split, from) && preset.set_attach(join, to);
    for slot in [split, join] {
        let slots = preset.tone.at_mut(&SLOTS);
        let in_use = match slots {
            Some(Value::Array(slots)) => slots.get_mut(slot).and_then(|s| s.at_mut(&IN_USE)),
            _ => None,
        };
        is_set &= in_use.is_some();
        if let Some(in_use) = in_use {
            *in_use = Value::Bool(fork.is_some());
        }
    }
    is_set.then_some(()).ok_or_else(|| NOT_PATHS.into())
}
