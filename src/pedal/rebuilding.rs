//! Having the pedal build a preset with other blocks, for an edit that a phone made without it.
//!
//! The pedal does not take a block that was made elsewhere. So it builds the preset itself, in a blank slot that plays
//! meanwhile. Nothing is stored there, and what played before is loaded again at the end.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use hx_proto::Preset;
use hx_usb::Error;

use super::TOO_MUCH;
use super::changes::{Pair, rebuild};
use super::description::{ASSIGNED, Block, Description, Unfit, never_played};
use super::layout::{fork_of, has_blocks, move_all, set_fork, slot_at};
use super::link::Link;
use super::values::SECOND_HALF;
use crate::device::{Fork, slot_label};
use crate::edits::active_snapshot;
use crate::models::Models;
use crate::new_blocks::assignments_given;
use crate::xl::MOST_BLOCKS;

/// How long building can take, before it is given up.
const PATIENCE: Duration = Duration::from_secs(40);

const NO_SUCH_PLACE: &str = "A block is in a place that the pedal does not have.";
const TOO_MANY: &str = "The pedal has no room for that many blocks.";
const TWO_PATHS: &str = "The two paths of this preset do not fit together.";
const WHICH_ONE: &str = "was added by an older version of the app, which did not say whether it is mono or \
    stereo. Add it again.";

/// What played before something was built, and where it is built.
#[derive(Debug, Clone, Copy)]
pub(super) struct Away {
    pub(super) playing: usize,
    pub(super) snapshot: usize,
    pub(super) blank: usize,
}

impl Away {
    /// Play again what played before, unless somebody has loaded something else since. Gives what plays then.
    pub(super) fn go_back(self, link: &mut Link) -> hx_usb::Result<Option<Preset>> {
        if link.info()?.preset != self.blank {
            return Ok(None);
        }
        link.load_preset(self.playing)?;
        let mut playing = link.loaded_preset()?;
        if active_snapshot(&playing) != self.snapshot {
            link.choose_snapshot(self.snapshot)?;
            playing = link.loaded_preset()?;
        }
        // What it announced is about this.
        link.announcements()?;
        Ok(Some(playing))
    }

    /// The same after the connection was lost on the way. If anything is in the blank slot by now, somebody has saved
    /// it, and may want to go on with it.
    pub(super) fn go_back_later(self, link: &mut Link) -> hx_usb::Result<()> {
        if link.info()?.preset != self.blank {
            return Ok(());
        }
        let is_blank = link
            .stored_bytes(self.blank)?
            .is_none_or(|bytes| Preset::parse(&bytes).is_some_and(|preset| !has_blocks(&preset)));
        if is_blank {
            self.go_back(link)?;
        }
        Ok(())
    }
}

/// Why something was not built.
#[derive(Debug, PartialEq)]
pub(super) enum Stopped {
    /// It cannot be built, for this reason.
    Never(String),
    /// Something came in between. It can be tried again.
    ForNow(String),
}

/// A block that the pedal puts in a slot, maybe in place of another one that leaves it what switches it.
#[derive(Debug, PartialEq)]
struct Placing {
    slot: usize,
    was: Pair,
    becomes: Pair,
    name: String,
}

/// What has to be done to one preset until it has the blocks of another.
#[derive(Debug, PartialEq)]
pub(super) struct Plan {
    cleared: Vec<(usize, Pair)>,
    moves: Vec<(usize, usize)>,
    placed: Vec<Placing>,
    fork: Option<Fork>,
}

/// A block with the cab that may share its slot.
struct Whole<'a> {
    block: &'a Block,
    cab: Option<&'a Block>,
}

impl Whole<'_> {
    /// Whether this is the same gear as another one.
    fn is_like(&self, other: &Self) -> bool {
        let is_like = |one: &Block, other: &Block| match (one.number, other.number) {
            (Some(one), Some(other)) => one == other,
            _ => one.model == other.model,
        };
        is_like(self.block, other.block)
            && match (self.cab, other.cab) {
                (Some(one), Some(other)) => is_like(one, other),
                (one, other) => one.is_none() && other.is_none(),
            }
    }

    /// The pedal's own numbers for it, or why it cannot be told.
    fn models(&self, models: &Models) -> Result<Pair, String> {
        let number = |block: &Block| {
            let id = block.model.as_deref();
            let number = block.number.or_else(|| models.only_number(id?));
            number.ok_or_else(|| format!("{} {WHICH_ONE}", block.name))
        };
        Ok((Some(number(self.block)?), self.cab.map(number).transpose()?))
    }
}

/// The blocks of a preset, each with its cab, and what the phone called it.
fn wholes(preset: &Description) -> Vec<(u32, Whole<'_>)> {
    let named = preset.blocks.iter().zip(&preset.called);
    let firsts = named.filter(|(block, _)| block.part_of.is_none());
    firsts
        .map(|(block, called)| {
            let mut cabs = preset.blocks.iter();
            let cab = cabs.find(|cab| cab.part_of == Some(block.id));
            (*called, Whole { block, cab })
        })
        .collect()
}

impl Plan {
    /// How to get from one to the other, or why the pedal cannot have it.
    pub(super) fn of(
        bytes: Option<&[u8]>,
        began: &Description,
        wanted: &Description,
        models: &Models,
    ) -> Result<Self, String> {
        check_places(wanted)?;
        let (then, now) = (wholes(began), wholes(wanted));
        let mut plan = Self {
            cleared: vec![],
            moves: vec![],
            placed: vec![],
            fork: wanted.fork,
        };
        let (mut stays, mut kept) = (BTreeSet::new(), vec![]);
        for (called, whole) in &now {
            let slot = whole.block.id;
            let moved_by = wanted.moved_by(slot);
            let from = match then.iter().find(|(id, _)| id == called) {
                Some((from, was)) if was.is_like(whole) => {
                    if !began.moved_by(*from).is_all_of(&moved_by) {
                        return Err(ASSIGNED.into());
                    }
                    kept.push((*from, slot));
                    from
                }
                // The only way for what switches it to stay is to change the block that is there.
                Some((from, was))
                    if began.moved_by(*from).has_switch()
                        && began.moved_by(*from).is_kept_in(&moved_by) =>
                {
                    plan.place(whole, was.models(models)?, models)?;
                    from
                }
                _ => {
                    plan.place(whole, (None, None), models)?;
                    continue;
                }
            };
            stays.insert(*from);
            plan.moves.push((*from as usize, slot as usize));
        }
        for (id, whole) in &then {
            if !stays.contains(id) {
                plan.cleared.push((*id as usize, whole.models(models)?));
            }
        }
        for placing in &plan.placed {
            let number = placing.becomes.0.unwrap_or_default();
            let given = assignments_given(models, number);
            let moved_by = wanted.moved_by(placing.slot as u32);
            if !moved_by.is_given(&given, placing.was != (None, None)) {
                return Err(ASSIGNED.into());
            }
        }
        let rest = wanted.check_rest(bytes, began, &kept, models);
        rest.map_err(|unfit| match unfit {
            Unfit::OtherBlocks(why) => why.into(),
            Unfit::Never(why) => why,
        })?;
        Ok(plan)
    }

    fn place(&mut self, whole: &Whole, was: Pair, models: &Models) -> Result<(), String> {
        let becomes = whole.models(models)?;
        let name = whole.block.name.clone();
        for (block, number) in [(Some(whole.block), becomes.0), (whole.cab, becomes.1)] {
            let (Some(block), Some(number)) = (block, number) else {
                continue;
            };
            let known = models.new_block(number).params;
            for param in &block.params {
                if let Some(range) = known.iter().find(|p| p.id == param.id) {
                    range.check(param.value)?;
                }
            }
        }
        let can_be = becomes
            .0
            .is_some_and(|model| models.can_add(model, becomes.1));
        if !can_be {
            return Err(format!("The pedal cannot add {name}."));
        }
        self.placed.push(Placing {
            slot: whole.block.id as usize,
            was,
            becomes,
            name,
        });
        Ok(())
    }

    /// The slots that get a new block, which comes with what the pedal gives it.
    pub(super) fn new_slots(&self) -> impl Iterator<Item = u32> + '_ {
        let new = self.placed.iter().filter(|p| p.was == (None, None));
        new.map(|placing| placing.slot as u32)
    }

    /// Build it in the blank slot, from this or from nothing. Nothing is stored. The outer error is the pedal's.
    pub(super) fn build(
        &self,
        link: &mut Link,
        away: Away,
        base: Option<&Preset>,
        wanted: &Description,
    ) -> hx_usb::Result<Result<Preset, Stopped>> {
        let end = Instant::now() + PATIENCE;
        link.load_preset(away.blank)?;
        if let Some(base) = base {
            link.write_playing(base)?;
        } else if has_blocks(&link.loaded_preset()?) {
            let label = slot_label(away.blank);
            let words = format!("{label} was changing just then. Try again.");
            return Ok(Err(Stopped::ForNow(words)));
        }
        for (slot, was) in &self.cleared {
            if let Some(stopped) = is_over(link, away, end)? {
                return Ok(Err(stopped));
            }
            if let Err(problem) = rebuild(link, *slot, *was, (None, None))? {
                return Ok(Err(Stopped::Never(problem)));
            }
        }
        if let Err(stopped) = self.arrange(link)? {
            return Ok(Err(stopped));
        }
        for placing in &self.placed {
            if let Some(stopped) = is_over(link, away, end)? {
                return Ok(Err(stopped));
            }
            let Placing {
                slot,
                was,
                becomes,
                name,
            } = placing;
            let problem = match rebuild(link, *slot, *was, *becomes) {
                Ok(Ok(())) => continue,
                Ok(Err(_)) => format!("The pedal did not add {name}, so nothing was sent."),
                Err(Error::Device(TOO_MUCH)) => format!(
                    "The pedal has no processing power left for {name} in this preset. Nothing was sent."
                ),
                Err(Error::Device(_)) => format!("The pedal refused {name}. Nothing was sent."),
                Err(error) => return Err(error),
            };
            // It may only have failed because somebody loaded something else.
            let stopped = is_over(link, away, end)?;
            return Ok(Err(stopped.unwrap_or(Stopped::Never(problem))));
        }
        let mut built = link.loaded_preset()?;
        if fork_of(&built) != self.fork {
            if set_fork(&mut built, columns_of(self.fork)).is_err() {
                return Ok(Err(Stopped::Never(TWO_PATHS.into())));
            }
            link.write_playing(&built)?;
            built = link.loaded_preset()?;
        }
        // What is on in a snapshot can only be written once it has played.
        let active = active_snapshot(&built);
        let mut silent = never_played(&built);
        silent.retain(|index| wanted.is_switched_in(*index));
        if !silent.is_empty() {
            for index in silent.into_iter().chain([active]) {
                if let Some(stopped) = is_over(link, away, end)? {
                    return Ok(Err(stopped));
                }
                link.choose_snapshot(index)?;
            }
            built = link.loaded_preset()?;
        }
        if let Some(stopped) = is_over(link, away, end)? {
            return Ok(Err(stopped));
        }
        Ok(Ok(built))
    }

    /// Put the blocks that stay in their places, with a second path only if one of them is on it. The pedal gets to
    /// know of one for new blocks once they are there.
    fn arrange(&self, link: &mut Link) -> hx_usb::Result<Result<(), Stopped>> {
        let mut preset = link.loaded_preset()?;
        let before = preset.encode();
        if !move_all(&mut preset, self.moves.clone()) {
            return Ok(Err(Stopped::Never(NO_SUCH_PLACE.into())));
        }
        let second = slot_at(1, 0).unwrap_or(u32::MAX) as usize;
        let has_second = self.moves.iter().any(|(_, to)| *to >= second);
        let fork = self.fork.filter(|_| has_second);
        if fork_of(&preset) != fork && set_fork(&mut preset, columns_of(fork)).is_err() {
            return Ok(Err(Stopped::Never(TWO_PATHS.into())));
        }
        if preset.encode() != before {
            link.write_playing(&preset)?;
        }
        Ok(Ok(()))
    }
}

/// Where the second path begins and ends, counted in columns.
fn columns_of(fork: Option<Fork>) -> Option<(usize, usize)> {
    fork.map(|fork| ((fork.split / 2).into(), (fork.join / 2).into()))
}

/// Why it does not go on, if somebody has loaded something else, or if it takes too long.
fn is_over(link: &mut Link, away: Away, end: Instant) -> hx_usb::Result<Option<Stopped>> {
    let words = if link.info()?.preset != away.blank {
        "Another preset was loaded meanwhile, so nothing was sent. Try again."
    } else if Instant::now() > end {
        "The pedal took too long to build this, so nothing was sent. Try again."
    } else {
        return Ok(None);
    };
    Ok(Some(Stopped::ForNow(words.into())))
}

/// Whether an XL has room for blocks in these places.
fn check_places(wanted: &Description) -> Result<(), String> {
    let mut columns = BTreeSet::new();
    let firsts = wanted.blocks.iter().filter(|block| block.part_of.is_none());
    let mut count = 0;
    for block in firsts {
        count += 1;
        if slot_at(block.lane, block.position) != Some(block.id) {
            return Err(NO_SUCH_PLACE.into());
        }
        // It shows one block in a column, whichever path it is on.
        if !columns.insert(block.position) {
            return Err("Two blocks are in the same place.".into());
        }
        let is_between = |fork: Fork| (fork.split..fork.join).contains(&block.position);
        if block.lane > 0 && !wanted.fork.is_some_and(is_between) {
            return Err(TWO_PATHS.into());
        }
    }
    if count > MOST_BLOCKS {
        return Err(TOO_MANY.into());
    }
    if let Some(fork) = wanted.fork
        && (!fork.split.is_multiple_of(2) || !fork.join.is_multiple_of(2) || fork.join > 16)
    {
        return Err(TWO_PATHS.into());
    }
    let has_place = |cab: &Block| {
        cab.part_of.is_none_or(|of| {
            cab.id == of + SECOND_HALF && wanted.blocks.iter().any(|block| block.id == of)
        })
    };
    if !wanted.blocks.iter().all(has_place) {
        return Err(NO_SUCH_PLACE.into());
    }
    Ok(())
}
