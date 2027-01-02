//! Keeps the ideas as files on the server. Each has two: the finished sound, and the guitar alone.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::keeping::{keep, or_put_aside, read_kept, remove};
use crate::log;
use crate::pitch::RATE;

use super::mend::Moment;

/// The list of the ideas, in the server's own folder.
const LIST: &str = "ideas.json";
/// The folder with the ideas themselves.
pub(crate) const FOLDER: &str = "ideas";
const LONGEST_NAME: usize = 100;
/// How much all of them together may take, so that the backups keep some room.
const LARGEST_ALL: u64 = 5 * 1024 * 1024 * 1024;
/// How many there can be. Each phone gets the whole list after every change.
const MOST: usize = 1000;
/// How long the part of a WAV file is that says what is in the rest of it, in bytes.
const HEADER: u64 = 44;
/// More than the longest sound can have, in bytes: 16 minutes of the finished one.
pub(crate) const LARGEST: u64 = HEADER + MOST_SECONDS * RATE as u64 * 4;
/// More than the longest idea has.
const MOST_SECONDS: u64 = 16 * 60;
/// Nothing was made later than this, in seconds since 1970: the year 2100.
const LATEST: u64 = 4_102_444_800;

const GONE: &str = "That idea is no longer there.";
const FULL: &str = "The server keeps 5 GB of ideas at most. Delete some first.";
const TOO_MANY: &str = "The server keeps 1000 ideas at most. Delete some first.";
const DAMAGED: &str = "The copy of that idea on S3 is damaged.";
const NOT_DELETED: &str = "The idea could not be deleted from the server. Try again.";
const NOT_FINISHED: &str = "The idea could not be finished, as the server's storage had a problem. What was stored \
                            of it is kept, and the server tries again when it starts.";
const NOT_STORED: &str = "The idea could not be stored on the server. Its storage may be full.";

/// Which of its two sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// What came out of the pedal, left and right.
    Sound,
    /// What went into it, before any amp or effect.
    Guitar,
}

impl Which {
    const BOTH: [Self; 2] = [Self::Sound, Self::Guitar];

    /// How many channels it has, and how many bytes there are for each sample. The guitar alone gets more, as it is
    /// quieter and may go through an amp later.
    fn shape(self) -> (u16, u16) {
        match self {
            Self::Sound => (2, 2),
            Self::Guitar => (1, 3),
        }
    }

    /// How many bytes one moment takes.
    fn frame(self) -> u64 {
        let (channels, bytes) = self.shape();
        u64::from(channels * bytes)
    }

    /// The first bytes of its file, for so many moments.
    fn header(self, frames: u64) -> Vec<u8> {
        let (channels, bytes) = self.shape();
        let size = (frames * self.frame()) as u32;
        let each_second = RATE as u32 * self.frame() as u32;
        let mut header = b"RIFF".to_vec();
        header.extend((size + HEADER as u32 - 8).to_le_bytes());
        header.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        header.extend(channels.to_le_bytes());
        header.extend((RATE as u32).to_le_bytes());
        header.extend(each_second.to_le_bytes());
        header.extend((channels * bytes).to_le_bytes());
        header.extend((bytes * 8).to_le_bytes());
        header.extend(b"data");
        header.extend(size.to_le_bytes());
        header
    }

    /// This one out of what is kept.
    fn pick(self, all: &[Moment]) -> Vec<u8> {
        // The last bytes of a sample are the ones that count most.
        let skipped = size_of::<i32>() - usize::from(self.shape().1);
        let mut picked = vec![];
        for [left, right, guitar] in all {
            let wanted: &[&i32] = match self {
                Self::Sound => &[left, right],
                Self::Guitar => &[guitar],
            };
            for sample in wanted {
                picked.extend(sample.to_le_bytes().iter().skip(skipped));
            }
        }
        picked
    }
}

/// Whether this can be the id of an idea. It becomes part of the names of files.
pub(crate) fn is_id(id: &str) -> bool {
    let is_digit = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    id.len() == 16 && id.bytes().all(is_digit)
}

/// The file with one of the sounds of an idea, by its place in the server's own folder.
pub(crate) fn name_of(id: &str, which: Which) -> String {
    let which = match which {
        Which::Sound => "sound",
        Which::Guitar => "guitar",
    };
    format!("{FOLDER}/{id}-{which}.wav")
}

/// The small file that says what an idea is. It is for the copy in S3, where the list would be of no use: what is there
/// can be something else than what is here.
pub(crate) fn name_of_about(id: &str) -> String {
    format!("{FOLDER}/{id}.json")
}

/// What both files get of a piece of sound.
pub(super) struct Both([Vec<u8>; 2]);

impl Both {
    pub fn of(all: &[Moment]) -> Self {
        Self(Which::BOTH.map(|which| which.pick(all)))
    }
}

/// What is known about an idea.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Idea {
    /// Made up here, as it is in the names of the files.
    pub id: String,
    /// When it was begun, in seconds since 1970.
    pub made: u64,
    /// The slot and the name of the preset that was on when it began. Nothing if that is not known.
    pub preset: String,
    /// Until somebody gives it one, the phones call it by the two above.
    pub name: Option<String>,
    /// None for as long as it is recorded.
    pub seconds: f64,
}

impl Idea {
    fn is_fine(&self) -> bool {
        is_id(&self.id) && self.seconds >= 0.0
    }

    /// Read what the small file of this idea says.
    pub(crate) fn read(home: &Path, id: &str) -> Option<Self> {
        let read: Option<Self> = read_kept(&home.join(name_of_about(id))).ok()?;
        read.filter(|idea| idea.is_fine() && idea.id == id)
    }

    /// The same for one that somebody else may have written.
    pub(crate) fn from_outside(text: &str, id: &str) -> Option<Self> {
        let mut idea: Self = serde_json::from_str(text).ok()?;
        idea.preset = tidy(&idea.preset);
        idea.name = idea.name.map(|name| tidy(&name)).filter(|n| !n.is_empty());
        let is_likely = idea.made < LATEST && idea.seconds <= MOST_SECONDS as f64;
        (idea.is_fine() && is_likely && idea.id == id).then_some(idea)
    }

    /// One about which nothing else is known.
    fn unknown(id: &str, made: SystemTime) -> Self {
        Self {
            id: id.into(),
            made: seconds_since_1970(made),
            preset: String::new(),
            name: None,
            seconds: 0.0,
        }
    }

    pub(crate) fn made(&self) -> u64 {
        self.made
    }

    /// How many bytes its files take.
    fn size(&self) -> u64 {
        let frames = (self.seconds * RATE as f64) as u64;
        Which::BOTH.map(|which| frames * which.frame()).iter().sum()
    }
}

/// What came back of an idea.
pub(crate) struct Came {
    /// Nothing if nobody knows what it is.
    pub about: Option<Idea>,
    pub sound: PathBuf,
    pub guitar: Option<PathBuf>,
}

impl Came {
    /// Have it all on the disk, so that a power cut leaves no empty file in a place where a whole one belongs. That can
    /// take seconds on a memory card, so nothing else should have to wait for it.
    pub fn sync(&self) -> io::Result<()> {
        let mut files = self.guitar.iter().chain([&self.sound]);
        files.try_for_each(|file| OpenOptions::new().write(true).open(file)?.sync_all())
    }
}

/// How many moments are in a file, if it is one that could have been recorded here.
fn frames_in(file: &Path, which: Which) -> Option<u64> {
    let mut file = File::open(file).ok()?;
    let size = file.metadata().ok()?.len().checked_sub(HEADER)?;
    let mut start = [0; HEADER as usize];
    file.read_exact(&mut start).ok()?;
    let frames = size / which.frame();
    let is_whole = frames > 0 && size.is_multiple_of(which.frame()) && size < LARGEST;
    (is_whole && which.header(frames) == start).then_some(frames)
}

/// An idea that is being recorded.
pub(super) struct Taking {
    pub id: String,
    files: [File; 2],
}

impl Taking {
    pub fn write(&mut self, piece: &Both) -> io::Result<()> {
        let mut parts = self.files.iter_mut().zip(&piece.0);
        parts.try_for_each(|(file, part)| file.write_all(part))
    }

    /// Have it all on the disk, so that a power cut takes no more than what comes after this.
    pub fn sync(&self) -> io::Result<()> {
        self.files.iter().try_for_each(File::sync_data)
    }
}

pub(super) struct Shelf {
    home: PathBuf,
    pub ideas: Vec<Idea>,
}

impl Shelf {
    /// Read the list, and bring it in line with the files. What was being recorded when the power went is there up to
    /// then, and what is in no list any more is found again.
    pub fn load(home: PathBuf) -> Self {
        let list = home.join(LIST);
        let kept: Option<Vec<Idea>> = or_put_aside(&list, read_kept(&list));
        let before = kept.unwrap_or_default();
        let mut shelf = Self {
            home,
            ideas: vec![],
        };
        for idea in before.iter().filter(|idea| idea.is_fine()) {
            if shelf.find(&idea.id).is_err() && shelf.file(&idea.id, Which::Sound).is_file() {
                shelf.ideas.push(idea.clone());
            }
        }
        shelf.find_again();
        shelf.ideas = std::mem::take(&mut shelf.ideas)
            .into_iter()
            .filter_map(|idea| shelf.mended(idea))
            .collect();
        if shelf.ideas != before
            && let Err(problem) = shelf.store()
        {
            log::error(format_args!("{problem}"));
        }
        for idea in &shelf.ideas {
            shelf.describe(idea);
        }
        shelf
    }

    /// Have the small file of an idea say what it is, once it is over. If that cannot be written, the next start tries
    /// again.
    fn describe(&self, idea: &Idea) {
        if idea.seconds == 0.0 || Idea::read(&self.home, &idea.id).as_ref() == Some(idea) {
            return;
        }
        if let Err(error) = keep(&self.home.join(name_of_about(&idea.id)), idea) {
            log::error(format_args!("An idea could not be described: {error}"));
        }
    }

    /// Take in the files that are in no list.
    fn find_again(&mut self) {
        let there = fs::read_dir(self.home.join(FOLDER));
        for entry in there.into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_suffix("-sound.wav"))
            else {
                continue;
            };
            let written = entry.metadata().and_then(|about| about.modified());
            // Its small file still knows its name if only the list is lost.
            let idea = Idea::read(&self.home, id);
            let idea = idea.unwrap_or_else(|| Idea::unknown(id, written.unwrap_or(UNIX_EPOCH)));
            if idea.is_fine() && self.find(id).is_err() {
                self.ideas.push(idea);
            }
        }
    }

    /// The same idea, with files that say how long they are if it was never finished. `None` if nothing is in it. If
    /// the files cannot be changed, all stays as it is for the next start: something may well be in them.
    fn mended(&self, mut idea: Idea) -> Option<Idea> {
        if idea.seconds > 0.0 {
            return Some(idea);
        }
        match self.close(&idea.id) {
            Ok(0) => {
                let _ = self.remove_files(&idea.id);
                return None;
            }
            Ok(frames) => idea.seconds = frames as f64 / RATE as f64,
            Err(error) => log::error(format_args!("An idea could not be finished: {error}")),
        }
        Some(idea)
    }

    /// Have both files say how much is in them, and end with a whole moment. Gives the moments of the finished sound.
    fn close(&self, id: &str) -> io::Result<u64> {
        let [sound, guitar] = Which::BOTH.map(|which| -> io::Result<u64> {
            let mut file = OpenOptions::new().write(true).open(self.file(id, which))?;
            let frames = file.metadata()?.len().saturating_sub(HEADER) / which.frame();
            file.set_len(HEADER + frames * which.frame())?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&which.header(frames))?;
            file.sync_all()?;
            Ok(frames)
        });
        match guitar {
            // The finished sound is worth keeping without it.
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => sound,
        }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn file(&self, id: &str, which: Which) -> PathBuf {
        self.home.join(name_of(id, which))
    }

    /// The sound goes last. An idea is found again by it, so that nothing stays behind unseen if the power goes between
    /// the two.
    fn remove_files(&self, id: &str) -> Result<(), String> {
        let files = [
            self.home.join(name_of_about(id)),
            self.file(id, Which::Guitar),
            self.file(id, Which::Sound),
        ];
        files
            .iter()
            .try_for_each(|file| remove(file))
            .map_err(|error| {
                log::error(format_args!("An idea could not be deleted: {error}"));
                NOT_DELETED.into()
            })
    }

    pub fn find(&self, id: &str) -> Result<&Idea, String> {
        let found = self.ideas.iter().find(|idea| idea.id == id);
        found.ok_or_else(|| GONE.into())
    }

    fn store(&self) -> Result<(), String> {
        keep(&self.home.join(LIST), &self.ideas).map_err(|_| NOT_STORED.into())
    }

    /// Whether another one may begin.
    pub fn has_room(&self) -> Result<(), String> {
        let size: u64 = self.ideas.iter().map(Idea::size).sum();
        if size >= LARGEST_ALL {
            return Err(FULL.into());
        }
        if self.ideas.len() >= MOST {
            return Err(TOO_MANY.into());
        }
        Ok(())
    }

    /// Whether one of so many bytes may come back.
    pub fn has_room_for(&self, bytes: u64) -> Result<(), String> {
        self.has_room()?;
        let size: u64 = self.ideas.iter().map(Idea::size).sum();
        if size.saturating_add(bytes) > LARGEST_ALL {
            return Err(FULL.into());
        }
        Ok(())
    }

    /// Take in one that came back. Its files are all on the same disk, in another folder. One that is here stays as it
    /// is.
    pub fn take_in(&mut self, id: &str, came: &Came) -> Result<(), String> {
        if !is_id(id) || self.find(id).is_ok() {
            return Ok(());
        }
        let frames = frames_in(&came.sound, Which::Sound).ok_or(DAMAGED)?;
        // A damaged one of the guitar is no reason to lose the sound.
        let guitar = came.guitar.as_ref();
        let guitar = guitar.filter(|file| frames_in(file, Which::Guitar).is_some());
        if came.guitar.is_some() && guitar.is_none() {
            log::warn(format_args!(
                "The guitar of an idea is damaged on S3, so only its sound came back."
            ));
        }
        let about = came.about.clone().filter(|about| about.id == id);
        let mut idea = about.unwrap_or_else(|| Idea::unknown(id, SystemTime::now()));
        idea.seconds = frames as f64 / RATE as f64;
        // The sound goes last, as it is found again by that.
        let moved = fs::create_dir_all(self.home.join(FOLDER)).and_then(|()| {
            if let Some(guitar) = guitar {
                fs::rename(guitar, self.file(id, Which::Guitar))?;
            }
            self.describe(&idea);
            fs::rename(&came.sound, self.file(id, Which::Sound))
        });
        self.ideas.push(idea);
        let stored = moved.map_err(|_| NOT_STORED.to_string());
        stored.and_then(|()| self.store()).inspect_err(|_| {
            self.ideas.pop();
            let _ = self.remove_files(id);
        })
    }

    /// Finish what could not be finished when it ended, such as on a full card. Not while something is recorded.
    pub fn finish_earlier(&mut self) {
        let before = std::mem::take(&mut self.ideas);
        self.ideas = before
            .into_iter()
            .filter_map(|idea| {
                let was_over = idea.seconds > 0.0;
                let mended = self.mended(idea)?;
                if !was_over {
                    self.describe(&mended);
                }
                Some(mended)
            })
            .collect();
    }

    /// Get ready for a new one.
    pub fn begin(&mut self, preset: &str) -> Result<Taking, String> {
        let number = getrandom::u64().map_err(|e| format!("No name for the file: {e}"))?;
        let id = format!("{number:016x}");
        let begun = fs::create_dir_all(self.home.join(FOLDER)).and_then(|()| {
            let [sound, guitar] = Which::BOTH.map(|which| {
                let mut file = File::create_new(self.file(&id, which))?;
                file.write_all(&which.header(0))?;
                Ok::<_, io::Error>(file)
            });
            Ok([sound?, guitar?])
        });
        self.ideas.push(Idea {
            id: id.clone(),
            made: seconds_since_1970(SystemTime::now()),
            preset: tidy(preset),
            name: None,
            seconds: 0.0,
        });
        let begun = begun.map_err(|_| NOT_STORED.to_string());
        match begun.and_then(|files| self.store().map(|()| files)) {
            Ok(files) => Ok(Taking { id, files }),
            Err(problem) => {
                self.ideas.pop();
                let _ = self.remove_files(&id);
                Err(problem)
            }
        }
    }

    /// All of it is there. If the list cannot be stored now, the next start finds out how long it is.
    pub fn finish(&mut self, id: &str) -> Result<(), &'static str> {
        let at = self.ideas.iter().position(|idea| idea.id == id);
        if let Some(at) = at {
            let idea = self.ideas.remove(at);
            self.ideas.extend(self.mended(idea));
        }
        if let Err(problem) = self.store() {
            log::error(format_args!("{problem}"));
        }
        match self.find(id) {
            Ok(idea) if idea.seconds == 0.0 => Err(NOT_FINISHED),
            Ok(idea) => {
                self.describe(idea);
                Ok(())
            }
            Err(_) => Ok(()),
        }
    }

    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name = tidy(name);
        if name.is_empty() {
            return Err("An idea needs a name.".into());
        }
        let found = self.ideas.iter_mut().find(|idea| idea.id == id);
        let found = found.ok_or(GONE)?;
        let before = found.name.replace(name);
        self.store().inspect_err(|_| {
            if let Some(idea) = self.ideas.iter_mut().find(|idea| idea.id == id) {
                idea.name = before;
            }
        })?;
        self.describe(self.find(id)?);
        Ok(())
    }

    /// The files go first. That makes room for the list, which could not be written on a full disk otherwise.
    pub fn delete(&mut self, id: &str) -> Result<(), String> {
        if self.find(id)?.seconds == 0.0 {
            return Err("That idea is still being recorded. Stop it first.".into());
        }
        self.remove_files(id)?;
        self.ideas.retain(|idea| idea.id != id);
        self.store()
    }
}

fn seconds_since_1970(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// A name without what does not show, and not too long.
fn tidy(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(LONGEST_NAME).collect();
    name.trim_end().into()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A moment of eight channels, each with its own number in every byte but the last, which says how loud it is.
    pub fn frame() -> Vec<u8> {
        let sample = |channel: u8| [channel, channel + 10, channel + 20, 1];
        (0..8).flat_map(sample).collect()
    }

    pub fn shelf(name: &str) -> Shelf {
        let home = format!("firewalker-ideas-{name}-{}", std::process::id());
        let home = std::env::temp_dir().join(home);
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        Shelf::load(home)
    }

    /// Begin one, and write so many seconds of it.
    fn take(shelf: &mut Shelf, seconds: usize) -> String {
        let mut taking = shelf.begin("01A Green Push").unwrap();
        let all = frame().repeat(RATE * seconds);
        let piece = Both::of(&crate::ideas::mend::kept_of(&all, 8));
        taking.write(&piece).unwrap();
        taking.sync().unwrap();
        taking.id
    }

    #[test]
    fn both_sounds_are_kept_as_files_that_others_can_read() {
        let mut shelf = shelf("both");
        let id = take(&mut shelf, 2);
        assert!(shelf.delete(&id).is_err(), "it is not over yet");
        assert!(!shelf.home.join(name_of_about(&id)).exists());
        shelf.finish(&id).unwrap();
        let idea = shelf.find(&id).unwrap();
        assert_eq!(
            (idea.seconds, idea.preset.as_str()),
            (2.0, "01A Green Push")
        );
        assert_eq!(idea.size(), 2 * 48_000 * 7);
        let sound = fs::read(shelf.file(&id, Which::Sound)).unwrap();
        assert_eq!(sound[..4], *b"RIFF");
        assert_eq!(sound[4..8], (sound.len() as u32 - 8).to_le_bytes());
        assert_eq!(sound[22..24], [2, 0], "left and right");
        assert_eq!(sound[34..36], [16, 0], "bits");
        assert_eq!(sound[40..44], (2 * 48_000 * 4_u32).to_le_bytes());
        assert_eq!(sound[44..48], [20, 1, 21, 1], "the first two channels");
        let guitar = fs::read(shelf.file(&id, Which::Guitar)).unwrap();
        assert_eq!((guitar[22], guitar[34]), (1, 24));
        assert_eq!(guitar[44..50], [14, 24, 1, 14, 24, 1], "the fifth");
        assert_eq!(guitar.len(), 44 + 2 * 48_000 * 3);

        shelf.rename(&id, "  Riff in E\n").unwrap();
        assert!(shelf.rename(&id, " \n").is_err() && shelf.rename("x", "x").is_err());
        let again = Shelf::load(shelf.home.clone());
        assert_eq!(again.ideas, shelf.ideas);
        assert_eq!(again.ideas[0].name.as_deref(), Some("Riff in E"));
        let about = || Idea::read(&shelf.home, &id);
        assert_eq!(about().as_ref(), Some(&shelf.ideas[0]), "with its new name");
        // Ideas from before there was such a file get one.
        fs::remove_file(shelf.home.join(name_of_about(&id))).unwrap();
        Shelf::load(shelf.home.clone());
        assert_eq!(about().as_ref(), Some(&shelf.ideas[0]));
        shelf.delete(&id).unwrap();
        assert!(shelf.delete(&id).is_err());
        assert_eq!(fs::read_dir(shelf.home.join(FOLDER)).unwrap().count(), 0);
        assert_eq!(Shelf::load(shelf.home.clone()).ideas, vec![]);
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn what_others_say_about_an_idea_is_checked() {
        let id = "0123456789abcdef";
        let said = |id: &str, name: &str| {
            format!(r#"{{"id":"{id}","made":1,"preset":"01A\nLead","name":{name},"seconds":2.5}}"#)
        };
        let idea = Idea::from_outside(&said(id, r#""  Riff ""#), id).unwrap();
        assert_eq!(
            (&*idea.preset, idea.name.as_deref()),
            ("01ALead", Some("Riff"))
        );
        let idea = Idea::from_outside(&said(id, r#""  ""#), id).unwrap();
        assert_eq!(idea.name, None);
        let long = said(id, "null").replace("2.5", "1e300");
        let late = said(id, "null").replace("\"made\":1", "\"made\":1000000000000000");
        for bad in [
            said("fedcba9876543210", "null"),
            "{".into(),
            String::new(),
            long,
            late,
        ] {
            assert!(Idea::from_outside(&bad, id).is_none(), "{bad}");
        }
    }

    #[test]
    fn an_idea_that_comes_back_is_checked_first() {
        let mut shelf = shelf("back");
        let id = take(&mut shelf, 1);
        shelf.finish(&id).unwrap();
        shelf.rename(&id, "Riff").unwrap();
        let about = shelf.ideas[0].clone();
        let aside = shelf.home.join("aside");
        fs::create_dir(&aside).unwrap();
        let [sound, guitar] = Which::BOTH.map(|which| {
            let file = aside.join(format!("{which:?}"));
            fs::copy(shelf.file(&id, which), &file).unwrap();
            file
        });
        let came = |about: Option<&Idea>, sound: &Path, guitar: Option<&Path>| Came {
            about: about.cloned(),
            sound: sound.into(),
            guitar: guitar.map(Into::into),
        };
        // One that is here is not replaced.
        shelf.rename(&id, "Better").unwrap();
        let whole = came(Some(&about), &sound, Some(&guitar));
        shelf.take_in(&id, &whole).unwrap();
        assert_eq!(shelf.ideas[0].name.as_deref(), Some("Better"));
        assert!(sound.exists());

        shelf.delete(&id).unwrap();
        // The guitar is no finished sound, and the other way round.
        for bad in [
            came(None, &guitar, None),
            came(None, &aside.join("none"), None),
        ] {
            assert_eq!(shelf.take_in(&id, &bad), Err(DAMAGED.into()));
        }
        let without = came(Some(&about), &sound, Some(&aside));
        let spare = aside.join("spare");
        fs::copy(&sound, &spare).unwrap();
        shelf.take_in(&id, &without).unwrap();
        assert_eq!(shelf.ideas.len(), 1, "the sound alone is worth a lot");
        assert!(!shelf.file(&id, Which::Guitar).exists());
        shelf.delete(&id).unwrap();
        fs::rename(&spare, &sound).unwrap();
        shelf.take_in("../evil", &whole).unwrap();
        assert_eq!(shelf.ideas, vec![]);
        let longer = Idea {
            seconds: 9.0,
            ..about.clone()
        };
        let whole = came(Some(&longer), &sound, Some(&guitar));
        shelf.take_in(&id, &whole).unwrap();
        assert_eq!(shelf.ideas, [about], "as long as it really is");
        assert_eq!(Shelf::load(shelf.home.clone()).ideas, shelf.ideas);

        // Nobody knows what this one is. Where nothing can be written, nothing stays in the list.
        let other = "0123456789abcdef";
        fs::copy(shelf.file(&id, Which::Sound), &sound).unwrap();
        let bare = came(Some(&longer), &sound, None);
        shelf.take_in(other, &bare).unwrap();
        let idea = shelf.find(other).unwrap();
        assert_eq!((idea.seconds, &idea.name), (1.0, &None));
        assert!(shelf.has_room_for(1).is_ok());
        assert_eq!(shelf.has_room_for(LARGEST_ALL), Err(FULL.into()));
        shelf.delete(other).unwrap();
        fs::copy(shelf.file(&id, Which::Sound), &sound).unwrap();
        fs::create_dir(shelf.file(other, Which::Sound)).unwrap();
        assert_eq!(shelf.take_in(other, &bare), Err(NOT_STORED.into()));
        assert_eq!(shelf.ideas.len(), 1);
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn a_power_cut_or_a_lost_list_takes_no_idea_away() {
        let mut shelf = shelf("cut");
        let id = take(&mut shelf, 1);
        // The last moment got there only in part.
        let file = shelf.file(&id, Which::Sound);
        let mut file = OpenOptions::new().append(true).open(file).unwrap();
        file.write_all(&[1, 2, 3]).unwrap();
        let empty = shelf.begin("").unwrap().id;
        let again = Shelf::load(shelf.home.clone());
        assert_eq!(again.ideas.len(), 1, "{empty} had nothing in it");
        let idea = again.find(&id).unwrap();
        assert_eq!(
            (idea.seconds, idea.preset.as_str()),
            (1.0, "01A Green Push")
        );
        let sound = fs::read(again.file(&id, Which::Sound)).unwrap();
        assert_eq!(sound[40..44], (48_000 * 4_u32).to_le_bytes());

        fs::write(shelf.home.join(LIST), "{").unwrap();
        let again = Shelf::load(shelf.home.clone());
        let idea = again.find(&id).unwrap();
        assert_eq!(idea.preset, "01A Green Push", "the small file knows");
        fs::remove_file(shelf.home.join(name_of_about(&id))).unwrap();
        fs::write(shelf.home.join(LIST), "{").unwrap();
        let again = Shelf::load(shelf.home.clone());
        let idea = again.find(&id).unwrap();
        assert_eq!((idea.seconds, idea.preset.as_str()), (1.0, ""));
        assert!(idea.made > 1_700_000_000);

        // What is in the list without files, or could lead somewhere else, is of no use.
        let list = ["../../passcode.txt", "0123456789abcdef"].map(|id| Idea {
            id: id.into(),
            ..idea.clone()
        });
        keep(&shelf.home.join(LIST), &list).unwrap();
        let ids: Vec<_> = Shelf::load(shelf.home.clone()).ideas;
        assert!(ids.len() == 1 && ids[0].id == id);
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn what_cannot_be_finished_or_deleted_stays() {
        let mut shelf = shelf("stuck");
        let id = take(&mut shelf, 1);
        for which in Which::BOTH {
            let file = shelf.file(&id, which);
            let free = fs::metadata(&file).unwrap().permissions();
            let mut held = free.clone();
            held.set_readonly(true);
            fs::set_permissions(&file, held).unwrap();
            assert_eq!(shelf.finish(&id), Err(NOT_FINISHED), "{which:?}");
            let again = Shelf::load(shelf.home.clone());
            assert_eq!(again.find(&id).unwrap().seconds, 0.0, "{which:?}");
            fs::set_permissions(&file, free).unwrap();
        }
        // The next one that is recorded brings it back, without a restart.
        shelf.finish_earlier();
        let next = shelf.begin("").unwrap().id;
        assert_eq!(shelf.find(&id).unwrap().seconds, 1.0);
        assert_eq!(Idea::read(&shelf.home, &id).unwrap().seconds, 1.0);
        assert_eq!(shelf.finish(&next), Ok(()));

        // A folder in place of a file cannot be removed like one.
        let sound = shelf.file(&id, Which::Sound);
        fs::remove_file(&sound).unwrap();
        fs::create_dir(&sound).unwrap();
        assert_eq!(shelf.delete(&id), Err(NOT_DELETED.into()));
        assert!(shelf.find(&id).is_ok());
        fs::remove_dir(&sound).unwrap();
        assert_eq!(shelf.delete(&id), Ok(()));
        fs::remove_dir_all(&shelf.home).unwrap();
    }

    #[test]
    fn there_is_only_so_much_room() {
        let mut shelf = shelf("room");
        let id = take(&mut shelf, 1);
        shelf.finish(&id).unwrap();
        assert!(shelf.has_room().is_ok());
        shelf.ideas[0].seconds = 5.0 * 60.0 * 60.0;
        assert_eq!(shelf.has_room(), Err(FULL.into()));
        shelf.ideas[0].seconds = 1.0;
        let one = shelf.ideas[0].clone();
        shelf.ideas.resize(MOST, one);
        assert_eq!(shelf.has_room(), Err(TOO_MANY.into()));
        shelf.ideas.truncate(1);
        fs::remove_dir_all(&shelf.home).unwrap();
        // Where nothing can be written, nothing begins, and nothing stays in the list.
        fs::write(&shelf.home, "a file").unwrap();
        let before = shelf.ideas.len();
        assert_eq!(shelf.begin("").err(), Some(NOT_STORED.into()));
        assert!(shelf.rename(&id, "New").is_err());
        assert_eq!((shelf.ideas.len(), &shelf.ideas[0].name), (before, &None));
        fs::remove_file(&shelf.home).unwrap();
    }
}
