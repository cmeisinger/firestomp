//! Putting presets and more on the pedal, from a backup, a file or another slot.

use std::collections::VecDeque;

use hx_proto::msgpack::Value;
use hx_proto::{Preset, rpc};
use serde_json::Value as Json;

use super::building::build;
use super::link::Link;
use super::settings::{setting_json, setting_value, write_setting};
use crate::backup::{Backup, Kept, Kind, Library, Piece, is_same_setting};
use crate::device::{Move, Result, slot_label};
use crate::edits::differs;

const IN_THE_NEWEST: &str =
    " What was there before is in the newest backup called “Replaced or deleted”.";

/// Restoring or importing, on its way. First everything is compared, and what
/// differs is copied. Only once those copies are safe is anything written. Then
/// it goes one piece at a time, reading each back.
pub(super) struct Restoring {
    source: Source,
    /// The move this is for, if it is one.
    going: Option<Move>,
    /// Slots that get another preset, and the slots to read those from.
    to_read: VecDeque<(usize, usize)>,
    pieces: Vec<Piece>,
    /// Pieces compared so far.
    compared: usize,
    names: Vec<String>,
    /// The pedal's own favorite blocks, once read.
    favorites: Option<Vec<Value>>,
    /// The copies of what is replaced, until they are finished.
    copies: Option<Backup>,
    /// Whether there were any.
    copied: bool,
    /// What to write, by place in `pieces`. For a preset, with what is there now.
    changes: Vec<(usize, Option<Vec<u8>>)>,
    written: usize,
    /// Settings the pedal did not take.
    refused: usize,
    /// The preset that was playing before one was put together, which is done by
    /// playing it.
    was_playing: Option<usize>,
}

/// Where the pieces come from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Backup,
    File,
    /// The pedal's own slots, copied before any is written to.
    Slots,
    /// One of them, which stays where it is as well.
    Slot,
}

impl Source {
    /// What is done with them: the past, and the present.
    fn verbs(self) -> (&'static str, &'static str) {
        match self {
            Source::Backup => ("restored", "Restoring"),
            Source::File => ("imported", "Importing"),
            Source::Slots => ("moved", "Moving"),
            Source::Slot => ("copied", "Copying"),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Source::Backup => "backup",
            Source::File => "file",
            Source::Slots | Source::Slot => "copy",
        }
    }
}

/// How far one step of a restore got.
pub(super) enum Step {
    More,
    /// All of it. These are the preset names now.
    Done {
        names: Vec<String>,
    },
}

impl Restoring {
    pub(super) fn new(pieces: Vec<Piece>, source: Source) -> Self {
        Self {
            source,
            going: None,
            to_read: VecDeque::new(),
            pieces,
            compared: 0,
            names: vec![],
            favorites: None,
            copies: None,
            copied: false,
            changes: vec![],
            written: 0,
            refused: 0,
            was_playing: None,
        }
    }

    /// Give a preset another slot, and those that make room for it.
    pub(super) fn moving(going: Move) -> Self {
        Self {
            going: Some(going),
            to_read: going.sources().into(),
            ..Self::new(vec![], Source::Slots)
        }
    }

    /// Put the preset of one slot in another one as well.
    pub(super) fn copying(from: usize, to: usize) -> Self {
        Self {
            to_read: [(to, from)].into(),
            ..Self::new(vec![], Source::Slot)
        }
    }

    pub(super) fn going(&self) -> Option<Move> {
        self.going
    }

    /// The preset to go back to, if others were played on the way.
    pub(super) fn was_playing(&self) -> Option<usize> {
        self.was_playing
    }

    /// Whether this preset was one of those replaced.
    pub(super) fn replaced(&self, index: usize) -> bool {
        self.changes
            .iter()
            .any(|(place, _)| matches!(&self.pieces[*place], Piece::Preset(p) if p.index == index))
    }

    /// What is said if the server stops before all is written.
    fn cut_short(&self) -> String {
        let doing = self.source.verbs().1;
        let mut words = format!(
            "{doing} was cut short, as the server stopped. The pedal may have only a part of it."
        );
        if self.copied {
            words += IN_THE_NEWEST;
        }
        words
    }

    /// How far it got before something went wrong, in words.
    pub(super) fn stopped(&self) -> String {
        let count = self.changes.len();
        let started = self.compared == self.pieces.len() && self.copies.is_none();
        if !started || count == 0 {
            return format!("Nothing was {}.", self.source.verbs().0);
        }
        let mut words = format!(
            "{} stopped after {} of {count}.",
            self.source.verbs().1,
            self.written
        );
        if self.copied {
            words += IN_THE_NEWEST;
        }
        words
    }

    /// Reading and comparing is the first fifth, and writing is the rest.
    pub(super) fn percent(&self) -> usize {
        let count = self.pieces.len() + self.to_read.len();
        if self.compared < count && self.going.is_some() {
            (self.pieces.len() + self.compared) * 10 / count
        } else if self.compared < count {
            self.compared * 20 / count
        } else {
            20 + self.written * 80 / self.changes.len().max(1)
        }
    }

    /// How it went, in words.
    pub(super) fn result(&self) -> String {
        if let Some(Move { to, .. }) = self.going {
            let mut presets = self.pieces.iter();
            let name = presets.find_map(|piece| match piece {
                Piece::Preset(p) if p.index == to => Some(p.name.as_str()),
                _ => None,
            });
            return format!("{} is in {} now.", name.unwrap_or_default(), slot_label(to));
        }
        if let (Source::Slot, [Piece::Preset(copy)]) = (self.source, &self.pieces[..]) {
            return format!("{} is in {} now too.", copy.name, slot_label(copy.index));
        }
        let count = |is: fn(&Piece) -> bool| {
            let changed = self.changes.iter();
            changed
                .filter(|(place, _)| is(&self.pieces[*place]))
                .count()
        };
        let counts = [
            (
                count(|p| matches!(p, Piece::Preset(_) | Piece::Built { .. })),
                "preset",
            ),
            (
                count(|p| matches!(p, Piece::Setting { .. })) - self.refused,
                "setting",
            ),
            (
                count(|p| matches!(p, Piece::Response { .. })),
                "impulse response",
            ),
            (
                count(|p| matches!(p, Piece::Favorite { .. })),
                "favorite block",
            ),
        ];
        let total: usize = counts.iter().map(|(n, _)| n).sum();
        let mut words: Vec<String> = counts
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, what)| format!("{n} {what}{}", if *n == 1 { "" } else { "s" }))
            .collect();
        let last = words.pop();
        let mut result = match (last, words.is_empty()) {
            (None, _) => format!(
                "Everything was already as it is in that {}.",
                self.source.name()
            ),
            (Some(last), true) => last,
            (Some(last), false) => format!("{} and {last}", words.join(", ")),
        };
        if total > 0 {
            let verb = if total == 1 { "was" } else { "were" };
            let done = self.source.verbs().0;
            result = format!("{result} {verb} {done} and checked.");
        }
        match self.refused {
            0 => {}
            1 => result += " The pedal did not take 1 setting.",
            n => result = format!("{result} The pedal did not take {n} settings."),
        }
        result
    }

    /// Do one piece. The outer error is the pedal's, the inner one is for people.
    pub(super) fn next(
        &mut self,
        link: &mut Link,
        library: &Library,
        device: &str,
    ) -> hx_usb::Result<Result<Step>> {
        if self.names.is_empty() {
            self.names = link.preset_names()?;
        }
        if let Some((index, source)) = self.to_read.pop_front() {
            let bytes = link.stored_bytes(source)?;
            // Found out now, while nothing is written yet.
            if bytes.as_deref().is_some_and(|b| Preset::parse(b).is_none()) {
                return Ok(Err(format!(
                    "The app cannot read the preset in {}.",
                    slot_label(source)
                )));
            }
            let name = self.names.get(source).cloned().unwrap_or_default();
            self.pieces.push(Piece::Preset(Kept { index, name, bytes }));
            return Ok(Ok(Step::More));
        }
        if self.compared < self.pieces.len() {
            let outcome = self.compare(link, library, device)?;
            self.compared += usize::from(outcome.is_ok());
            return Ok(outcome.map(|()| Step::More));
        }
        if let Some(copies) = self.copies.take() {
            // From here on the pedal is changed, so they have to be safe.
            self.copied = !copies.is_of_nothing();
            let safe = copies.finish();
            if safe.is_err() {
                self.changes.clear();
            }
            return Ok(safe.map(|_| Step::More));
        }
        let Some((place, was)) = self.changes.get(self.written) else {
            return self.check_names(link);
        };
        if self.written == 0 {
            library.note_writing(&self.cut_short());
        }
        let outcome = match &self.pieces[*place] {
            Piece::Preset(slot) => write(link, slot, was.as_deref(), self.source)?,
            Piece::Built {
                index,
                name,
                recipe,
            } => {
                if is_changed(link, *index, was.as_deref())? {
                    Err(changed_meanwhile(*index))
                } else {
                    if self.was_playing.is_none() {
                        self.was_playing = Some(link.info()?.preset);
                    }
                    build(link, *index, name, recipe)?
                }
            }
            Piece::Setting { id, value } => {
                self.refused += usize::from(!write_setting(link, *id, value)?);
                Ok(())
            }
            Piece::Response {
                slot,
                name,
                samples,
            } => {
                link.store_response(*slot, name, samples)?;
                let stored = link.response(*slot)?;
                // The pedal makes a short one up to length with silence.
                let (sound, rest) = stored.split_at(samples.len().min(stored.len()));
                if sound == samples && rest.iter().all(|sample| *sample == 0.0) {
                    Ok(())
                } else {
                    let source = self.source.name();
                    Err(format!(
                        "{name} does not match the {source} after writing it."
                    ))
                }
            }
            Piece::Favorite { name, block } => {
                let document = favorite_document(block);
                if let Some(document) = document.clone() {
                    link.add_favorite(name, document)?;
                }
                let there = all_favorites(link)?;
                if there.iter().any(|b| favorite_document(b) == document) {
                    Ok(())
                } else {
                    let source = self.source.name();
                    Err(format!(
                        "{name} does not match the {source} after writing it."
                    ))
                }
            }
        };
        self.written += usize::from(outcome.is_ok());
        Ok(outcome.map(|()| Step::More))
    }

    /// Look at one piece, and copy what is there if it is to be replaced.
    fn compare(
        &mut self,
        link: &mut Link,
        library: &Library,
        device: &str,
    ) -> hx_usb::Result<Result<()>> {
        let old = match &self.pieces[self.compared] {
            Piece::Preset(slot) => {
                let stored = link.stored_bytes(slot.index)?;
                // An empty slot has no name of its own.
                let same_name = self.names.get(slot.index) == Some(&slot.name);
                if stored == slot.bytes && (stored.is_none() || same_name) {
                    return Ok(Ok(()));
                }
                Old::Preset(stored)
            }
            Piece::Built { index, .. } => Old::Preset(link.stored_bytes(*index)?),
            Piece::Setting { id, value } => {
                let now = link.setting(*id)?;
                let Some(now) = now.and_then(|now| {
                    setting_value(&now, value)?;
                    setting_json(&now)
                }) else {
                    // Another version of the pedal's software may lack it.
                    return Ok(Ok(()));
                };
                if is_same_setting(&now, value) {
                    return Ok(Ok(()));
                }
                Old::Setting(now)
            }
            Piece::Response {
                slot,
                name,
                samples,
            } => {
                let listed = link.responses()?.into_iter().find(|(n, _)| n == slot);
                match listed {
                    Some((_, now)) => {
                        let sound = link.response(*slot)?;
                        if now == *name && sound == *samples {
                            return Ok(Ok(()));
                        }
                        Old::Response(now, sound)
                    }
                    None => Old::Nothing,
                }
            }
            Piece::Favorite { block, .. } => {
                if self.favorites.is_none() {
                    self.favorites = Some(all_favorites(link)?);
                }
                let document = favorite_document(block);
                let mut there = self.favorites.iter().flatten();
                if there.any(|b| favorite_document(b) == document) {
                    return Ok(Ok(()));
                }
                Old::Nothing
            }
        };
        Ok(self.keep(old, library, device))
    }

    /// Note that a piece is to be written, once what it replaces is copied.
    fn keep(&mut self, old: Old, library: &Library, device: &str) -> Result<()> {
        if self.copies.is_none() && !matches!(old, Old::Nothing) {
            self.copies = Some(library.begin(device, Kind::Replaced)?);
            self.copied = true;
        }
        let mut stored = None;
        if let Some(copies) = &mut self.copies {
            match (old, &self.pieces[self.compared]) {
                (
                    Old::Preset(bytes),
                    Piece::Preset(Kept { index, .. }) | Piece::Built { index, .. },
                ) => {
                    let name = self.names.get(*index).map_or("", String::as_str);
                    copies.add(*index, name, bytes.as_deref())?;
                    stored = bytes;
                }
                (Old::Setting(value), Piece::Setting { id, .. }) => copies.add_setting(*id, value),
                (Old::Response(name, samples), Piece::Response { slot, .. }) => {
                    copies.add_response(*slot, &name, &samples)?;
                }
                _ => {}
            }
        }
        self.changes.push((self.compared, stored));
        Ok(())
    }

    /// Names are not in the presets themselves, so check those too.
    fn check_names(&self, link: &mut Link) -> hx_usb::Result<Result<Step>> {
        let names = link.preset_names()?;
        for (place, _) in &self.changes {
            if let Piece::Preset(slot) = &self.pieces[*place]
                && slot.bytes.is_some()
                && names.get(slot.index) != Some(&slot.name)
            {
                let label = slot_label(slot.index);
                let source = self.source.name();
                return Ok(Err(format!("{label} is not named as in the {source}.")));
            }
        }
        Ok(Ok(Step::Done { names }))
    }
}

/// What a restore is to replace.
enum Old {
    Preset(Option<Vec<u8>>),
    Setting(Json),
    Response(String, Vec<f32>),
    Nothing,
}

/// Put one slot back, unless it is no longer what was copied, and check it.
fn write(
    link: &mut Link,
    slot: &Kept,
    was: Option<&[u8]>,
    source: Source,
) -> hx_usb::Result<Result<()>> {
    let (label, source) = (slot_label(slot.index), source.name());
    if is_changed(link, slot.index, was)? {
        return Ok(Err(changed_meanwhile(slot.index)));
    }
    let wanted = slot.bytes.as_deref().map(Preset::parse);
    if matches!(wanted, Some(None)) {
        return Ok(Err(format!("The {source}'s copy of {label} is damaged.")));
    }
    let wanted = wanted.flatten();
    link.store(slot.index, &slot.name, wanted.as_ref())?;
    let same = match (link.stored_preset(slot.index)?, &wanted) {
        (Some(stored), Some(wanted)) => !differs(&stored, wanted),
        (None, None) => true,
        _ => false,
    };
    Ok(if same {
        Ok(())
    } else {
        Err(format!(
            "{label} does not match the {source} after writing it. Check it on the pedal."
        ))
    })
}

/// Whether a slot is no longer as it was when it was copied.
fn is_changed(link: &mut Link, index: usize, was: Option<&[u8]>) -> hx_usb::Result<bool> {
    Ok(link.stored_bytes(index)?.as_deref() != was)
}

/// What to say then.
fn changed_meanwhile(index: usize) -> String {
    format!("{} was changed on the pedal meanwhile.", slot_label(index))
}

/// Every favorite block, as the pedal describes them.
fn all_favorites(link: &mut Link) -> hx_usb::Result<Vec<Value>> {
    let list = link.favorites()?;
    list.into_iter().map(|(n, _)| link.favorite(n)).collect()
}

/// A favorite block as HX Edit sends one, from how the pedal describes it. It is
/// the same wherever in the pedal's list the block is, so it also serves to
/// tell whether two are the same. `None` if this is not one.
pub(super) fn favorite_document(described: &Value) -> Option<Value> {
    const BLOCK: i64 = 64;
    const CONTENTS: i64 = 20;
    /// Only the pedal's answers have this, never what it is sent.
    const PLACE: i64 = 28;
    fn sorted(value: &Value) -> Value {
        match value {
            Value::Map(entries) => {
                let mut entries: Vec<_> = entries
                    .iter()
                    .map(|(k, v)| (k.clone(), sorted(v)))
                    .collect();
                entries.sort_by(|(a, _), (b, _)| a.cmp(b));
                Value::Map(entries)
            }
            other => other.clone(),
        }
    }
    described.get(rpc::key::NAME)?.as_str()?;
    described.get(BLOCK)?.get(CONTENTS)?;
    let mut document = sorted(described);
    if let Some(index) = document.get_mut(rpc::key::OBJECT_ID) {
        *index = Value::Int(0);
    }
    if let Some(Value::Map(block)) = document.get_mut(BLOCK) {
        block.retain(|(key, _)| key.as_i64() != Some(PLACE));
    }
    Some(document)
}
