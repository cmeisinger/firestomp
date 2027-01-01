//! Putting a phone's offline edit into its slot, without ever losing a sound: nothing that somebody may not know of is
//! replaced, what is replaced is copied first, and what was written is read back.

use hx_proto::Preset;
use hx_usb::Error;

use super::Pedal;
use super::description::{Description, Unfit, fit};
use super::layout::{fork_of, has_blocks};
use super::link::Link;
use crate::backup::{Kind, Library, stored_in};
use crate::device::{Device, Result, is_unnamed, preset_name, slot_label};
use crate::edits::{differs, elsewhere};
use crate::fingerprint::fingerprint;
use crate::models::Models;
use crate::offline_edits::{Answer, Edit, Held, There, Tried, What, Why};

const GONE: &str = "The version you started from is in none of the backups any more.";
const NO_ORIGINAL: &str =
    "The preset that this was copied from is in none of the backups any more.";
const NO_BASE: &str = "The phone did not say what this was made from.";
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
            return words(
                "The preset that is playing has changes that are not saved. Save them first, or load another preset."
                    .into(),
            );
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
                self.in_words(&now).is_same(wanted)
            }
        };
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
            Some(wanted) if edit.what == What::Change => match self.make(edit, wanted, &now, other)
            {
                Ok(preset) => (wanted.name.as_str(), Some(preset)),
                Err(Unfit::OtherBlocks(why)) => {
                    let words = why.into();
                    return Ok(Tried::OtherBlocks(Answer::Refused { words }));
                }
                Err(Unfit::Never(why)) => return Ok(refused(&why)),
            },
            _ => (now.name.as_str(), None),
        };
        self.write_edit(edit, &now, name, wanted.as_ref(), playing == index)
    }

    /// Whether an empty slot is playing, and nobody has built anything there. The app calls that unsaved after it was
    /// started, but there is nothing to lose.
    fn is_on_nothing(&mut self) -> Result<bool> {
        let playing = self.state.preset;
        Ok(self.state.blocks.is_empty() && self.ask(|link| link.stored_bytes(playing))?.is_none())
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
                return Some((Why::Taken, format!("{label} is in use.")));
            }
        } else if !is_known && !is_agreed {
            return Some(if edit.fingerprint.is_none() {
                let words =
                    format!("{label} may have changed since the copy on your phone was made.");
                (Why::Unknown, words)
            } else {
                (
                    Why::Changed,
                    format!("{label} has changed since the copy on your phone was made."),
                )
            });
        }
        (playing == edit.slot && !edit.even_playing).then(|| {
            (
                Why::Playing,
                format!("{label} is playing now, and would change right away."),
            )
        })
    }

    /// The one other slot that has what the edit began from. Only those with its name are read, as all would take
    /// long.
    fn moved_to(&mut self, edit: &Edit) -> Result<Option<usize>> {
        let (Some(wanted), Some(stored)) = (&edit.fingerprint, &edit.stored) else {
            return Ok(None);
        };
        let found = self.ask(|link| {
            let names = link.preset_names()?;
            let mut found = vec![];
            for (index, name) in names.iter().enumerate() {
                let is_candidate = index != edit.slot && *name == stored.name && !is_unnamed(name);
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

    /// The preset that is wanted, made from the bytes of what the edit began from.
    fn make(
        &self,
        edit: &Edit,
        wanted: &Description,
        now: &Slot,
        other: Option<Held>,
    ) -> std::result::Result<Preset, Unfit> {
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
            None // it can only be a copy of another one
        } else {
            let base = edit.base.as_ref().ok_or(NO_BASE)?;
            if !self.in_words(now).is_same(base) {
                return Err(UNKNOWN_BASE.into());
            }
            now.bytes.clone()
        };
        let bytes = bytes.ok_or(Unfit::OtherBlocks(
            "New presets cannot be sent yet, only copies of others.",
        ))?;
        fit(&bytes, wanted, &self.models)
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
        let copy = || {
            let mut copy = self.library.begin(&self.state.device, Kind::Replaced)?;
            copy.add(index, &was.name, was.bytes.as_deref())?;
            if !copy.holds(index, &was.name, was.bytes.as_deref())? {
                return Err("The copy did not come out right.".into());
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
            let written = write(link, index, was, name, wanted, &models)?;
            if is_playing {
                link.load_preset(index)?;
            }
            Ok(Some((written, link.preset_names()?)))
        })?;
        // Even if it went wrong there may be something else in it now.
        self.unknown.insert(index);
        let Some((written, names)) = outcome else {
            let words = format!("{} was changing just then. Try again.", slot_label(index));
            return Ok(Tried::Answered(Answer::Wait { words }));
        };
        self.take_names(names);
        if is_playing {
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

fn refused(words: &str) -> Tried {
    let words = words.into();
    Tried::Answered(Answer::Refused { words })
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
        && fork_of(&read) == fork_of(sent)
        && described(&read).is_same(&described(sent))
}
