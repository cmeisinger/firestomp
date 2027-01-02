//! Changes that take several requests, each checked by reading it back.
//!
//! The outer error of each is the pedal's, the inner one is for people.

use std::time::{Duration, Instant};

use hx_proto::Preset;
use hx_proto::msgpack::Value;
use hx_proto::preset::{Kind, Slot};
use hx_usb::Error;

use super::layout::{divide, fork_of, has_blocks, shift, stretches};
use super::link::Link;
use crate::backup::{self, Library};
use crate::device::{
    NOT_A_COPY, NOT_THAT_ONE, NOTHING_SAVED, Paths, Result, in_use, is_unnamed, slot_label,
};
use crate::edits::{active_snapshot, differs, has_all, is_same};

/// How long to wait for the pedal to show a block that was added or removed.
const REBUILD: Duration = Duration::from_secs(2);

/// Where a snapshot keeps its switches, a pair for each slot.
const SNAPSHOT_SLOTS: i64 = 3;

/// The models in a slot: a block, and the cab that may share it.
pub(super) type Pair = (Option<u32>, Option<u32>);

/// Why nothing is rearranged when somebody else just did that.
pub(super) const CHANGING: &str = "The preset was changing just then. Try again.";

/// What is said if a new preset is not switched to.
const STILL_HERE: &str = "Your changes are still playing here, and not saved.";

/// Which models are in a slot now.
pub(super) fn models_in(slot: &Slot) -> Pair {
    (slot.model, slot.paired)
}

/// Store what is playing over the preset it was loaded from, once the old
/// version is safe. Gives whether the pedal kept all of it.
pub(super) fn save(
    link: &mut Link,
    library: &Library,
    preset: usize,
) -> hx_usb::Result<Result<bool>> {
    let info = link.info()?;
    if info.preset != preset {
        return Ok(Err("The preset was changing just then. Try again.".into()));
    }
    let playing = link.loaded_preset()?;
    if let Some(old) = link.stored_bytes(preset)?
        && let Err(problem) = library.keep(preset, &info.name, &old)
    {
        return Ok(Err(format!(
            "Not saved, because the old version could not be copied first. {problem}"
        )));
    }
    link.save_playing(preset, &info.name)?;
    let stored = link.stored_preset(preset)?;
    let is_right = stored.is_some_and(|stored| has_all(&stored, &playing));
    if !is_right {
        // The pedal says that it was saved all the same.
        link.announcements()?;
    }
    Ok(Ok(is_right))
}

/// Store what is playing in a blank slot under this `name`, and play that one once it is sure to be
/// there. Once the slot was written, this gives the names of all presets, and whether it plays.
pub(super) fn save_as(
    link: &mut Link,
    preset: usize,
    to: usize,
    name: &str,
) -> hx_usb::Result<Result<(Vec<String>, Result<()>)>> {
    if link.info()?.preset != preset {
        return Ok(Err(CHANGING.into()));
    }
    // The name alone proves nothing: people build a sound and never give it one.
    let is_named = link.preset_names()?.get(to).is_none_or(|n| !is_unnamed(n));
    let there = match link.stored_preset(to) {
        Err(Error::UnreadablePreset(_)) => return Ok(Err(in_use(to, "saved"))),
        other => other?,
    };
    if is_named || there.is_some_and(|p| has_blocks(&p)) {
        return Ok(Err(in_use(to, "saved")));
    }
    let playing = link.loaded_preset()?;
    link.store(to, name, Some(&playing))?;
    // What it announces while writing is not about what is playing.
    link.announcements()?;
    let label = slot_label(to);
    let stored = link.stored_preset(to)?;
    let names = link.preset_names()?;
    // In all snapshots, also those that do not play.
    let has_all = stored.is_some_and(|stored| is_same(&playing, &stored));
    let problem = if !has_all || names.get(to).is_none_or(|n| n != name) {
        Some(format!(
            "{label} does not match what is playing. Check it on the pedal. {STILL_HERE}"
        ))
    } else if link.info()?.preset != preset || !is_same(&playing, &link.loaded_preset()?) {
        // Writing takes a moment, and loading would lose what somebody turned meanwhile.
        Some(format!(
            "{name} is in {label}, but without what was just changed. {STILL_HERE}"
        ))
    } else {
        link.load_preset(to)?;
        let new = link.loaded_preset()?;
        if differs(&playing, &new) || fork_of(&playing) != fork_of(&new) {
            link.load_preset(preset)?;
            link.write_playing(&playing)?;
            Some(format!(
                "{name} is in {label}, but sounds different from there. {STILL_HERE}"
            ))
        } else {
            None
        }
    };
    Ok(Ok((names, problem.map_or(Ok(()), Err))))
}

/// Rename the slot that is playing, and check that this happened. An empty one
/// has nothing to name.
pub(super) fn rename(link: &mut Link, preset: usize, name: &str) -> hx_usb::Result<Result<()>> {
    if link.info()?.preset != preset {
        return Ok(Err("The preset was changing just then. Try again.".into()));
    }
    if link.stored_bytes(preset)?.is_none() {
        return Ok(Err(
            "Nothing is saved in this slot yet. Save it first, then rename it.".into(),
        ));
    }
    link.rename(preset, name)?;
    Ok(
        if link
            .preset_names()?
            .get(preset)
            .is_some_and(|now| now == name)
        {
            Ok(())
        } else {
            Err("The pedal did not take that name.".into())
        },
    )
}

/// Empty a slot, once a copy of it is among the backups, and check that this
/// happened. If it was playing, the empty slot is loaded. Gives the names of all
/// presets as they are then, and whether it was playing.
pub(super) fn delete(
    link: &mut Link,
    library: &Library,
    device: &str,
    preset: usize,
    name: &str,
) -> hx_usb::Result<Result<(Vec<String>, bool)>> {
    if link.preset_names()?.get(preset).is_none_or(|n| n != name) {
        return Ok(Err(NOT_THAT_ONE.into()));
    }
    let Some(old) = link.stored_bytes(preset)? else {
        return Ok(Err("There is nothing in that slot to delete.".into()));
    };
    let copy = || {
        let mut copy = library.begin(device, backup::Kind::Replaced)?;
        copy.add(preset, name, Some(&old))?;
        copy.finish()
    };
    if let Err(problem) = copy() {
        return Ok(Err(format!(
            "Not deleted, because it could not be copied first. {problem}"
        )));
    }
    link.store(preset, name, None)?;
    // What it announces while writing is not about what is playing.
    link.announcements()?;
    if link.stored_bytes(preset)?.is_some() {
        return Ok(Err(format!(
            "The pedal did not delete {}.",
            slot_label(preset)
        )));
    }
    let was_playing = link.info()?.preset == preset;
    if was_playing {
        link.load_preset(preset)?;
    }
    Ok(Ok((link.preset_names()?, was_playing)))
}

/// Move a block, unless what is playing is not what was `shown`.
pub(super) fn move_slot(
    link: &mut Link,
    shown: &[Pair],
    from: usize,
    to: usize,
) -> hx_usb::Result<Result<()>> {
    let mut preset = link.loaded_preset()?;
    if !preset.slots.iter().map(models_in).eq(shown.iter().copied()) {
        return Ok(Err(CHANGING.into()));
    }
    // Shifting blocks past where a parallel path starts or ends would move
    // others in or out of it.
    let mut stretches = stretches(&preset).into_iter();
    let moved = match stretches.find(|(_, s)| s.contains(&from) && s.contains(&to)) {
        Some((path, _)) => shift(&mut preset, path, from, to),
        None => preset.swap_slots(from, to),
    };
    if !moved {
        return Ok(Err("That is not a place to move it to.".into()));
    }
    link.write_playing(&preset).map(Ok)
}

/// Divide the blocks over two paths, unless what is playing is not what was `shown`.
pub(super) fn set_paths(
    link: &mut Link,
    shown: &[Pair],
    paths: &Paths,
) -> hx_usb::Result<Result<()>> {
    let mut preset = link.loaded_preset()?;
    if !preset.slots.iter().map(models_in).eq(shown.iter().copied()) {
        return Ok(Err(CHANGING.into()));
    }
    if let Err(problem) = divide(&mut preset, paths) {
        return Ok(Err(problem));
    }
    link.write_playing(&preset)?;
    // The USB library sees to it that the blocks are there, but not the wiring.
    Ok(if fork_of(&link.loaded_preset()?) == fork_of(&preset) {
        Ok(())
    } else {
        Err("The pedal did not make that change.".into())
    })
}

/// What there was to see when a preset was put back.
pub(super) struct PutBack {
    pub(super) was: Preset,
    pub(super) now: Preset,
    /// As the slot has it. `None` if it is empty, or cannot be read.
    pub(super) stored: Option<Preset>,
}

/// Play this preset, as it was `wanted` earlier, and see that this happened. Nothing that is
/// stored changes. Only if it `has_played` is it compared in all snapshots: the pedal rewrites something in the others
/// when it first plays a preset that older firmware has saved.
pub(super) fn put_back(
    link: &mut Link,
    preset: usize,
    wanted: &Preset,
    has_played: bool,
) -> hx_usb::Result<Result<PutBack>> {
    if link.info()?.preset != preset {
        return Ok(Err(CHANGING.into()));
    }
    let was = link.loaded_preset()?;
    link.write_playing(wanted)?;
    let now = link.loaded_preset()?;
    let is_right = if has_played {
        has_all(&now, wanted)
    } else {
        !differs(wanted, &now)
    };
    if !is_right || fork_of(&now) != fork_of(wanted) {
        return Ok(Err(
            "The pedal did not make that change as asked. Check the preset before saving it."
                .into(),
        ));
    }
    let stored = match link.stored_preset(preset) {
        Err(Error::UnreadablePreset(_)) => None,
        other => other?,
    };
    Ok(Ok(PutBack { was, now, stored }))
}

/// Play `yours`, or the preset as its slot has it if there is none, in this snapshot.
pub(super) fn swap_version(
    link: &mut Link,
    preset: usize,
    yours: Option<&Preset>,
    snapshot: usize,
) -> hx_usb::Result<Result<PutBack>> {
    let stored = match yours {
        Some(_) => None,
        None => link.stored_preset(preset)?,
    };
    let Some(wanted) = yours.or(stored.as_ref()) else {
        return Ok(Err(NOTHING_SAVED.into()));
    };
    let mut done = match put_back(link, preset, wanted, yours.is_some())? {
        Ok(done) => done,
        Err(problem) => return Ok(Err(problem)),
    };
    if active_snapshot(&done.now) != snapshot {
        link.choose_snapshot(snapshot)?;
        done.now = link.loaded_preset()?;
    }
    Ok(Ok(done))
}

/// Give a snapshot another name.
pub(super) fn rename_snapshot(
    link: &mut Link,
    index: usize,
    name: &str,
) -> hx_usb::Result<Result<()>> {
    let mut preset = link.loaded_preset()?;
    if !preset.set_snapshot_name(index, name) {
        return Ok(Err("There is no such snapshot.".into()));
    }
    link.write_playing(&preset)?;
    Ok(if link.loaded_preset()?.snapshots()[index] == name {
        Ok(())
    } else {
        Err("The pedal did not take that name.".into())
    })
}

/// Make a snapshot sound like another one, but not the one that is playing: its
/// sound is also kept elsewhere in the preset.
pub(super) fn copy_snapshot(link: &mut Link, from: usize, to: usize) -> hx_usb::Result<Result<()>> {
    let mut preset = link.loaded_preset()?;
    let playing = active_snapshot(&preset);
    let copied = preset.copy_snapshot(from);
    let Some(mut copied) = copied.filter(|_| from != to && to != playing) else {
        return Ok(Err(NOT_A_COPY.into()));
    };
    if from == playing {
        switch_like(&mut copied, &preset.slots);
    }
    if !preset.paste_snapshot(to, &copied) {
        return Ok(Err(NOT_A_COPY.into()));
    }
    let wanted = preset.snapshot_details()[to].enabled.clone();
    link.write_playing(&preset)?;
    Ok(
        if link.loaded_preset()?.snapshot_details()[to].enabled == wanted {
            Ok(())
        } else {
            Err("The pedal did not make that change.".into())
        },
    )
}

/// Set a snapshot's switches as they are now, in case it does not have them yet.
fn switch_like(snapshot: &mut Value, slots: &[Slot]) {
    let Some(Value::Array(switches)) = snapshot.get_mut(SNAPSHOT_SLOTS) else {
        return;
    };
    let blocks = switches.iter_mut().zip(slots);
    for (switch, slot) in blocks.filter(|(_, slot)| slot.kind == Kind::Block) {
        if let Value::Array(pair) = switch
            && let Some(on) = pair.get_mut(1)
        {
            *on = Value::Bool(slot.enabled);
        }
    }
}

/// Ask the pedal until it answers, as it says no while it is busy. What it still refuses after a while counts.
pub(super) fn patiently<T>(
    link: &mut Link,
    ask: impl Fn(&mut Link) -> hx_usb::Result<T>,
) -> hx_usb::Result<T> {
    let give_up = Instant::now() + REBUILD;
    loop {
        match ask(link) {
            Err(error) if !error.loses_session() && Instant::now() < give_up => {
                std::thread::sleep(Duration::from_millis(100));
            }
            outcome => return outcome,
        }
    }
}

const fn holds_blocks(slot: &Slot) -> bool {
    matches!(slot.kind, Kind::Block | Kind::Empty)
}

/// Whether all blocks but the one in this slot are the same, with the same knobs.
pub(super) fn are_others_same(before: &Preset, after: &Preset, slot: usize) -> bool {
    let mut pairs = after.slots.iter().zip(&before.slots).enumerate();
    after.slots.len() == before.slots.len()
        && pairs.all(|(index, (now, then))| {
            index == slot
                || !holds_blocks(then)
                || (models_in(now) == models_in(then) && now.values == then.values)
        })
}

/// Change a slot's models, and see that this happened and nothing else did. The
/// pedal can say yes to a request and do nothing.
pub(super) fn rebuild(
    link: &mut Link,
    slot: usize,
    was: Pair,
    becomes: Pair,
) -> hx_usb::Result<Result<()>> {
    let before = patiently(link, Link::loaded_preset)?;
    rebuild_from(link, &before, slot, was, becomes)
}

/// The same, where this is what plays before the change.
pub(super) fn rebuild_from(
    link: &mut Link,
    before: &Preset,
    slot: usize,
    was: Pair,
    becomes: Pair,
) -> hx_usb::Result<Result<()>> {
    if !before
        .slots
        .get(slot)
        .is_some_and(|s| holds_blocks(s) && models_in(s) == was)
    {
        return Ok(Err(CHANGING.into()));
    }
    match becomes {
        (Some(model), cab) => link.place(slot, model, cab)?,
        _ => link.clear(slot)?,
    }
    let give_up = Instant::now() + REBUILD;
    loop {
        match link.loaded_preset() {
            Ok(after) => {
                if models_in(&after.slots[slot]) == becomes && are_others_same(before, &after, slot)
                {
                    return Ok(Ok(()));
                }
            }
            // It answers no while busy.
            Err(error) if !error.loses_session() => {}
            Err(error) => return Err(error),
        }
        if Instant::now() > give_up {
            return Ok(Err(
                "The pedal did not make that change as asked. Check the preset before saving it."
                    .into(),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
