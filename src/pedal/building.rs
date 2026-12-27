//! Putting together a preset from a file that only describes it.
//!
//! It is done the way a person would: load an empty slot, add each block, turn
//! its knobs, and save. The pedal does not take a whole preset made elsewhere.

use hx_proto::Preset;
use hx_proto::msgpack::Value;
use hx_proto::preset::Kind;

use super::changes::rebuild;
use super::layout::{fork_of, set_fork};
use super::link::Link;
use super::values::{Knob, SECOND_HALF, in_kind, stored_value};
use crate::device::{Result, slot_label};
use crate::edits::differs;
use crate::files::{Chosen, Placed, Recipe};

/// Make this preset in a slot, in place of what is there. What is playing is
/// lost, and the new preset plays after. The outer error is the pedal's, the
/// inner one is for people.
pub(super) fn build(
    link: &mut Link,
    index: usize,
    name: &str,
    recipe: &Recipe,
) -> hx_usb::Result<Result<()>> {
    let label = slot_label(index);
    link.store(index, name, None)?;
    link.load_preset(index)?;
    let empty = link.loaded_preset()?;
    if empty.blocks().next().is_some() {
        return Ok(Err(format!("The pedal did not empty {label}.")));
    }
    let mut placed: Vec<(usize, &Placed)> = vec![];
    for block in &recipe.blocks {
        let Some(slot) = place_of(&empty, block) else {
            return Ok(Err(format!("{name} has a block where the pedal has none.")));
        };
        let models = (
            Some(block.model.number),
            block.cab.as_ref().map(|c| c.number),
        );
        if let Err(problem) = rebuild(link, slot, (None, None), models)? {
            return Ok(Err(problem));
        }
        placed.push((slot, block));
    }
    if let Some(fork) = recipe.fork {
        let mut divided = link.loaded_preset()?;
        if let Err(problem) = set_fork(&mut divided, Some(fork)) {
            return Ok(Err(problem));
        }
        link.write_playing(&divided)?;
        if fork_of(&link.loaded_preset()?) != fork_of(&divided) {
            return Ok(Err(format!(
                "The pedal did not take the two paths of {name}."
            )));
        }
    }
    // Which kind of number each knob holds is only known once it is there.
    let started = link.loaded_preset()?;
    for (slot, block) in &placed {
        for (knob, value) in knobs_of(*slot, block) {
            let Some(stored) = stored_value(&started, knob) else {
                return Ok(Err(format!("{name} has a control the pedal does not.")));
            };
            match in_kind(stored, value) {
                Some(value) if value != *stored => link.turn_knob(knob, value)?,
                _ => {}
            }
        }
        if !block.enabled {
            link.switch_block(*slot as u32, false)?;
        }
    }
    if let Some(bpm) = recipe.tempo {
        link.set_tempo(bpm)?;
    }
    let playing = link.loaded_preset()?;
    if !placed
        .iter()
        .all(|(slot, block)| holds(&playing, *slot, block))
    {
        return Ok(Err(format!(
            "The pedal did not take every setting of {name}, so it was not saved."
        )));
    }
    link.save_playing(index, name)?;
    Ok(match link.stored_preset(index)? {
        Some(stored) if !differs(&playing, &stored) => Ok(()),
        _ => Err(format!("{label} was not saved as it was put together.")),
    })
}

/// The slot of a preset a block of a file goes in. `None` if it is past the end
/// of its row, where the numbers go on into the wiring and the other row.
fn place_of(preset: &Preset, block: &Placed) -> Option<usize> {
    if block.branch > 1 {
        return None;
    }
    let layout = preset.layout();
    let first = layout.slot_of(0, block.branch, 0)?;
    let slot = layout.slot_of(0, block.branch, block.column)?;
    let mut row = preset.slots.get(first..=slot)?.iter();
    row.all(|s| matches!(s.kind, Kind::Block | Kind::Empty))
        .then_some(slot)
}

/// Every control a block of a file sets.
fn knobs_of(slot: usize, block: &Placed) -> impl Iterator<Item = (Knob, f32)> + '_ {
    let half = move |chosen: &'_ Chosen, half: u32| {
        let values = chosen.values.clone().into_iter();
        values.map(move |(index, value)| {
            let knob = Knob::new(slot as u32 + half * SECOND_HALF, index as u32);
            (knob, value)
        })
    };
    let cab = block.cab.iter().flat_map(move |cab| half(cab, 1));
    half(&block.model, 0).chain(cab)
}

/// Whether a block came out as the file says.
fn holds(preset: &Preset, slot: usize, block: &Placed) -> bool {
    preset.slots[slot].enabled == block.enabled
        && knobs_of(slot, block).all(|(knob, value)| {
            stored_value(preset, knob).is_some_and(|stored| match in_kind(stored, value) {
                Some(Value::Int(wanted)) => stored.as_i64() == Some(wanted),
                wanted => wanted.as_ref() == Some(stored),
            })
        })
}
