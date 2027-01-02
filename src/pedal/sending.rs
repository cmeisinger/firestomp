//! Putting a phone's offline edit into its slot, without ever losing a sound: nothing that somebody may not know of is
//! replaced, what is replaced is copied first, and what was written is read back.

use std::sync::Arc;

use hx_proto::Preset;
use hx_usb::Error;

use super::Pedal;
use super::description::{Description, Unfit, fit, fit_built, never_played, own_of_active};
use super::layout::{fork_of, has_blocks};
use super::link::Link;
use super::rebuilding::{Away, Plan, Stopped};
use crate::backup::{Kind, Library, stored_in};
use crate::device::{Device, Result, is_unnamed, preset_name, slot_label};
use crate::edits::{active_snapshot, differs, elsewhere, is_same};
use crate::fingerprint::fingerprint;
use crate::models::Models;
use crate::offline_edits::{Answer, Edit, Held, There, Tried, What, Why};

const GONE: &str = "The version you started from is in none of the backups any more.";
const NO_ORIGINAL: &str =
    "The preset that this was copied from is in none of the backups any more.";
const NO_BASE: &str = "The phone did not say what this was made from.";
const NEW: &str = "This server cannot send new presets, only copies of others.";
const UNREADABLE: &str = "The version you started from cannot be read.";
const NO_BLANK: &str =
    "The pedal builds this in a blank slot, and none is blank. Empty one of the slots first.";
const BUILDING: &str = "This has other blocks, so the pedal has to build it. That takes some seconds, and you can hear \
    it. Turn your amp down. What plays now is loaded again afterwards. After that, Undo cannot go back any further.";
const TRIES: &str = " The tries of that preset will be gone, so save what you want to keep first.";
const UNKNOWN_BASE: &str = "The slot no longer has the version you started from.";

/// What a slot has, with its name.
struct Slot {
    name: String,
    bytes: Held,
}

impl Slot {
    fn read(link: &mut Link, index: usize) -> hx_usb::Result<Self> {
        let names = link.preset_names()?;
        Ok(Self {
            name: names.get(index).cloned().unwrap_or_default(),
            bytes: link.stored_bytes(index)?,
        })
    }

    fn fingerprint(&self) -> String {
        fingerprint(&self.name, self.bytes.as_deref())
    }

    /// Whether nobody has anything in it. The name alone proves nothing, but one of its own may keep an empty slot for
    /// something. One that cannot be read is in use.
    fn is_blank(&self) -> bool {
        let has_none = self
            .bytes
            .as_ref()
            .is_none_or(|bytes| Preset::parse(bytes).is_some_and(|preset| !has_blocks(&preset)));
        is_unnamed(&self.name) && has_none
    }
}

const UNSAVED: &str = "The preset that is playing has changes that are not saved. \
    Save them first, or load another preset.";

/// What the pedal plays once a slot is written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Plays {
    /// The slot, which was loaded again.
    Loaded,
    /// The slot as it was before, maybe with changes, as somebody did something on the pedal meanwhile.
    Older,
    Another,
}

/// How writing a slot went.
enum Written {
    /// As it is now.
    Right(Slot),
    /// It did not come out right. Whether the old version is back.
    Wrong { is_back: bool },
}

/// The one preset in the newest backup that sounds as described. `None` if there is no such one, or if there are
/// several that are not the same in all that a phone cannot see.
pub fn like(library: &Library, wanted: &Description, models: &Models) -> Option<Vec<u8>> {
    let (folder, contents) = library.latest()?;
    let all = contents
        .presets
        .iter()
        .filter_map(|entry| stored_in(&folder, entry).ok()?);
    let mut alike = all.filter(|b| Description::of("", Some(b), models).sounds_like(wanted));
    let found = alike.next()?;
    alike.all(|other| other == found).then_some(found)
}

/// Whether what a phone wants may be another preset of the newest backup, rather than a changed version of what the
/// edit began from. The two can look the same to a phone, and differ in what only the pedal knows. If they do not
/// differ, it does not matter which one was meant.
pub fn may_be_another(library: &Library, edit: &Edit, models: &Models) -> bool {
    let (Some(wanted), Some(print)) = (&edit.stored, &edit.fingerprint) else {
        return false;
    };
    let Some((folder, contents)) = library.latest() else {
        return false;
    };
    let Some(Some(base)) = library.with_fingerprint(print, edit.slot) else {
        return false;
    };
    let began = Description::of("", Some(&base), models);
    if !wanted.has_blocks_of(&began) {
        return false; // so it is no version of it in any case
    }
    let kept_name = fingerprint(&wanted.name, Some(&base)) == *print;
    let is_version = began.sounds_like(wanted);
    let made = fit(&base, wanted, models).ok();
    let is_made = |bytes: &[u8]| {
        made.as_ref()
            .is_some_and(|made| is_kept(Some(made), Some(bytes), models))
    };
    contents.presets.iter().any(|entry| {
        let is_candidate =
            entry.index != edit.slot && (!is_version || (!kept_name && entry.name == wanted.name));
        is_candidate
            && stored_in(&folder, entry).is_ok_and(|bytes| {
                bytes.is_some_and(|b| {
                    b != base
                        && !is_made(&b)
                        && Description::of("", Some(&b), models).sounds_like(wanted)
                })
            })
    })
}

impl Pedal {
    /// Put an edit in its slot, or say why not. `other` has the bytes to make it from, if the slot does not have them.
    pub(super) fn send(&mut self, edit: &Edit, other: Option<Held>) -> Result<Tried> {
        let words = |words: String| Ok(Tried::Answered(Answer::Wait { words }));
        if let Some(fingerprint) = self.library.sent(&edit.mark()) {
            return Ok(Tried::Answered(done(edit, fingerprint)));
        }
        if self.state.read_only {
            return Ok(refused(super::LOOK_ONLY));
        }
        if let Err(problem) = self.check_free() {
            return words(problem);
        }
        if self.calm.is_on() {
            return words(
                "A track is playing, or an idea is being recorded. Stop that first.".into(),
            );
        }
        self.hear_edits()?;
        if self.state.comparing || (self.state.edited && !self.is_on_nothing()?) {
            return words(UNSAVED.into());
        }
        let index = edit.slot;
        let (now, playing) =
            self.ask(|link| Ok((Slot::read(link, index)?, link.info()?.preset)))?;
        let is_there = match (edit.what, &edit.stored) {
            (What::Delete, _) => now.is_blank(),
            (What::Change, None) => return Ok(refused("There is nothing in that change.")),
            (What::Change, Some(wanted)) => {
                if wanted.is_damaged() {
                    return Ok(refused("The phone's copy of this preset cannot be read."));
                }
                if wanted.is_blank() {
                    return Ok(refused(
                        "Nothing is left in this preset. Delete it instead.",
                    ));
                }
                match (&edit.copied_from, &other) {
                    // Two can look the same to a phone, so only what it would be made into tells.
                    (Some(_), Some(Some(bytes))) => {
                        fit(bytes, wanted, &self.models).is_ok_and(|made| {
                            now.name == wanted.name
                                && is_kept(Some(&made), now.bytes.as_deref(), &self.models)
                        })
                    }
                    (Some(_), _) => false,
                    (None, _) => self.has_arrived(edit, &now, wanted),
                }
            }
        };
        if is_there && edit.only_check {
            return Ok(ready(edit));
        }
        if is_there {
            return Ok(self.sent(edit, &now));
        }
        if let Some((why, words)) = Self::question(edit, &now, playing) {
            let moved_to = if why == Why::Changed {
                self.moved_to(edit)?
            } else {
                None
            };
            let now = There {
                fingerprint: now.fingerprint(),
                is_blank: now.is_blank(),
                name: now.name,
                moved_to,
            };
            return Ok(Tried::Answered(Answer::Ask { why, now, words }));
        }
        let (name, wanted) = match &edit.stored {
            Some(wanted) if edit.what == What::Change => {
                let made = match self.bytes_for(edit, wanted, &now, other) {
                    Err(unfit) => Err(unfit),
                    Ok(None) if edit.may_build => {
                        return self.build_and_write(edit, wanted, &now, None, playing);
                    }
                    Ok(None) => Err(Unfit::OtherBlocks(NEW)),
                    Ok(Some(bytes)) => match fit(&bytes, wanted, &self.models) {
                        Err(Unfit::OtherBlocks(_)) if edit.may_build => {
                            return self.build_and_write(edit, wanted, &now, Some(bytes), playing);
                        }
                        made => made,
                    },
                };
                match made {
                    Ok(preset) => (wanted.name.as_str(), Some(preset)),
                    Err(Unfit::OtherBlocks(why)) => {
                        let words = why.into();
                        return Ok(Tried::OtherBlocks(Answer::Refused { words }));
                    }
                    Err(Unfit::Never(why)) => return Ok(refused(&why)),
                }
            }
            _ => (now.name.as_str(), None),
        };
        if edit.only_check {
            return Ok(ready(edit));
        }
        self.write_edit(edit, &now, name, wanted.as_ref(), playing == index)
    }

    /// Whether an empty slot is playing, and nobody has built anything there. The app calls that unsaved after it was
    /// started, but there is nothing to lose.
    fn is_on_nothing(&mut self) -> Result<bool> {
        let playing = self.state.preset;
        Ok(self.state.blocks.is_empty() && self.ask(|link| link.stored_bytes(playing))?.is_none())
    }

    /// Whether the slot is as an edit wants it.
    fn has_arrived(&self, edit: &Edit, now: &Slot, wanted: &Description) -> bool {
        let shown = self.in_words(now);
        if edit.fingerprint.as_ref() == Some(&now.fingerprint()) {
            return shown.is_same(wanted); // nobody has written anything yet
        }
        let preset = now.bytes.as_deref().and_then(Preset::parse);
        let never = preset.as_ref().map_or_else(Vec::new, never_played);
        shown.is_same_but_for(wanted, &never)
    }

    fn in_words(&self, slot: &Slot) -> Description {
        Description::of(&slot.name, slot.bytes.as_deref(), &self.models)
    }

    /// What somebody has to be asked before this is written, if anything.
    fn question(edit: &Edit, now: &Slot, playing: usize) -> Option<(Why, String)> {
        let label = slot_label(edit.slot);
        let is_known = edit.fingerprint.as_ref() == Some(&now.fingerprint());
        let is_agreed = edit.replace.as_ref() == Some(&now.fingerprint());
        if edit.only_if_blank {
            if !now.is_blank() {
                return Some((
                    Why::Taken,
                    format!("{label} is in use now. Nothing was sent."),
                ));
            }
        } else if !is_known && !is_agreed {
            return Some(if edit.fingerprint.is_none() {
                let words =
                    format!("{label} on the pedal may have changed since your phone copied it.");
                (Why::Unknown, words)
            } else {
                (
                    Why::Changed,
                    format!("{label} on the pedal has changed since your phone copied it."),
                )
            });
        }
        (playing == edit.slot && !edit.even_playing).then(|| {
            let then = match edit.what {
                What::Change => "Its sound changes as soon as you send this.",
                What::Delete => {
                    "If you delete it, the slot is empty right away. It is backed up first."
                }
            };
            (Why::Playing, format!("{label} is playing now. {then}"))
        })
    }

    /// The one other slot that has what the edit began from. Only those with its name, or the one from before, are
    /// read, as all would take long.
    fn moved_to(&mut self, edit: &Edit) -> Result<Option<usize>> {
        let (Some(wanted), Some(stored)) = (&edit.fingerprint, &edit.stored) else {
            return Ok(None);
        };
        let found = self.ask(|link| {
            let names = link.preset_names()?;
            let mut found = vec![];
            for (index, name) in names.iter().enumerate() {
                let is_named = *name == stored.name
                    || edit.base.as_ref().is_some_and(|base| *name == base.name);
                let is_candidate = index != edit.slot && is_named && !is_unnamed(name);
                if is_candidate
                    && fingerprint(name, link.stored_bytes(index)?.as_deref()) == *wanted
                {
                    found.push(index);
                }
            }
            Ok(found)
        })?;
        Ok(if let [one] = found[..] {
            Some(one)
        } else {
            None
        })
    }

    /// The bytes of what the edit began from. `None` if that was an empty slot.
    fn bytes_for(
        &self,
        edit: &Edit,
        wanted: &Description,
        now: &Slot,
        other: Option<Held>,
    ) -> std::result::Result<Held, Unfit> {
        if wanted.name != now.name {
            let name = preset_name(&wanted.name).map_err(Unfit::Never)?;
            if name != wanted.name {
                return Err("The pedal cannot keep that name.".into());
            }
        }
        let bytes = if let Some(other) = other {
            other
        } else if edit.copied_from.is_some() {
            return Err(NO_ORIGINAL.into());
        } else if edit.fingerprint.as_ref() == Some(&now.fingerprint()) {
            now.bytes.clone()
        } else if edit.fingerprint.is_some() {
            return Err(GONE.into());
        } else if edit.only_if_blank {
            return Err(Unfit::OtherBlocks(NEW)); // it can only be a copy of another one
        } else {
            let base = edit.base.as_ref().ok_or(NO_BASE)?;
            if !self.in_words(now).is_same(base) {
                return Err(UNKNOWN_BASE.into());
            }
            now.bytes.clone()
        };
        Ok(bytes)
    }

    /// Have the pedal build it out of what the edit began from, and write that. First somebody has to agree, as it can
    /// be heard.
    fn build_and_write(
        &mut self,
        edit: &Edit,
        wanted: &Description,
        was: &Slot,
        bytes: Held,
        playing: usize,
    ) -> Result<Tried> {
        let index = edit.slot;
        let wait = |words: &str| {
            let words = words.into();
            Ok(Tried::Answered(Answer::Wait { words }))
        };
        let base = match bytes.as_deref().map(Preset::parse) {
            Some(None) => return Ok(refused(UNREADABLE)),
            other => other.flatten(),
        };
        let mut began = Description::of(&was.name, bytes.as_deref(), &self.models);
        // After sending, a phone goes on with the numbers that it gave the blocks, until it has a newer
        // backup. Those of a copy are from its original, and not from what its slot had.
        if let (Some(base), None) = (&edit.base, &edit.copied_from) {
            began.take_numbers_of(base);
        }
        let plan = match Plan::of(bytes.as_deref(), &began, wanted, &self.models) {
            Ok(plan) => plan,
            Err(why) => return Ok(refused(&why)),
        };
        if !edit.even_building {
            let now = There {
                fingerprint: was.fingerprint(),
                is_blank: was.is_blank(),
                name: was.name.clone(),
                moved_to: None,
            };
            let why = Why::Building;
            let has_tries = !self.tries.numbers().is_empty();
            let words = format!("{BUILDING}{}", if has_tries { TRIES } else { "" });
            return Ok(Tried::Answered(Answer::Ask { why, now, words }));
        }
        let Some(blank) = self.blank_slot(index)? else {
            return wait(NO_BLANK);
        };
        // Loading another preset loses changes, also those that nobody may know of.
        let Some(seen) = self.loaded.clone() else {
            return wait("The app cannot read what is playing. Load another preset first.");
        };
        let stored = self.ask(|link| link.stored_bytes(playing))?;
        let stored = stored.as_deref().and_then(Preset::parse);
        let is_unsaved = |stored: &Preset| self.edits.is_unsaved_elsewhere(&seen, stored);
        if stored.as_ref().is_some_and(is_unsaved) {
            return wait(UNSAVED);
        }
        if edit.only_check {
            return Ok(ready(edit));
        }
        let mut away = Away::new(playing, active_snapshot(&seen), blank);
        let outcome = self.change(|link| {
            if is_untouched(link, Some(&seen), playing)? != Some(true) {
                return Ok(None);
            }
            let built = plan.build(link, &mut away, base.as_ref(), wanted);
            let built = match built {
                // It is still there, and has to play what it did.
                Err(Error::Device(code)) => {
                    let words = format!("The pedal refused to build this ({code}).");
                    Err(Stopped::Never(words))
                }
                Err(error) if !error.loses_session() => {
                    let words =
                        "The pedal could not be read just then, so nothing was sent. Try again.";
                    Err(Stopped::ForNow(words.into()))
                }
                other => other?,
            };
            Ok(Some((built, away.go_back(link)?)))
        });
        // Once the connection is back, this says what to go back to.
        if self.link.is_none() {
            self.away = Some(away);
        }
        let outcome = outcome?;
        self.read_at = Some(std::time::Instant::now());
        let Some((built, back)) = outcome else {
            return wait("The preset was changing just then. Try again.");
        };
        let is_back = back.is_some();
        // Nobody knows what plays now, so it has to be compared with what its slot has.
        self.missed |= !is_back;
        self.stale |= !is_back;
        match &back {
            Some(back) => self.edits.loaded_as(back),
            None => self.edits.loaded(),
        }
        self.loaded = back.map(Arc::new);
        self.forget_changes();
        self.state.edited = false;
        self.state.epoch += 1;
        let built = match built {
            Ok(built) => built,
            Err(Stopped::Never(why)) => return Ok(refused(&why)),
            Err(Stopped::ForNow(why)) => return wait(&why),
        };
        if !is_back {
            return wait("Another preset was loaded meanwhile, so nothing was sent. Try again.");
        }
        let new: Vec<u32> = plan.new_slots().collect();
        match fit_built(&built, wanted, &new, &self.models) {
            Ok(made) => self.write_edit(edit, was, &wanted.name, Some(&made), playing == index),
            Err(Unfit::OtherBlocks(_)) => Ok(refused(
                "The pedal built something other than this, so nothing was sent.",
            )),
            Err(Unfit::Never(why)) => Ok(refused(&why)),
        }
    }

    /// A slot that nobody uses, to build in. The one that the edit goes to only if there is no other.
    fn blank_slot(&mut self, last: usize) -> Result<Option<usize>> {
        self.ask(|link| {
            let names = link.preset_names()?;
            let all = (0..names.len()).filter(|index| *index != last);
            for index in all.chain([last]) {
                let Some(name) = names.get(index).filter(|name| is_unnamed(name)) else {
                    continue;
                };
                let bytes = link.stored_bytes(index)?;
                let name = name.clone();
                if (Slot { name, bytes }).is_blank() {
                    return Ok(Some(index));
                }
            }
            Ok(None)
        })
    }

    /// Write it, once what is there is among the backups, and look whether it came out right.
    fn write_edit(
        &mut self,
        edit: &Edit,
        was: &Slot,
        name: &str,
        wanted: Option<&Preset>,
        is_playing: bool,
    ) -> Result<Tried> {
        let index = edit.slot;
        let changing = || {
            let words = format!("{} was changing just then. Try again.", slot_label(index));
            Ok(Tried::Answered(Answer::Wait { words }))
        };
        // As the app saw it last. Nothing was unsaved then, whichever snapshot plays.
        let seen = self.loaded.clone().filter(|_| is_playing);
        if is_playing && seen.is_none() {
            let words = "The app cannot read what is playing. Load another preset first.".into();
            return Ok(Tried::Answered(Answer::Wait { words }));
        }
        // Nobody may know of changes in the other snapshots, if they were made before the server started.
        let stored = was.bytes.as_deref().and_then(Preset::parse);
        if let (Some(seen), Some(stored)) = (&seen, &stored)
            && self.edits.is_unsaved_elsewhere(seen, stored)
        {
            let words = UNSAVED.into();
            return Ok(Tried::Answered(Answer::Wait { words }));
        }
        // Before anything is copied, so that trying again and again does not fill the disk.
        let plays = self.ask(|link| is_untouched(link, seen.as_deref(), index))?;
        if plays != is_playing.then_some(true) {
            self.read_at = Some(std::time::Instant::now());
            return changing();
        }
        let copy = || {
            let mut copy = self.library.begin(&self.state.device, Kind::Sent)?;
            copy.add(index, &was.name, was.bytes.as_deref())?;
            if !copy.holds(index, &was.name, was.bytes.as_deref())? {
                return Err("The copy did not come out right.".into());
            }
            if let Some(bytes) = &was.bytes {
                // Old backups are thrown away, and each edit makes one. This stays.
                self.library.keep(index, &was.name, bytes)?;
            }
            copy.finish()
        };
        if let Err(problem) = copy() {
            let words = format!(
                "Nothing was written, as the old version could not be copied first. {problem}"
            );
            return Ok(Tried::Answered(Answer::Wait { words }));
        }
        self.backups().version += 1;
        let models = self.models.clone();
        let outcome = self.change(|link| {
            // It is its own sound that counts, so look once more right before writing.
            let now = Slot::read(link, index)?;
            if (&now.name, &now.bytes) != (&was.name, &was.bytes) {
                return Ok(None);
            }
            // Nobody agreed to lose what was turned since, or to change what was loaded since.
            if is_untouched(link, seen.as_deref(), index)? != is_playing.then_some(true) {
                return Ok(None);
            }
            let written = write(link, index, was, name, wanted, &models)?;
            let plays = is_untouched(link, seen.as_deref(), index)?;
            if is_playing && plays == Some(true) {
                link.load_preset(index)?;
                return Ok(Some((written, link.preset_names()?, Plays::Loaded)));
            }
            let plays = if plays.is_some() {
                Plays::Older
            } else {
                Plays::Another
            };
            Ok(Some((written, link.preset_names()?, plays)))
        })?;
        // Even if it went wrong there may be something else in it now.
        self.unknown.insert(index);
        let Some((written, names, plays)) = outcome else {
            self.read_at = Some(std::time::Instant::now());
            return changing();
        };
        self.take_names(names);
        if plays == Plays::Older {
            // It has to be compared with what the slot has now, or the next one to save would undo this unawares.
            self.missed = true;
            self.sent_under = true;
            self.read_at = Some(std::time::Instant::now());
        }
        if plays == Plays::Loaded {
            self.edits.loaded();
            self.forget_changes();
            self.state.edited = false;
            self.state.epoch += 1;
            self.read_at = Some(std::time::Instant::now());
        }
        Ok(match written {
            Written::Right(slot) => self.sent(edit, &slot),
            Written::Wrong { is_back } => {
                let rest = if is_back {
                    "The old version is back."
                } else {
                    "Check it on the pedal. The old version is in your backups."
                };
                let words = format!("{} did not come out right. {rest}", slot_label(index));
                Tried::Answered(Answer::Failed { words })
            }
        })
    }

    /// The slot has it. Remember that, for when the phone does not hear of it.
    fn sent(&self, edit: &Edit, now: &Slot) -> Tried {
        let fingerprint = now.fingerprint();
        if let Err(problem) = self.library.note_sent(&edit.mark(), &fingerprint) {
            // Sending it again finds out that the slot has it.
            crate::log::warn(format_args!("What was sent could not be noted: {problem}"));
        }
        Tried::Answered(done(edit, fingerprint))
    }
}

fn done(edit: &Edit, fingerprint: String) -> Answer {
    let what = match edit.what {
        What::Change => "has your changes now",
        What::Delete => "is empty now",
    };
    let words = format!("{} {what}.", slot_label(edit.slot));
    let at = chrono::Local::now().timestamp();
    Answer::Done {
        fingerprint,
        at,
        words,
    }
}

/// Nothing speaks against it, as far as that can be known before it is tried.
fn ready(edit: &Edit) -> Tried {
    let words = format!("{} can get this.", slot_label(edit.slot));
    Tried::Answered(Answer::Ready { words })
}

fn refused(words: &str) -> Tried {
    let words = words.into();
    Tried::Answered(Answer::Refused { words })
}

/// Whether this slot still plays as it was `seen`. `None` if it is another slot that plays.
fn is_untouched(
    link: &mut Link,
    seen: Option<&Preset>,
    index: usize,
) -> hx_usb::Result<Option<bool>> {
    if link.info()?.preset != index {
        return Ok(None);
    }
    let Some(seen) = seen else {
        return Ok(Some(false)); // another one played when this began
    };
    Ok(Some(is_same(seen, &link.loaded_preset()?)))
}

/// Write a slot and read it back. If it is not as wanted, put back what was there.
fn write(
    link: &mut Link,
    index: usize,
    was: &Slot,
    name: &str,
    wanted: Option<&Preset>,
    models: &Models,
) -> hx_usb::Result<Written> {
    let before = link.preset_names()?;
    store(link, index, name, wanted)?;
    let now = Slot::read(link, index)?;
    let others = |names: &[String]| {
        let mut names = names.to_vec();
        names.remove(index);
        names
    };
    let has_name = wanted.is_none() || now.name == name;
    let is_right = is_kept(wanted, now.bytes.as_deref(), models);
    if has_name && is_right && others(&before) == others(&link.preset_names()?) {
        if wanted.map(Preset::encode) != now.bytes {
            crate::log::info(format_args!(
                "The pedal keeps {} in its own way, but all in it is right.",
                slot_label(index)
            ));
        }
        return Ok(Written::Right(now));
    }
    let Some(old) = was.bytes.as_deref().map(Preset::parse) else {
        store(link, index, &was.name, None)?;
        let now = Slot::read(link, index)?;
        let is_back = now.name == was.name && now.bytes.is_none();
        return Ok(Written::Wrong { is_back });
    };
    // One that the app cannot read cannot be sent either.
    if let Some(old) = &old {
        store(link, index, &was.name, Some(old))?;
    }
    let now = Slot::read(link, index)?;
    let is_back = now.name == was.name
        && old.is_some_and(|old| is_kept(Some(&old), now.bytes.as_deref(), models));
    Ok(Written::Wrong { is_back })
}

/// Write a slot. If the pedal refuses, reading it back tells what it has.
fn store(link: &mut Link, index: usize, name: &str, preset: Option<&Preset>) -> hx_usb::Result<()> {
    match link.store(index, name, preset) {
        Err(Error::Device(code)) => {
            crate::log::warn(format_args!("The pedal refused a preset: {code}"));
        }
        other => other?,
    }
    // What it announces while writing is not about what is playing.
    link.announcements().map(|_| ())
}

/// Whether the pedal has what it was sent. It may write some of it in its own way.
fn is_kept(sent: Option<&Preset>, read: Option<&[u8]>, models: &Models) -> bool {
    let (Some(sent), Some(bytes)) = (sent, read) else {
        return sent.is_none() && read.is_none();
    };
    if sent.encode() == bytes {
        return true;
    }
    let Some(read) = Preset::parse(bytes) else {
        return false;
    };
    let described = |preset: &Preset| Description::of("", Some(&preset.encode()), models);
    !differs(&read, sent)
        && elsewhere(&read, sent).is_empty()
        && own_of_active(&read) == own_of_active(sent)
        && fork_of(&read) == fork_of(sent)
        && described(&read).is_same(&described(sent))
}
