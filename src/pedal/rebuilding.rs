//! Having the pedal build a preset with other blocks, for an edit that a phone made without it.
//!
//! The pedal does not take a block that was made elsewhere. So it builds the preset itself, in a blank slot that plays
//! meanwhile. Nothing is stored there, and what played before is loaded again at the end.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use hx_proto::Preset;
use hx_usb::Error;

use super::TOO_MUCH;
use super::changes::{Pair, are_others_same, models_in, patiently, rebuild_from};
use super::description::{ASSIGNED, Block, Description, Unfit, never_played};
use super::layout::{fork_of, has_blocks, move_all, set_fork, slot_at};
use super::link::Link;
use super::values::SECOND_HALF;
use crate::device::{Fork, slot_label};
use crate::edits::{active_snapshot, is_same};
use crate::log;
use crate::models::Models;
use crate::new_blocks::assignments_given;
use crate::xl::MOST_BLOCKS;

/// How long building can take, before it is given up.
const PATIENCE: Duration = Duration::from_secs(40);

/// How long the pedal can take until a snapshot plays, and how often to look.
const A_MOMENT: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(50);

const DISTURBED: &str =
    "Something else happened on the pedal meanwhile, so nothing was sent. Try again.";
const NO_SUCH_PLACE: &str = "A block is in a place that the pedal does not have.";
const TOO_MANY: &str = "The pedal has no room for that many blocks.";
const TWO_PATHS: &str = "The two paths of this preset do not fit together.";
const WHICH_ONE: &str = "was added by an older version of the app, which did not say whether it is mono or \
    stereo. Add it again.";

/// What played before something was built, and what the app has made of the blank slot since.
#[derive(Debug)]
pub(super) struct Away {
    playing: usize,
    snapshot: usize,
    blank: usize,
    /// Whether the pedal was told to go there.
    has_left: bool,
    /// The whole preset that the app sent last, as bytes.
    sent: Option<Vec<u8>>,
    /// What last played there, as bytes.
    seen: Option<Vec<u8>>,
}

impl Away {
    pub(super) const fn new(playing: usize, snapshot: usize, blank: usize) -> Self {
        Self {
            playing,
            snapshot,
            blank,
            has_left: false,
            sent: None,
            seen: None,
        }
    }

    /// Play again what played before, unless somebody has loaded something else since. Gives what plays then. `None`
    /// also if that could not be read, so it has to be looked at again.
    pub(super) fn go_back(&self, link: &mut Link) -> hx_usb::Result<Option<Preset>> {
        match self.try_back(link) {
            Err(error) if !error.loses_session() => Ok(None),
            outcome => outcome,
        }
    }

    fn try_back(&self, link: &mut Link) -> hx_usb::Result<Option<Preset>> {
        let place = patiently(link, Link::info)?.preset;
        if place != self.blank {
            // It may have been loaded just before the app sent a preset that was for the blank slot. Then it does not
            // play what is stored there.
            if is_any_of(&patiently(link, Link::loaded_preset)?, [&self.sent]) {
                patiently(link, |link| link.load_preset(place))?;
            }
            return Ok(None);
        }
        patiently(link, |link| link.load_preset(self.playing))?;
        let mut playing = patiently(link, Link::loaded_preset)?;
        if active_snapshot(&playing) != self.snapshot {
            playing = choose(link, self.snapshot)?;
        }
        // What it announced is about this.
        link.announcements()?;
        Ok(Some(playing))
    }

    /// The same after the connection was lost on the way. Anything but what the app was building is somebody's own by
    /// now, saved or not.
    pub(super) fn go_back_later(&self, link: &mut Link) -> hx_usb::Result<()> {
        if !self.has_left || link.info()?.preset != self.blank {
            return Ok(());
        }
        let is_ours = |link: &mut Link| {
            let stored = link.stored_bytes(self.blank)?;
            let is_blank = stored.is_none_or(|bytes| {
                Preset::parse(&bytes).is_some_and(|preset| !has_blocks(&preset))
            });
            Ok(is_blank && self.is_ours(&link.loaded_preset()?))
        };
        match patiently(link, is_ours) {
            Ok(true) => self.go_back(link).map(drop),
            Err(error) if error.loses_session() => Err(error),
            _ => Ok(()),
        }
    }

    /// Whether this is what the app was building there, or nothing yet. A block that was just being put there is not
    /// known, as somebody may have gone on with it.
    fn is_ours(&self, plays: &Preset) -> bool {
        !has_blocks(plays) || is_any_of(plays, [&self.sent, &self.seen])
    }

    /// Read what plays there.
    fn look(&mut self, link: &mut Link) -> hx_usb::Result<Preset> {
        let plays = patiently(link, Link::loaded_preset)?;
        self.note(link, &plays)?;
        Ok(plays)
    }

    /// Remember what plays there, unless it is another slot by now.
    fn note(&mut self, link: &mut Link, plays: &Preset) -> hx_usb::Result<()> {
        if patiently(link, Link::info)?.preset == self.blank {
            self.seen = Some(plays.encode());
        }
        Ok(())
    }

    /// Have the pedal play this there, unless another one plays by now.
    fn write(
        &mut self,
        link: &mut Link,
        preset: &Preset,
        end: Instant,
    ) -> hx_usb::Result<Result<Preset, Stopped>> {
        if let Some(stopped) = is_over(link, self, end)? {
            return Ok(Err(stopped));
        }
        self.sent = Some(preset.encode());
        link.write_playing(preset)?;
        if let Some(stopped) = is_over(link, self, end)? {
            return Ok(Err(stopped));
        }
        self.look(link).map(Ok)
    }

    /// Switch the blocks as they are wanted in the snapshot that plays there. One that only played for a moment, with
    /// nothing changed in it, did not count as played on a real XL. So one that is right already is switched there and
    /// back.
    fn switch(
        &mut self,
        link: &mut Link,
        plays: &Preset,
        wanted: &Description,
        snapshot: usize,
        end: Instant,
    ) -> hx_usb::Result<Result<(), Stopped>> {
        let all = wanted.switched_in(snapshot);
        let is_right =
            |slot: u32, on| plays.slots.get(slot as usize).map(|slot| slot.enabled) == Some(on);
        let mut steps: Vec<_> = all
            .iter()
            .copied()
            .filter(|&(slot, on)| !is_right(slot, on))
            .collect();
        if let (true, Some(&(slot, on))) = (steps.is_empty(), all.first()) {
            steps = vec![(slot, !on), (slot, on)];
        }
        for (slot, on) in steps {
            if let Some(stopped) = is_over(link, self, end)? {
                return Ok(Err(stopped));
            }
            patiently(link, |link| link.switch_block(slot, on))?;
            self.look(link)?;
        }
        Ok(Ok(()))
    }

    /// Wait until the pedal has kept what is on in these snapshots. Gives what plays then.
    fn until_kept(
        &mut self,
        link: &mut Link,
        mut plays: Preset,
        snapshots: &[usize],
        end: Instant,
    ) -> hx_usb::Result<Result<Preset, Stopped>> {
        let give_up = Instant::now() + A_MOMENT;
        loop {
            if !never_played(&plays)
                .iter()
                .any(|index| snapshots.contains(index))
            {
                return Ok(Ok(plays));
            }
            if Instant::now() > give_up {
                let played: Vec<_> = plays.snapshot_details().iter().map(|d| d.valid).collect();
                log::warn(format_args!("Which snapshots count as played: {played:?}"));
                let words = "The pedal did not keep what is on in a snapshot that never played, so nothing was sent.";
                return Ok(Err(Stopped::Never(words.into())));
            }
            std::thread::sleep(LOOK_AGAIN);
            if let Some(stopped) = is_over(link, self, end)? {
                return Ok(Err(stopped));
            }
            plays = self.look(link)?;
        }
    }

    /// Put a block in its place there.
    fn place(
        &mut self,
        link: &mut Link,
        placing: &Placing,
        end: Instant,
    ) -> hx_usb::Result<Result<(), Stopped>> {
        let name = &placing.name;
        let why = |code| match code {
            None => format!("The pedal did not add {name}, so nothing was sent."),
            Some(TOO_MUCH) => format!(
                "The pedal has no processing power left for {name} in this preset. Nothing was sent."
            ),
            Some(_) => format!("The pedal refused {name}. Nothing was sent."),
        };
        self.swap(link, (placing.slot, placing.was, placing.becomes), end, why)
    }

    /// Take a block out of its place there.
    fn clear(
        &mut self,
        link: &mut Link,
        slot: usize,
        was: Pair,
        end: Instant,
    ) -> hx_usb::Result<Result<(), Stopped>> {
        let why = |_| "The pedal did not remove a block, so nothing was sent.".into();
        self.swap(link, (slot, was, (None, None)), end, why)
    }

    /// Change what a slot holds there. `why` says what went wrong, by the pedal's number for it if there is one.
    fn swap(
        &mut self,
        link: &mut Link,
        (slot, was, becomes): (usize, Pair, Pair),
        end: Instant,
        why: impl Fn(Option<i64>) -> String,
    ) -> hx_usb::Result<Result<(), Stopped>> {
        if let Some(stopped) = is_over(link, self, end)? {
            return Ok(Err(stopped));
        }
        let before = self.look(link)?;
        // Somebody may just have loaded another preset, which must not get the change.
        let still = patiently(link, Link::loaded_preset)?;
        if let Some(stopped) = is_over(link, self, end)? {
            return Ok(Err(stopped));
        }
        if !is_same(&before, &still) {
            return Ok(Err(Stopped::ForNow(DISTURBED.into())));
        }
        let problem = match rebuild_from(link, &still, slot, was, becomes) {
            Ok(Ok(())) => {
                self.look(link)?;
                return Ok(Ok(()));
            }
            Ok(Err(_)) => why(None),
            Err(Error::Device(code)) => why(Some(code)),
            Err(error) => return Err(error),
        };
        // It may only have failed because somebody did something on the pedal.
        if let Some(stopped) = is_over(link, self, end)? {
            return Ok(Err(stopped));
        }
        let plays = patiently(link, Link::loaded_preset)?;
        let is_late = plays.slots.get(slot).map(models_in) == Some(becomes);
        Ok(Err(if !is_late && are_others_same(&before, &plays, slot) {
            Stopped::Never(problem)
        } else {
            Stopped::ForNow(DISTURBED.into())
        }))
    }
}

/// Whether a preset is one of these, which are bytes.
fn is_any_of<const N: usize>(plays: &Preset, others: [&Option<Vec<u8>>; N]) -> bool {
    let others = others.into_iter().flatten();
    let mut others = others.filter_map(|bytes| Preset::parse(bytes));
    others.any(|other| is_same(&other, plays))
}

/// Choose a snapshot, and wait until it plays. Gives what plays then.
fn choose(link: &mut Link, snapshot: usize) -> hx_usb::Result<Preset> {
    patiently(link, |link| link.choose_snapshot(snapshot))?;
    let give_up = Instant::now() + A_MOMENT;
    loop {
        let plays = patiently(link, Link::loaded_preset)?;
        if active_snapshot(&plays) == snapshot || Instant::now() > give_up {
            return Ok(plays);
        }
        std::thread::sleep(LOOK_AGAIN);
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
            // Where it was can be another number than what the phone calls it.
            let before = then.iter().find(|(theirs, _)| theirs == called);
            let from = match before.map(|(_, was)| (was.block.id, was)) {
                Some((from, was)) if was.is_like(whole) => {
                    if !began.moved_by(from).is_all_of(&moved_by) {
                        return Err(ASSIGNED.into());
                    }
                    kept.push((from, slot));
                    from
                }
                // The only way for what switches it to stay is to change the block that is there.
                Some((from, was))
                    if began.moved_by(from).has_switch()
                        && began.moved_by(from).is_kept_in(&moved_by) =>
                {
                    plan.place(whole, was.models(models)?, models)?;
                    from
                }
                _ => {
                    plan.place(whole, (None, None), models)?;
                    continue;
                }
            };
            stays.insert(from);
            plan.moves.push((from as usize, slot as usize));
        }
        for (_, whole) in &then {
            let id = whole.block.id;
            if !stays.contains(&id) {
                plan.cleared.push((id as usize, whole.models(models)?));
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
        away: &mut Away,
        base: Option<&Preset>,
        wanted: &Description,
    ) -> hx_usb::Result<Result<Preset, Stopped>> {
        let end = Instant::now() + PATIENCE;
        away.has_left = true;
        patiently(link, |link| link.load_preset(away.blank))?;
        if let Some(base) = base {
            if let Err(stopped) = away.write(link, base, end)? {
                return Ok(Err(stopped));
            }
        } else if has_blocks(&away.look(link)?) {
            let label = slot_label(away.blank);
            let words = format!("{label} was changing just then. Try again.");
            return Ok(Err(Stopped::ForNow(words)));
        }
        for &(slot, was) in &self.cleared {
            if let Err(stopped) = away.clear(link, slot, was, end)? {
                return Ok(Err(stopped));
            }
        }
        if let Err(stopped) = self.arrange(link, away, end)? {
            return Ok(Err(stopped));
        }
        for placing in &self.placed {
            if let Err(stopped) = away.place(link, placing, end)? {
                return Ok(Err(stopped));
            }
        }
        let mut built = away.look(link)?;
        if fork_of(&built) != self.fork {
            if set_fork(&mut built, columns_of(self.fork)).is_err() {
                return Ok(Err(Stopped::Never(TWO_PATHS.into())));
            }
            built = match away.write(link, &built, end)? {
                Ok(built) => built,
                Err(stopped) => return Ok(Err(stopped)),
            };
        }
        // What is on in a snapshot can only be written once it has played.
        if active_snapshot(&built) == wanted.snapshot {
            let mut silent = never_played(&built);
            silent.retain(|index| wanted.is_switched_in(*index));
            if !silent.is_empty() {
                for index in silent.iter().copied().chain([wanted.snapshot]) {
                    if let Some(stopped) = is_over(link, away, end)? {
                        return Ok(Err(stopped));
                    }
                    built = choose(link, index)?;
                    away.note(link, &built)?;
                    if index != wanted.snapshot
                        && let Err(stopped) = away.switch(link, &built, wanted, index, end)?
                    {
                        return Ok(Err(stopped));
                    }
                }
                built = match away.until_kept(link, built, &silent, end)? {
                    Ok(built) => built,
                    Err(stopped) => return Ok(Err(stopped)),
                };
            }
        }
        if let Some(stopped) = is_over(link, away, end)? {
            return Ok(Err(stopped));
        }
        if active_snapshot(&built) != wanted.snapshot {
            return Ok(Err(Stopped::ForNow(DISTURBED.into())));
        }
        Ok(Ok(built))
    }

    /// Put the blocks that stay in their places, with a second path only if one of them is on it. The pedal gets to
    /// know of one for new blocks once they are there.
    fn arrange(
        &self,
        link: &mut Link,
        away: &mut Away,
        end: Instant,
    ) -> hx_usb::Result<Result<(), Stopped>> {
        let mut preset = away.look(link)?;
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
        if preset.encode() != before
            && let Err(stopped) = away.write(link, &preset, end)?
        {
            return Ok(Err(stopped));
        }
        Ok(Ok(()))
    }
}

/// Where the second path begins and ends, counted in columns.
fn columns_of(fork: Option<Fork>) -> Option<(usize, usize)> {
    fork.map(|fork| ((fork.split / 2).into(), (fork.join / 2).into()))
}

/// Why it does not go on, if somebody has loaded something else, or if it takes too long.
fn is_over(link: &mut Link, away: &Away, end: Instant) -> hx_usb::Result<Option<Stopped>> {
    let words = if patiently(link, Link::info)?.preset != away.blank {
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
