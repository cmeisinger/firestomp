//! The ideas in S3. Each has up to three files there: its two sounds, and a small one that says what it is, which goes
//! last. People can look through them, bring them back to the server and delete them there.
//! What is deleted on one side stays on the other, and what was deleted there is not copied there again.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::PoisonError;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Path as Asked, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::restoring::{self, Origin};
use super::{Choice, Inner, Kept, Remote, Version, refusal, settled, version_of};
use crate::ideas::{self, About, Came, FOLDER, Ideas, Which, is_id};
use crate::log;
use crate::s3::{Bucket, Found, is_forbidden};
use crate::web::{OWN_MARK, in_the_back, is_own_page};

/// How many of the small files to read at once.
const AT_ONCE: usize = 10;
/// More than one of the small files can have, in bytes.
const LARGEST_ABOUT: u64 = 4096;
/// Where the files of an idea go until all have arrived.
pub(super) const ARRIVING: &str = "ideas.partial";
/// How often to look whether nothing plays or is recorded any more.
const LOOK: Duration = Duration::from_millis(500);
/// A refusal of S3 comes by then. Whatever takes longer is a bad connection.
const SOON: Duration = Duration::from_secs(10);

/// How many can be on their way back. More than anybody asks for one by one.
const MOST_WANTED: usize = 100;
const PRETEND: &str = "This server has a pretend pedal, so it keeps nothing.";
const NO_BUCKET: &str = "Save a bucket under Remote storage first.";
const NO_SOUND: &str = "The sound of that idea is not on S3, so it cannot come back.";
const TOO_LARGE: &str = "The copy of that idea on S3 is damaged.";
const BUSY: &str = "The server is asking S3 for others. Try again in a moment.";
const ENOUGH: &str = "Many ideas are on their way back already. Wait for some of them first.";
const GONE: &str = "That idea is no longer on S3.";

/// An idea that is there.
#[derive(Debug, Serialize)]
pub struct There {
    id: String,
    /// What it is. Nothing if the file that says so is missing there, or makes no sense.
    about: Option<About>,
    has_sound: bool,
    has_guitar: bool,
    /// How much room all its files take.
    bytes: u64,
    /// Whether the server has it, too.
    is_here: bool,
}

/// What the server knows without asking S3.
#[derive(Debug, Serialize)]
pub struct Known {
    /// Whether there is a bucket and a key, so that looking there makes sense.
    can_look: bool,
    /// Whether new ideas are copied by themselves, and nothing is in the way of that.
    is_copying: bool,
    /// The ideas that were copied with all their files.
    whole: BTreeSet<String>,
    /// Those that somebody deleted only there, so that they are not copied again.
    not_copied: BTreeSet<String>,
    /// Those of which only some files are there yet.
    partly: BTreeSet<String>,
    /// Those that somebody wants back here, in the order in which they come.
    coming: Vec<String>,
    /// Why the last one of those did not come.
    problem: Option<String>,
}

/// What there is on S3 of an idea that is here.
#[derive(Debug, Serialize)]
pub struct Copied {
    /// Whether any of it is there.
    is_there: bool,
    /// Whether all that is here of it is there, and nobody is deleting it, so that the one here can go.
    is_whole: bool,
}

/// One that somebody wants to have back, or deleted there.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Chosen {
    id: String,
}

/// The ideas worth copying. One that is still being recorded has no small file yet.
pub(super) fn files(home: &Path) -> Vec<(String, Version)> {
    let there = fs::read_dir(home.join(FOLDER))
        .into_iter()
        .flatten()
        .flatten();
    let ids = there.filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        Some(name.strip_suffix(".json").filter(|id| is_id(id))?.into())
    });
    let ids: BTreeSet<String> = ids.collect();
    let names = ids.iter().flat_map(|id| names_of(id));
    names
        .filter_map(|name| Some((name.clone(), settled(&home.join(name))?)))
        .collect()
}

/// The files of an idea, in the order in which they go there. Without the last one it is not whole.
fn names_of(id: &str) -> [String; 3] {
    [
        ideas::name_of(id, Which::Guitar),
        ideas::name_of(id, Which::Sound),
        ideas::name_of_about(id),
    ]
}

/// Which idea this file is of.
pub(super) fn id_in(name: &str) -> Option<&str> {
    let id = name.strip_prefix(FOLDER)?.strip_prefix('/')?.get(..16)?;
    (is_id(id) && names_of(id).iter().any(|own| own == name)).then_some(id)
}

fn is_here(home: &Path, id: &str) -> bool {
    home.join(ideas::name_of(id, Which::Sound)).is_file()
}

impl Kept {
    /// Whether this file is of an idea that somebody deleted there.
    pub(super) fn is_unwanted(&self, name: &str) -> bool {
        id_in(name).is_some_and(|id| self.unwanted.contains(id))
    }
}

impl Inner {
    /// Remove what arrived there just when somebody deleted that idea. Forget those that could not come back anyway.
    pub(super) fn sweep(
        &self,
        home: &Path,
        bucket: &Bucket,
        choice: &Choice,
        turn: u64,
    ) -> Result<(), Option<String>> {
        let late: Vec<String> = {
            let now = self.now();
            let names = now.kept.copied.keys();
            names
                .filter(|name| now.kept.is_unwanted(name))
                .cloned()
                .collect()
        };
        if !late.is_empty() {
            let there: Vec<_> = late.iter().map(|n| restoring::there(choice, n)).collect();
            if let Some(problem) = bucket.remove(&there).1 {
                return Err(Some(problem));
            }
        }
        let mut now = self.now();
        if now.turn != turn {
            return Err(None);
        }
        let before = now.kept.unwanted.len();
        now.kept.unwanted.retain(|id| is_here(home, id));
        for name in &late {
            now.kept.copied.remove(name);
        }
        if !late.is_empty() || now.kept.unwanted.len() != before {
            self.store(&now.kept)?;
        }
        Ok(())
    }

    /// Where the ideas are, for somebody who asks for them.
    fn place(&self) -> Result<(&Path, Bucket, Choice, u64), String> {
        let home = self.home.as_deref().ok_or(PRETEND)?;
        let (choice, turn) = {
            let now = self.now();
            (now.kept.choice.clone(), now.turn)
        };
        if choice.bucket.is_empty() {
            return Err(NO_BUCKET.into());
        }
        let bucket = Bucket::new(&choice.bucket, &choice.region, &self.access())?;
        Ok((home, bucket, choice, turn))
    }

    /// What the small files say. The answers are remembered, as they seldom change.
    fn read_abouts(
        &self,
        bucket: &Bucket,
        choice: &Choice,
        wanted: &BTreeMap<String, String>,
    ) -> Result<BTreeMap<String, About>, String> {
        let known = |id: &String, changed: &String| {
            let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
            let (when, about) = read.get(id)?;
            (when == changed).then(|| about.clone())
        };
        let (mut abouts, mut unknown) = (BTreeMap::new(), vec![]);
        for (id, changed) in wanted {
            match known(id, changed) {
                Some(about) => {
                    abouts.insert(id.clone(), about);
                }
                None => unknown.push((id, changed)),
            }
        }
        for some in unknown.chunks(AT_ONCE) {
            let name = |(id, _): &(&String, _)| restoring::there(choice, &ideas::name_of_about(id));
            let said = bucket.read(&some.iter().map(name).collect::<Vec<_>>(), LARGEST_ABOUT)?;
            for ((id, changed), text) in some.iter().zip(said) {
                let text = text.unwrap_or_default();
                // Anybody who can put files there can write them.
                if let Some(about) = About::from_outside(&text, id) {
                    let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
                    read.insert((*id).clone(), ((*changed).clone(), about.clone()));
                    abouts.insert((*id).clone(), about);
                }
            }
        }
        Ok(abouts)
    }
}

impl Remote {
    /// The ideas that are there, the newest first.
    fn ideas(&self) -> Result<Vec<There>, String> {
        let (home, bucket, choice, _) = self.inner.place()?;
        let _turn = self.inner.askers.try_acquire().map_err(|_| BUSY)?;
        let sounds = &self.inner.sounds;
        let is_here = |id: &str| match &sounds.ideas {
            Some(ideas) => ideas.has(id),
            None => is_here(home, id),
        };
        let found = files_there(&bucket, &choice, "")?;
        let mut abouts = BTreeMap::new();
        let mut unknown = BTreeMap::new();
        for (id, files) in &found {
            // The one here is never older.
            if let Some(about) = About::read(home, id) {
                abouts.insert(id.clone(), about);
            } else if let Some(file) = files.iter().find(|f| is_about(f, id)) {
                unknown.insert(id.clone(), file.changed.clone());
            }
        }
        abouts.extend(self.inner.read_abouts(&bucket, &choice, &unknown)?);
        let there = found.into_iter().map(|(id, files)| {
            let has = |which| files.iter().any(|f| f.name == ideas::name_of(&id, which));
            There {
                about: abouts.remove(&id),
                has_sound: has(Which::Sound),
                has_guitar: has(Which::Guitar),
                bytes: size_of_all(&files),
                is_here: is_here(&id),
                id,
            }
        });
        let mut there: Vec<_> = there.collect();
        there.sort_by_key(|idea| std::cmp::Reverse(idea.about.as_ref().map(About::made)));
        Ok(there)
    }

    /// Which ideas are there as far as the server knows, which takes no time to find out.
    fn known_ideas(&self) -> Known {
        let has_keys = self.inner.access().keys.is_some();
        let now = self.inner.now();
        let copied = |name: &str| now.kept.copied.contains_key(name);
        let ids = now.kept.copied.keys().filter_map(|name| id_in(name));
        let ids = ids.filter(|id| !now.kept.unwanted.contains(*id));
        let ids: BTreeSet<String> = ids.map(String::from).collect();
        let (whole, partly) = ids.into_iter().partition(|id| {
            copied(&ideas::name_of(id, Which::Sound)) && copied(&ideas::name_of_about(id))
        });
        let can_look = has_keys && self.inner.home.is_some() && !now.kept.choice.bucket.is_empty();
        Known {
            can_look,
            is_copying: can_look && now.kept.choice.enabled && now.problem.is_none(),
            whole,
            not_copied: now.kept.unwanted.clone(),
            partly,
            coming: now.wanted.clone(),
            problem: now.not_back.clone(),
        }
    }

    /// Look whether an idea is really there, before somebody deletes the one here. Another server, or somebody at
    /// Amazon, can have deleted it. Then it is copied again.
    fn look_at(&self, id: &str) -> Result<Copied, String> {
        let (home, bucket, choice, turn) = self.inner.place()?;
        if !is_id(id) {
            return Err(GONE.into());
        }
        let _turn = self.inner.askers.try_acquire().map_err(|_| BUSY)?;
        // S3 can take long to delete, and lists the files until they are gone.
        let is_going = || self.inner.now().deleting.iter().any(|one| one == id);
        let was_going = is_going();
        let mut found = files_there(&bucket, &choice, id)?;
        let files = found.remove(id).unwrap_or_default();
        let size_of = |name: &String| files.iter().find(|f| f.name == *name).map(|f| f.size);
        let [_, sound, about] = names_of(id);
        let is_missing = |name: &String| match (size_of(name), fs::metadata(home.join(name))) {
            (Some(there), Ok(here)) => *name != about && there != here.len(),
            (there, here) => there.is_none() && (here.is_ok() || *name == sound),
        };
        let is_whole = !was_going && !is_going() && !names_of(id).iter().any(is_missing);
        self.inner.change_if(turn, |kept| {
            for name in names_of(id).iter().filter(|name| size_of(name).is_none()) {
                kept.copied.remove(name);
            }
        })?;
        Ok(Copied {
            is_there: !files.is_empty(),
            is_whole,
        })
    }

    /// Have an idea come back, as soon as nothing plays or is recorded.
    fn want_back(&self, id: String) -> Result<(), String> {
        self.inner.place()?;
        let ideas = self.inner.sounds.ideas.as_ref().ok_or(PRETEND)?;
        if !is_id(&id) {
            return Err(GONE.into());
        }
        if ideas.has(&id) {
            return Ok(());
        }
        let mut now = self.inner.now();
        if !now.wanted.contains(&id) {
            if now.wanted.len() >= MOST_WANTED {
                return Err(ENOUGH.into());
            }
            now.wanted.push(id);
        }
        now.not_back = None;
        self.inner.wake.notify_all();
        Ok(())
    }

    /// Delete an idea there. The one here stays, and is not copied again.
    fn delete_idea(&self, id: &str) -> Result<(), String> {
        let (_, bucket, choice, turn) = self.inner.place()?;
        if !is_id(id) {
            return Err(GONE.into());
        }
        let _turn = self.inner.askers.try_acquire().map_err(|_| BUSY)?;
        self.inner.now().deleting.push(id.into());
        let outcome = self.inner.delete_there(&bucket, &choice, turn, id);
        let deleting = &mut self.inner.now().deleting;
        if let Some(place) = deleting.iter().position(|one| one == id) {
            deleting.swap_remove(place);
        }
        outcome
    }
}

impl Inner {
    /// Delete an idea there, and remember that it is not wanted there.
    fn delete_there(
        &self,
        bucket: &Bucket,
        choice: &Choice,
        turn: u64,
        id: &str,
    ) -> Result<(), String> {
        // First, so that copying does not bring it back meanwhile.
        let (mut is_new, mut before) = (false, BTreeMap::new());
        self.change_if(turn, |kept| {
            is_new = kept.unwanted.insert(id.into());
            before.clone_from(&kept.copied);
        })?;
        let start = restoring::there(choice, &format!("{FOLDER}/{id}"));
        let (gone, problem) = match bucket.list(&start) {
            Err(problem) => (vec![], Some(problem)),
            Ok(found) => {
                // The small one goes last. Until then, somebody can see it and try again.
                let mut names = names_of(id).to_vec();
                let there = |name: &String| restoring::there(choice, name);
                names.retain(|name| found.iter().any(|file| file.name == there(name)));
                let (count, problem) = bucket.remove(&names.iter().map(there).collect::<Vec<_>>());
                names.truncate(count);
                (names, problem)
            }
        };
        self.change_if(turn, |kept| {
            for name in &gone {
                // One that has arrived meanwhile is swept away later.
                if kept.copied.get(name) == before.get(name) {
                    kept.copied.remove(name);
                }
            }
            if problem.is_some() && is_new {
                kept.unwanted.remove(id); // so what is gone of it is copied again
            }
        })?;
        problem.map_or(Ok(()), Err)
    }

    /// Change what is kept, unless something else was chosen meanwhile.
    fn change_if(&self, turn: u64, change: impl FnOnce(&mut Kept)) -> Result<(), String> {
        let mut now = self.now();
        if now.turn == turn {
            change(&mut now.kept);
            self.store(&now.kept)?;
        }
        Ok(())
    }
}

/// What there is of the ideas whose ids begin like this, by their ids. The names are as they would be here.
fn files_there(
    bucket: &Bucket,
    choice: &Choice,
    begin: &str,
) -> Result<BTreeMap<String, Vec<Found>>, String> {
    let start = restoring::there(choice, "");
    let mut found: BTreeMap<String, Vec<Found>> = BTreeMap::new();
    for mut file in bucket.list(&format!("{start}{FOLDER}/{begin}"))? {
        file.name = file.name.split_off(start.len());
        if let Some(id) = id_in(&file.name) {
            found.entry(id.into()).or_default().push(file);
        }
    }
    Ok(found)
}

/// Whether this is the small file of that idea. Nobody puts a large one there by themselves.
fn is_about(file: &Found, id: &str) -> bool {
    file.name == ideas::name_of_about(id) && file.size <= LARGEST_ABOUT
}

/// Why the file with this name did not come, by what S3 has now. Otherwise it is the `problem` that it gave.
fn why_not(listed: &[Found], name: &str, largest: u64, problem: String) -> String {
    match listed.iter().find(|file| file.name == name) {
        None => GONE.into(),
        Some(file) if file.size > largest => TOO_LARGE.into(),
        Some(_) => problem,
    }
}

fn size_of_all(files: &[Found]) -> u64 {
    files
        .iter()
        .fold(0, |all, file| all.saturating_add(file.size))
}

/// What came of bringing one idea back. Only that one has the problem.
type Brought = Result<usize, String>;

/// Bringing them back. An error without words means that something else was chosen meanwhile.
impl Inner {
    /// Bring back the ones that somebody asked for, one after the other.
    pub(super) fn fetch_wanted(&self, home: &Path) {
        loop {
            let (id, turn) = {
                let now = self.now();
                let Some(id) = now.wanted.first().cloned() else {
                    return;
                };
                (id, now.turn)
            };
            let brought = self.fetch_wanted_one(home, &id);
            let is_away = matches!(brought, Err(Some(_)))
                && self.place().is_ok_and(|(_, bucket, choice, _)| {
                    files_there(&bucket, &choice, &id).is_err()
                });
            let mut now = self.now();
            if now.turn != turn {
                continue; // it may be wanted from another bucket by now
            }
            now.wanted.retain(|wanted| *wanted != id);
            if is_away {
                now.wanted.clear(); // or backups would wait until each of them was tried in vain
            }
            if let Err(Some(problem)) = brought {
                log::warn(format_args!("An idea did not come back from S3: {problem}"));
                now.not_back = Some(problem);
            }
        }
    }

    fn fetch_wanted_one(&self, home: &Path, id: &str) -> Result<(), Option<String>> {
        let ideas = self.sounds.ideas.as_ref().ok_or(None)?;
        let (_, bucket, choice, turn) = self.place()?;
        let arriving = home.join(ARRIVING);
        let origin = Origin {
            home,
            arriving: &arriving,
            bucket: &bucket,
            choice: &choice,
            turn,
        };
        self.wait_for_calm(turn)?;
        let found = files_there(&bucket, &choice, id)?;
        let files = found.get(id).ok_or_else(|| Some(GONE.into()))?;
        let brought = self.bring(&origin, ideas, id, files);
        // Only ever holds what was on its way.
        let _ = fs::remove_dir_all(&arriving);
        brought?.map(|_| ()).map_err(Some)
    }

    /// Fetch all that are missing, the newest first. Says how many files came, and what is wrong with the others.
    pub(super) fn fetch_ideas(
        &self,
        origin: &Origin,
    ) -> Result<(usize, Option<&'static str>), Option<String>> {
        let Some(ideas) = &self.sounds.ideas else {
            return Ok((0, None));
        };
        let mut found = files_there(origin.bucket, origin.choice, "")?;
        found.retain(|id, _| !ideas.has(id));
        let mut found: Vec<_> = found.into_iter().collect();
        let put_there = |files: &[Found]| files.iter().map(|f| f.changed.clone()).max();
        found.sort_by_cached_key(|(_, files)| std::cmp::Reverse(put_there(files)));
        self.now().waiting = found.iter().map(|(_, files)| files.len()).sum();
        let (mut count, mut trouble) = (0, None);
        for (id, files) in &found {
            let brought = self.bring(origin, ideas, id, files).or_else(|problem| {
                // If S3 still answers, it is only this one that cannot be fetched.
                let problem = problem.ok_or(None)?;
                if is_forbidden(&problem) || files_there(origin.bucket, origin.choice, id).is_err()
                {
                    return Err(Some(problem));
                }
                Ok(Err(problem))
            });
            match brought? {
                Ok(came) => count += came,
                Err(problem) => {
                    log::warn(format_args!("An idea did not come back from S3: {problem}"));
                    trouble = Some(
                        "Some of the ideas could not come back. Ideas on S3 says why if you copy one back.",
                    );
                }
            }
            let mut now = self.now();
            now.waiting = now.waiting.saturating_sub(files.len());
        }
        Ok((count, trouble))
    }

    /// Bring back this one, which has these files there. Says how many that were.
    fn bring(
        &self,
        origin: &Origin,
        ideas: &Ideas,
        id: &str,
        files: &[Found],
    ) -> Result<Brought, Option<String>> {
        if ideas.has(id) {
            return Ok(Ok(0)); // it came in another way meanwhile
        }
        let has = |name: &String| files.iter().any(|file| file.name == *name);
        let [guitar, sound, about] = names_of(id);
        if !has(&sound) {
            return Ok(Err(NO_SOUND.into()));
        }
        if files.iter().any(|file| file.size > ideas::LARGEST) {
            return Ok(Err(TOO_LARGE.into()));
        }
        if let Err(problem) = ideas.has_room_for(size_of_all(files)) {
            return Ok(Err(problem));
        }
        {
            let mut now = self.now();
            if !now.deleting.iter().any(|one| one == id) {
                now.kept.unwanted.remove(id); // it was deleted there once, and then put there again
            }
        }
        let trouble = |e: std::io::Error| format!("This could not be stored on the server: {e}");
        fs::create_dir_all(origin.arriving).map_err(trouble)?;
        let has_about = files.iter().any(|file| is_about(file, id));
        let wanted = [
            (&guitar, "guitar", ideas::LARGEST, has(&guitar)),
            (&sound, "sound", ideas::LARGEST, true),
            (&about, "about", LARGEST_ABOUT, has_about),
        ];
        for (name, kind, largest, _) in wanted.iter().filter(|(.., is_there)| *is_there) {
            self.fetch_calmly(origin, name, &origin.arriving.join(kind), *largest)?;
        }
        let text = fs::read_to_string(origin.arriving.join("about")).unwrap_or_default();
        let came = Came {
            // Anybody who can put files there can write it.
            about: About::from_outside(&text, id).filter(|_| has_about),
            sound: origin.arriving.join("sound"),
            guitar: has(&guitar).then(|| origin.arriving.join("guitar")),
        };
        // Before anything is locked, as somebody may want to record just now.
        came.sync().map_err(trouble)?;
        let mut now = self.now();
        if now.turn != origin.turn {
            return Err(None);
        }
        if let Err(problem) = ideas.take_in(id, &came) {
            return Ok(Err(problem));
        }
        // Somebody has deleted it there since this began.
        if now.kept.unwanted.contains(id) {
            return Ok(Ok(files.len()));
        }
        // They came from there, so they need not go there again.
        let names = [&guitar, &sound, &about].into_iter();
        for name in names.filter(|name| **name != about || came.about.is_some()) {
            if let Ok(file) = fs::symlink_metadata(origin.home.join(name)) {
                now.kept.copied.insert(name.clone(), version_of(&file));
            }
        }
        self.store(&now.kept)?;
        Ok(Ok(files.len()))
    }

    /// Fetch one file. If something begins to play or is recorded, that goes first, and then it begins again.
    fn fetch_calmly(
        &self,
        origin: &Origin,
        name: &str,
        place: &Path,
        largest: u64,
    ) -> Result<(), Option<String>> {
        let file = [(place.into(), restoring::there(origin.choice, name))];
        loop {
            self.wait_for_calm(origin.turn)?;
            // What is left of another one would count for the size of this one.
            let _ = fs::remove_file(place);
            let is_broken_off = Cell::new(false);
            // Older versions of curl only look at the size that S3 announces.
            let is_too_large = || fs::metadata(place).is_ok_and(|file| file.len() > largest);
            let has_to_stop = || {
                is_broken_off.set(self.calm.is_on() || self.now().turn != origin.turn);
                is_broken_off.get() || is_too_large()
            };
            let start = Instant::now();
            let got = origin.bucket.get_until(&file, largest, has_to_stop);
            match got.1 {
                None => return Ok(()),
                Some(_) if is_broken_off.get() => {}
                Some(_) if is_too_large() => return Err(Some(TOO_LARGE.into())),
                // An S3 that says nothing would not say more now, and that takes a minute again.
                Some(problem) if start.elapsed() > SOON => return Err(Some(problem)),
                Some(problem) => {
                    // It was fine when it was listed, and somebody else can have changed it since.
                    let name = &file[0].1;
                    return Err(Some(match origin.bucket.list(name) {
                        Ok(listed) => why_not(&listed, name, largest, problem),
                        Err(_) => problem,
                    }));
                }
            }
        }
    }

    /// Wait until nothing plays or is recorded.
    fn wait_for_calm(&self, turn: u64) -> Result<(), Option<String>> {
        while self.calm.is_on() && self.now().turn == turn {
            std::thread::sleep(LOOK);
        }
        if self.now().turn == turn {
            Ok(())
        } else {
            Err(None)
        }
    }
}

/// The ideas that are there. This asks S3, so it takes a moment, and no other website may have it done again and again.
pub(super) async fn list(State(remote): State<Remote>, headers: HeaderMap) -> Response {
    if !headers.contains_key(OWN_MARK) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match in_the_back(move || remote.ideas()).await {
        Ok(ideas) => Json(serde_json::json!({ "ideas": ideas })).into_response(),
        Err(problem) => refusal(&problem),
    }
}

/// Which of them were copied, by the server's own record.
pub(super) async fn known(State(remote): State<Remote>) -> Response {
    match in_the_back(move || Ok(remote.known_ideas())).await {
        Ok(known) => Json(known).into_response(),
        Err(problem) => refusal(&problem),
    }
}

/// Whether one of them is really there.
pub(super) async fn look(
    State(remote): State<Remote>,
    headers: HeaderMap,
    Asked(id): Asked<String>,
) -> Response {
    if !headers.contains_key(OWN_MARK) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match in_the_back(move || remote.look_at(&id)).await {
        Ok(copied) => Json(copied).into_response(),
        Err(problem) => refusal(&problem),
    }
}

/// Have one come back to the server. It takes a while, so `known` says how that goes.
pub(super) async fn restore(
    State(remote): State<Remote>,
    headers: HeaderMap,
    Json(Chosen { id }): Json<Chosen>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match in_the_back(move || remote.want_back(id)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(problem) => refusal(&problem),
    }
}

/// Delete one there.
pub(super) async fn delete(
    State(remote): State<Remote>,
    headers: HeaderMap,
    Json(Chosen { id }): Json<Chosen>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match in_the_back(move || remote.delete_idea(&id)).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(problem) => refusal(&problem),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_files_of_ideas_are_taken_for_them() {
        let id = "0123456789abcdef";
        for name in names_of(id) {
            assert_eq!(id_in(&name), Some(id), "{name}");
        }
        for bad in [
            "ideas/",
            "ideas/0123456789abcdef",
            "ideas/0123456789abcdef.json/x",
            "ideas/0123456789ABCDEF.json",
            "ideas/../passcode.txt",
            "ideas/0123456789abcdéf.json",
            "ideas/0123456789abcdef-other.wav",
            "ideas.json",
            "backups/0123456789abcdef.json",
        ] {
            assert_eq!(id_in(bad), None, "{bad}");
        }
    }

    #[test]
    fn it_says_why_a_file_did_not_come() {
        let listed = [Found {
            name: "ideas/a".into(),
            size: 9,
            changed: String::new(),
        }];
        let why = |name, largest| why_not(&listed, name, largest, "Something else.".into());
        assert_eq!(why("ideas/b", 10), GONE);
        assert_eq!(why("ideas/a", 8), TOO_LARGE);
        assert_eq!(why("ideas/a", 9), "Something else.");
    }
}
