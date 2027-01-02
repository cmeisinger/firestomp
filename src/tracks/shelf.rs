//! Keeps the songs as files on the server, and what is known about each of them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::device::Move;
use crate::keeping::{keep, or_put_aside, put_aside, read_kept, remove};
use crate::log;
use crate::pitch::RATE;
use crate::xl::PRESETS;

use super::sound::LONGEST;

/// The list of the songs, in the server's own folder.
pub(crate) const LIST: &str = "tracks.json";
/// The folder with the songs themselves. Each is called by its ID there.
pub(crate) const FOLDER: &str = "tracks";
/// The largest song, in bytes.
pub(crate) const LARGEST: u64 = 200 * 1024 * 1024;
/// How much all songs together may take, so that the backups keep some room.
const LARGEST_ALL: u64 = 5 * 1024 * 1024 * 1024;
/// How many songs come back from S3 at most. The list there could have been written by anybody.
const MOST: usize = 1000;
const LONGEST_NAME: usize = 100;
/// How many songs can be on their way at once, and how long one may stand still.
const MOST_COMING: usize = 4;
const FORGOTTEN: Duration = Duration::from_mins(2);
/// How many of those that could not be used are remembered, for a phone that missed the answer.
const MOST_REFUSED: usize = 10;
/// How loud a new one is, from 0 to 100. An amp gets loud, so this is quiet.
const QUIET: u8 = 30;
/// How slow and how fast a song can go, in percent. Further away, it sounds bad.
const SLOWEST: u8 = 50;
const FASTEST: u8 = 120;
/// How much faster a loop can get each time around, in percent.
const LARGEST_STEP: u8 = 20;
/// The shortest part that can be repeated, in seconds.
const SHORTEST: f64 = 0.5;

const GONE: &str = "That track is no longer there.";
const FULL: &str = "The server keeps 5 GB of tracks at most. Delete some first.";
const NOT_DELETED: &str = "The track could not be deleted from the server. Try again.";
const NOT_STORED: &str = "The track could not be stored on the server. Its storage may be full.";

/// What is known about a song.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Made up here, never by whoever sends the song, as it is the name of a file.
    pub id: String,
    pub name: String,
    pub seconds: f64,
    pub bytes: u64,
    /// From 0 to 100.
    pub volume: u8,
    /// How fast it plays, in percent. Lists from before this was there do not have it.
    #[serde(default = "as_recorded")]
    pub tempo: u8,
    /// The part to repeat, from one second to another.
    #[serde(rename = "loop")]
    pub repeat: Option<[f64; 2]>,
    /// The slot of the preset to play it with. Older versions can still read the list, but forget this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<u8>,
    /// Begin the loop slower, and get faster each time around. Older versions forget this too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trainer: Option<Trainer>,
}

/// How a loop gets faster, until it is at the tempo of its song. Both are in percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trainer {
    pub from: u8,
    pub step: u8,
}

impl Trainer {
    fn is_fine(self) -> bool {
        (SLOWEST..=FASTEST).contains(&self.from) && (1..=LARGEST_STEP).contains(&self.step)
    }
}

fn as_recorded() -> u8 {
    100
}

impl Track {
    /// Whether all of it makes sense. What comes back from S3 could have been written by anybody.
    fn is_fine(&self) -> bool {
        let is_digit = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        self.id.len() == 16
            && self.id.bytes().all(is_digit)
            && named(&self.name).is_ok_and(|name| name == self.name)
            && self.seconds > 0.0
            && self.seconds <= (LONGEST / RATE) as f64
            && self.bytes <= LARGEST
            && self.volume <= 100
            && (SLOWEST..=FASTEST).contains(&self.tempo)
            && self.repeat.is_none_or(|part| self.has(part))
            && self.preset.is_none_or(is_slot)
            && self.trainer.is_none_or(Trainer::is_fine)
    }

    /// Something of this length that is in no list, and plays as loud as it was recorded.
    pub(crate) fn at_full_volume(id: String, seconds: f64) -> Self {
        Self {
            id,
            name: String::new(),
            seconds,
            bytes: 0,
            volume: 100,
            tempo: as_recorded(),
            repeat: None,
            preset: None,
            trainer: None,
        }
    }

    fn has(&self, [from, to]: [f64; 2]) -> bool {
        from >= 0.0 && to - from >= SHORTEST && to <= self.seconds
    }
}

fn is_slot(preset: u8) -> bool {
    usize::from(preset) < PRESETS
}

/// What is in the list's file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub tracks: Vec<Track>,
    /// Whether left and right stay apart. Otherwise both sides get everything, for an amp with one speaker.
    pub stereo: bool,
}

/// A song that is on its way here.
struct Coming {
    name: String,
    size: u64,
    /// How much of it is here.
    has: u64,
    touched: Instant,
}

impl Coming {
    /// Whether all of it is here, and somebody listens to it.
    fn is_whole(&self) -> bool {
        self.has == self.size
    }
}

/// What came of a piece of a song.
#[derive(Debug, PartialEq)]
pub enum Piece {
    /// More has to come, from this place on.
    More(u64),
    /// All of it is here, in this file, and can be listened to.
    Last(PathBuf),
    /// All of it is here, but it is not certain yet that it can be played.
    Checking,
    /// It is in the list already.
    Done,
}

pub struct Shelf {
    home: PathBuf,
    pub kept: Kept,
    /// The list had tracks that made no sense, so it is shorter than it was.
    pub is_missing_some: bool,
    coming: BTreeMap<String, Coming>,
    /// The last ones that could not be used, and why.
    refused: VecDeque<(String, String)>,
}

impl Shelf {
    /// Read the list, if there is one. If some of it makes no sense, the rest is used.
    pub fn load(home: PathBuf) -> Self {
        let list = home.join(LIST);
        let kept: Option<Kept> = or_put_aside(&list, read_kept(&list));
        let mut kept = kept.unwrap_or_default();
        let had = kept.tracks.len();
        kept.tracks.retain(Track::is_fine);
        let is_missing_some = kept.tracks.len() < had;
        if is_missing_some {
            log::error(format_args!("{LIST} has a track that makes no sense."));
            put_aside(&list);
            if let Err(error) = keep(&list, &kept) {
                log::error(format_args!("The tracks could not be stored: {error}"));
            }
        }
        // What was on its way when the server stopped.
        for file in fs::read_dir(home.join(FOLDER))
            .into_iter()
            .flatten()
            .flatten()
        {
            if file.path().extension().is_some_and(|end| end == "part") {
                let _ = fs::remove_file(file.path());
            }
        }
        Self {
            home,
            kept,
            is_missing_some,
            coming: BTreeMap::new(),
            refused: VecDeque::new(),
        }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn file(&self, id: &str) -> PathBuf {
        self.home.join(FOLDER).join(id)
    }

    fn part(&self, id: &str) -> PathBuf {
        self.home.join(FOLDER).join(format!("{id}.part"))
    }

    pub fn find(&self, id: &str) -> Result<&Track, String> {
        let found = self.kept.tracks.iter().find(|track| track.id == id);
        found.ok_or_else(|| GONE.into())
    }

    /// Write the list down.
    pub fn store(&self) -> Result<(), String> {
        let stored = keep(&self.home.join(LIST), &self.kept);
        stored.map_err(|e| format!("The tracks could not be stored: {e}"))
    }

    /// Change something, and write it down. Without that, nothing has changed.
    fn change(
        &mut self,
        change: impl FnOnce(&mut Kept) -> Result<(), String>,
    ) -> Result<(), String> {
        let before = self.kept.clone();
        let result = change(&mut self.kept).and_then(|()| self.store());
        if result.is_err() {
            self.kept = before;
        }
        result
    }

    /// The same for one song.
    fn change_one(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut Track) -> Result<(), String>,
    ) -> Result<(), String> {
        self.change(|kept| {
            let found = kept.tracks.iter_mut().find(|track| track.id == id);
            change(found.ok_or(GONE)?)
        })
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = named(name)?;
        self.change_one(id, |track| {
            track.name = name;
            Ok(())
        })
    }

    /// Repeat a part of it from now on, or all of it only once.
    pub fn repeat(&mut self, id: &str, part: Option<[f64; 2]>) -> Result<(), String> {
        self.change_one(id, |track| {
            // The page rounds, and may be a little past the end.
            let part = part.map(|[from, to]| [from.max(0.0), to.min(track.seconds)]);
            if !part.is_none_or(|part| track.has(part)) {
                return Err("A loop has to be at least half a second long.".into());
            }
            track.repeat = part;
            Ok(())
        })
    }

    /// Have its loop get faster each time around, or no longer.
    pub fn train(&mut self, id: &str, trainer: Option<Trainer>) -> Result<(), String> {
        if !trainer.is_none_or(Trainer::is_fine) {
            return Err("A loop cannot get faster like that.".into());
        }
        self.change_one(id, |track| {
            track.trainer = trainer;
            Ok(())
        })
    }

    /// Play it with the preset in this slot from now on, or with whatever is on.
    pub fn set_preset(&mut self, id: &str, preset: Option<u8>) -> Result<(), String> {
        if !preset.is_none_or(is_slot) {
            return Err("There is no such preset.".into());
        }
        self.change_one(id, |track| {
            track.preset = preset;
            Ok(())
        })
    }

    /// Presets were moved, or one is gone: `now` says where the one in each slot is. Whether that changed anything.
    fn follow(&mut self, now: impl Fn(u8) -> Option<u8>) -> Result<bool, String> {
        let is_same = |track: &Track| track.preset.and_then(&now) == track.preset;
        if self.kept.tracks.iter().all(is_same) {
            return Ok(false);
        }
        self.change(|kept| {
            for track in &mut kept.tracks {
                track.preset = track.preset.and_then(&now);
            }
            Ok(())
        })?;
        Ok(true)
    }

    /// A preset was moved, so the tracks go on with it, and so do those of the ones that made room.
    pub fn follow_move(&mut self, going: Move) -> Result<bool, String> {
        self.follow(|slot| u8::try_from(going.now_in(slot.into())).ok())
    }

    /// The preset in this slot is gone.
    pub fn forget_preset(&mut self, gone: u8) -> Result<bool, String> {
        self.follow(|slot| (slot != gone).then_some(slot))
    }

    pub fn set_stereo(&mut self, stereo: bool) -> Result<(), String> {
        self.change(|kept| {
            kept.stereo = stereo;
            Ok(())
        })
    }

    /// Not written down yet, as this changes many times while somebody moves the slider.
    pub fn set_volume(&mut self, id: &str, volume: u8) -> Result<(), String> {
        let found = self.kept.tracks.iter_mut().find(|track| track.id == id);
        found.ok_or(GONE)?.volume = volume.min(100);
        Ok(())
    }

    /// The same for how fast it plays.
    pub fn set_tempo(&mut self, id: &str, tempo: u8) -> Result<(), String> {
        let found = self.kept.tracks.iter_mut().find(|track| track.id == id);
        found.ok_or(GONE)?.tempo = tempo.clamp(SLOWEST, FASTEST);
        Ok(())
    }

    /// The file goes first. That makes room for the list, which could not be written on a full disk otherwise.
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        self.find(id)?;
        remove(&self.file(id)).map_err(|error| {
            log::error(format_args!("A track could not be deleted: {error}"));
            NOT_DELETED
        })?;
        self.kept.tracks.retain(|track| track.id != id);
        self.store()
    }

    /// How much there is, with what is on its way.
    fn size(&self) -> u64 {
        let here = self.kept.tracks.iter().map(|track| track.bytes);
        here.chain(self.coming.values().map(|song| song.size)).sum()
    }

    /// Get ready for a song of so many bytes. Gives the ID it will have.
    pub fn begin(&mut self, name: &str, size: u64) -> Result<String, String> {
        let name = named(name)?;
        let coming = std::mem::take(&mut self.coming);
        for (id, song) in coming {
            if song.is_whole() || song.touched.elapsed() < FORGOTTEN {
                self.coming.insert(id, song);
            } else {
                let _ = fs::remove_file(self.part(&id));
            }
        }
        if size == 0 {
            return Err("That file is empty.".into());
        }
        if size > LARGEST {
            return Err("A track can have 200 MB at most. An MP3 of it is much smaller.".into());
        }
        if self.size() + size > LARGEST_ALL {
            return Err(FULL.into());
        }
        if self.coming.len() >= MOST_COMING {
            return Err("Other tracks are being added. Try again when they are done.".into());
        }
        let number = getrandom::u64().map_err(|e| format!("No name for the file: {e}"))?;
        let id = format!("{number:016x}");
        fs::create_dir_all(self.home.join(FOLDER))
            .and_then(|()| File::create_new(self.part(&id)))
            .map_err(|_| NOT_STORED)?;
        let song = Coming {
            name,
            size,
            has: 0,
            touched: Instant::now(),
        };
        self.coming.insert(id.clone(), song);
        Ok(id)
    }

    /// Take in the next piece of a song. One that is not the next changes nothing. A phone that missed
    /// the last answer asks again, so what came of the song is said again too.
    pub fn take(&mut self, id: &str, at: u64, bytes: &[u8]) -> Result<Piece, String> {
        if self.find(id).is_ok() {
            return Ok(Piece::Done);
        }
        if let Some((_, problem)) = self.refused.iter().find(|(refused, _)| refused == id) {
            return Err(problem.clone());
        }
        let file = self.part(id);
        let song = self.coming.get_mut(id).ok_or(GONE)?;
        song.touched = Instant::now();
        if song.is_whole() {
            return Ok(Piece::Checking);
        }
        if at != song.has {
            return Ok(Piece::More(song.has));
        }
        let has = at + bytes.len() as u64;
        let is_too_much = has > song.size;
        let written = !is_too_much
            && OpenOptions::new()
                .append(true)
                .open(&file)
                .and_then(|mut file| file.write_all(bytes))
                .is_ok();
        if !written {
            let problem = if is_too_much {
                "The file changed while it was sent. Try again."
            } else {
                NOT_STORED
            };
            self.refuse(id, problem);
            return Err(problem.into());
        }
        song.has = has;
        Ok(if song.is_whole() {
            Piece::Last(file)
        } else {
            Piece::More(has)
        })
    }

    /// A song cannot be used, for this reason.
    pub fn refuse(&mut self, id: &str, problem: &str) {
        if self.coming.remove(id).is_some() {
            let _ = fs::remove_file(self.part(id));
            self.refused.truncate(MOST_REFUSED - 1);
            self.refused.push_front((id.into(), problem.into()));
        }
    }

    /// All of it is here, and it has so many samples.
    pub fn finish(&mut self, id: &str, samples: usize) -> Result<(), String> {
        let song = self.coming.get(id).ok_or(GONE)?;
        let track = Track {
            id: id.into(),
            name: song.name.clone(),
            seconds: samples as f64 / RATE as f64,
            bytes: song.size,
            volume: QUIET,
            tempo: as_recorded(),
            repeat: None,
            preset: None,
            trainer: None,
        };
        let result = fs::rename(self.part(id), self.file(id))
            .map_err(|_| NOT_STORED.into())
            .and_then(|()| {
                self.change(|kept| {
                    kept.tracks.push(track);
                    Ok(())
                })
            });
        if let Err(problem) = &result {
            let _ = fs::remove_file(self.file(id));
            self.refuse(id, problem);
        }
        self.coming.remove(id);
        result
    }

    /// Which of these are not here, and would fit. Also whether there are some that would not.
    pub fn missing(&self, others: Vec<Track>) -> (Vec<Track>, bool) {
        let (mut size, mut is_full) = (self.size(), false);
        let mut missing: Vec<Track> = vec![];
        let here = self.kept.tracks.iter().map(|track| track.id.clone());
        let mut known: BTreeSet<String> = here.collect();
        for track in others.into_iter().filter(Track::is_fine) {
            if known.contains(&track.id) {
                continue;
            }
            if size + track.bytes > LARGEST_ALL || known.len() >= MOST {
                is_full = true;
                continue;
            }
            size += track.bytes;
            known.insert(track.id.clone());
            missing.push(track);
        }
        (missing, is_full)
    }

    /// Take in these, of which the files are in their places by now. Says how many are new.
    pub fn add(&mut self, tracks: Vec<Track>) -> Result<usize, String> {
        let (mut tracks, _) = self.missing(tracks);
        tracks.retain(|track| self.file(&track.id).is_file());
        let count = tracks.len();
        if count > 0 {
            self.change(|kept| {
                kept.tracks.extend(tracks);
                Ok(())
            })?;
        }
        Ok(count)
    }
}

/// A name without what does not show, and not too long.
fn named(name: &str) -> Result<String, String> {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(LONGEST_NAME).collect();
    let name = name.trim_end();
    if name.is_empty() {
        return Err("A track needs a name.".into());
    }
    Ok(name.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(name: &str) -> Shelf {
        let home = format!("firewalker-shelf-{name}-{}", std::process::id());
        let home = std::env::temp_dir().join(home);
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        Shelf::load(home)
    }

    fn put(shelf: &mut Shelf, name: &str) -> String {
        let id = shelf.begin(name, 4).unwrap();
        let last = Piece::Last(shelf.part(&id));
        assert_eq!(shelf.take(&id, 0, b"song"), Ok(last));
        shelf.finish(&id, 10 * RATE).unwrap();
        id
    }

    #[test]
    fn a_song_comes_in_pieces_and_stays() {
        let mut shelf = shelf("pieces");
        let id = shelf.begin("  Blues in A\n", 6).unwrap();
        assert_eq!(shelf.take(&id, 0, b"abc"), Ok(Piece::More(3)));
        assert_eq!(shelf.take(&id, 0, b"abc"), Ok(Piece::More(3)), "sent again");
        assert_eq!(
            shelf.take(&id, 5, b"f"),
            Ok(Piece::More(3)),
            "one is missing"
        );
        assert!(matches!(shelf.take(&id, 3, b"def"), Ok(Piece::Last(_))));
        assert_eq!(shelf.take(&id, 3, b"def"), Ok(Piece::Checking));
        shelf.finish(&id, 3 * RATE).unwrap();
        assert_eq!(shelf.take(&id, 3, b"def"), Ok(Piece::Done));
        assert_eq!(fs::read(shelf.file(&id)).unwrap(), b"abcdef");
        shelf.rename(&id, "Slow blues").unwrap();
        shelf.repeat(&id, Some([1.0, 3.01])).unwrap();
        shelf.set_stereo(true).unwrap();

        let again = Shelf::load(shelf.home.clone());
        assert_eq!(again.kept, shelf.kept);
        let track = again.find(&id).unwrap();
        assert_eq!((track.name.as_str(), track.seconds), ("Slow blues", 3.0));
        assert_eq!((track.volume, track.repeat), (QUIET, Some([1.0, 3.0])));
        shelf.delete(&id).unwrap();
        assert!(!shelf.file(&id).exists() && shelf.find(&id).is_err());
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn what_makes_no_sense_is_refused() {
        let mut shelf = shelf("refused");
        let id = put(&mut shelf, "One");
        for (name, size) in [("", 5), (" \n", 5), ("x", 0), ("x", LARGEST + 1)] {
            assert!(shelf.begin(name, size).is_err(), "{name:?} {size}");
        }
        assert!(shelf.rename(&id, " ").is_err());
        for part in [[1.0, 1.2], [3.0, 1.0], [11.0, 12.0]] {
            assert!(shelf.repeat(&id, Some(part)).is_err(), "{part:?}");
        }
        assert_eq!(shelf.find(&id).unwrap().repeat, None);
        for gone in ["../One", "", "0000000000000000"] {
            assert!(shelf.rename(gone, "x").is_err() && shelf.delete(gone).is_err());
            assert!(shelf.take(gone, 0, b"x").is_err() && shelf.finish(gone, 1).is_err());
        }
        let more = shelf.begin("Too much", 3).unwrap();
        assert!(shelf.take(&more, 0, b"1234").is_err());
        assert!(!shelf.part(&more).exists(), "nothing of it stays");
        let again = shelf.take(&more, 0, b"1234").unwrap_err();
        assert!(again.starts_with("The file changed"), "{again}");
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn a_track_is_deleted_although_the_list_cannot_be_written() {
        let mut shelf = shelf("full");
        let id = put(&mut shelf, "One");
        // A folder in place of a file cannot be removed like one.
        let file = shelf.file(&id);
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        assert_eq!(shelf.delete(&id), Err(NOT_DELETED.into()));
        assert!(shelf.find(&id).is_ok(), "it stays in the list");
        fs::remove_dir(&file).unwrap();
        fs::write(&file, "song").unwrap();
        // Nor can the list be written there.
        let list = shelf.home.join(LIST);
        fs::remove_file(&list).unwrap();
        fs::create_dir(&list).unwrap();
        assert!(shelf.delete(&id).is_err());
        assert!(!file.exists() && shelf.find(&id).is_err());
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn a_track_goes_where_its_preset_goes() {
        let mut shelf = shelf("presets");
        let ids = ["One", "Two", "Three"].map(|name| put(&mut shelf, name));
        assert!(!shelf.forget_preset(0).unwrap(), "none has one yet");
        shelf.set_preset(&ids[0], Some(1)).unwrap();
        shelf.set_preset(&ids[1], Some(3)).unwrap();
        assert!(shelf.set_preset(&ids[2], Some(128)).is_err());
        assert!(shelf.set_preset("gone", Some(1)).is_err());
        let slots = |shelf: &Shelf| [0, 1, 2].map(|at| shelf.kept.tracks[at].preset);
        let going = |from, to, swap| Move { from, to, swap };
        assert!(shelf.follow_move(going(1, 3, false)).unwrap());
        assert_eq!(slots(&shelf), [Some(3), Some(2), None]);
        assert!(shelf.follow_move(going(3, 127, true)).unwrap());
        assert!(!shelf.follow_move(going(50, 60, false)).unwrap());
        assert_eq!(slots(&shelf), [Some(127), Some(2), None]);
        assert!(shelf.forget_preset(2).unwrap());
        let again = Shelf::load(shelf.home.clone());
        assert_eq!(slots(&again), [Some(127), None, None]);
        // Lists stay as they were for whoever does not use this.
        let list = fs::read_to_string(shelf.home.join(LIST)).unwrap();
        assert_eq!(list.matches("preset").count(), 1, "{list}");
        shelf.set_preset(&ids[0], None).unwrap();
        assert_eq!(slots(&shelf), [None; 3]);
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn there_is_only_so_much_room() {
        let mut shelf = shelf("room");
        let ids: Vec<_> = (0..MOST_COMING)
            .map(|_| shelf.begin("Coming", 5).unwrap())
            .collect();
        assert!(shelf.begin("One too many", 5).is_err());
        shelf.refuse(&ids[0], "x");
        let id = put(&mut shelf, "Large");
        shelf.kept.tracks[0].bytes = LARGEST_ALL - 100;
        assert_eq!(shelf.begin("No room", 200), Err(FULL.into()));
        // One that has not moved for long is given up.
        let song = shelf.coming.get_mut(&ids[1]).unwrap();
        song.touched = Instant::now().checked_sub(FORGOTTEN).unwrap();
        shelf.begin("Small", 5).unwrap();
        assert!(!shelf.part(&ids[1]).exists());
        // And one that was on its way when the server stopped is gone after that.
        shelf.kept.tracks[0].bytes = 4;
        shelf.store().unwrap();
        let again = Shelf::load(shelf.home.clone());
        let files = fs::read_dir(shelf.home.join(FOLDER)).unwrap().count();
        assert_eq!((files, again.kept.tracks.len()), (1, 1));
        assert!(again.file(&id).exists());
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn only_what_is_missing_comes_back() {
        let mut shelf = shelf("back");
        let id = put(&mut shelf, "Here");
        let here = shelf.find(&id).unwrap().clone();
        let other = |id: &str, bytes| Track {
            id: id.into(),
            name: "There".into(),
            bytes,
            ..here.clone()
        };
        let good = other("00000000000000aa", 4);
        let large: Vec<_> = (0..30)
            .map(|n| other(&format!("{n:016x}"), LARGEST))
            .collect();
        let bad = [
            other("../../passcode.t", 4),
            other("00000000000000AA", 4),
            Track {
                volume: 101,
                ..good.clone()
            },
            Track {
                tempo: 10,
                ..good.clone()
            },
            Track {
                seconds: f64::NAN,
                ..good.clone()
            },
            Track {
                name: "a\nb".into(),
                ..good.clone()
            },
            Track {
                repeat: Some([5.0, 90.0]),
                ..good.clone()
            },
            Track {
                preset: Some(128),
                ..good.clone()
            },
            Track {
                trainer: Some(Trainer { from: 60, step: 0 }),
                ..good.clone()
            },
            Track {
                trainer: Some(Trainer { from: 40, step: 5 }),
                ..good.clone()
            },
        ];
        let all = bad
            .into_iter()
            .chain([here.clone(), good.clone(), good.clone()]);
        assert_eq!(shelf.missing(all.collect()), (vec![good.clone()], false));
        let (some, is_full) = shelf.missing(large);
        assert!(is_full && some.len() == 25);
        let many = (0..5000).map(|n| other(&format!("{n:016x}"), 1));
        let (some, is_full) = shelf.missing(many.collect());
        assert!(is_full && some.len() == MOST - 1);
        assert_eq!(shelf.add(vec![good.clone()]), Ok(0), "its file is not here");
        fs::write(shelf.file(&good.id), b"song").unwrap();
        assert_eq!(shelf.add(vec![good.clone(), here]), Ok(1));
        assert_eq!(shelf.kept.tracks.len(), 2);
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn a_damaged_list_is_put_aside_and_what_makes_sense_is_used() {
        let shelf = shelf("list");
        let list = shelf.home.join(LIST);
        let aside = list.with_extension("damaged");
        let one = |id: &str| {
            format!(r#"{{"id":"{id}","name":"x","seconds":1,"bytes":1,"volume":1,"loop":null}}"#)
        };
        let fine = "0123456789abcdef";
        let both = format!(
            r#"{{"stereo":true,"tracks":[{},{}]}}"#,
            one("../x"),
            one(fine)
        );
        for (text, left) in [("", 0), ("{", 0), (both.as_str(), 1)] {
            fs::write(&list, text).unwrap();
            let shelf = Shelf::load(shelf.home.clone());
            assert_eq!(shelf.kept.tracks.len(), left, "{text}");
            assert_eq!(shelf.is_missing_some, left > 0);
            assert_eq!(fs::read_to_string(&aside).unwrap(), text);
        }
        let again = Shelf::load(shelf.home.clone());
        assert!(again.kept.stereo && again.find(fine).is_ok() && !again.is_missing_some);
        fs::remove_dir_all(&shelf.home).unwrap();
    }
}
