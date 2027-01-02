//! Copies what the server keeps to S3, in the background: the backups, which have all that is on the
//! pedal, the starred presets, the notes, the backing tracks, the ideas, and how the Pi is set up. Nothing ever
//! waits for it, but it waits while something plays or is recorded. It deletes nothing there by itself, except old
//! backups if somebody chose how many to keep. It can bring them back from there too, except for how the Pi is set up.

mod ideas;
mod keys;
mod restoring;
mod setup;
mod tidying;
mod trying;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

use crate::calm::Calm;
use crate::favorites::{Favorites, NOTES};
use crate::ideas::Ideas;
use crate::keeping::{is_aside, keep, or_put_aside};
use crate::kept_blocks::BLOCKS;
use crate::log;
use crate::s3::{self, Access, Bucket, Keys};
use crate::setlists::SETLISTS;
use crate::tracks::{self, Tracks};
use crate::web::{in_the_back, is_own_page};

pub use keys::Typed;
pub use trying::{Trial, try_restore};

/// How often to look for something new to copy.
const EVERY: Duration = Duration::from_mins(1);
/// The same after a problem, which is seldom over in a minute.
const AFTER_PROBLEM: Duration = Duration::from_mins(5);
/// A file changed more recently than this may still be being written.
const SETTLED: Duration = Duration::from_secs(5);
/// How long there has to be a problem before it is more than the internet being away for an evening.
const TOO_LONG: Duration = Duration::from_hours(24);
/// How many files go at once, before the page hears how far it is.
const AT_ONCE: usize = 25;
/// The same in bytes, as a track can be as large as thousands of presets.
const MOST_AT_ONCE: u64 = 32 * 1024 * 1024;
/// How many phones can ask S3 something at the same time.
const MOST_ASKERS: usize = 4;
/// Where the choices are kept, and what has been copied.
const FILE: &str = "remote-storage.json";
/// More than the choices can take, in bytes.
const LARGEST_CHOICE: usize = 2048;

/// What the ARN of a bucket starts with, which is how Amazon names it in full.
const ARN: &str = "arn:aws:s3:::";

/// What people choose on the page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub enabled: bool,
    /// Its name. The page sends its ARN, which has the name in it.
    pub bucket: String,
    pub region: String,
    /// Goes in front of every name, so that a bucket can have other things too.
    pub folder: String,
}

impl Choice {
    /// Refuse what S3 would not take. These also end up in an address, where
    /// some characters would change where it leads.
    fn check(mut self) -> Result<Self, &'static str> {
        for text in [&mut self.bucket, &mut self.region, &mut self.folder] {
            *text = text.trim().trim_matches('/').into();
        }
        if let Some(name) = self.bucket.strip_prefix(ARN) {
            if name.contains('/') {
                return Err("That ARN is for files in a bucket. Leave out the / and what follows.");
            }
            self.bucket = name.into();
        } else if self.bucket.starts_with("arn:") {
            return Err("The ARN of a bucket looks like arn:aws:s3:::my-pedal.");
        }
        let small = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        let has_only = |text: &str, others: &str| {
            text.starts_with(small) && text.chars().all(|c| small(c) || others.contains(c))
        };
        let fits = |text: &str| (3..=63).contains(&text.len());
        let named = |text: &str| {
            text.chars()
                .all(|c| c.is_ascii_alphanumeric() || " -_.".contains(c))
        };
        if !self.enabled && self.bucket.is_empty() && self.region.is_empty() {
            return Ok(self);
        }
        if !fits(&self.bucket) || !has_only(&self.bucket, "-.") || self.bucket.contains("..") {
            return Err("A bucket's name has 3 to 63 small letters, digits, dots and dashes.");
        }
        if !fits(&self.region) || !has_only(&self.region, "-") {
            return Err("A region looks like us-east-1.");
        }
        let parts: Vec<_> = self.folder.split('/').collect();
        let fine = parts
            .iter()
            .all(|p| named(p) && !p.is_empty() && !p.starts_with('.'));
        if self.folder.len() > 100 || !(self.folder.is_empty() || fine) {
            return Err("Use only letters, digits, spaces, dots and dashes for the folder.");
        }
        Ok(self)
    }
}

/// How a file was when it was copied: its size, and when it was last changed.
type Version = (u64, u64);

/// What is kept in the file.
#[derive(Default, Serialize, Deserialize)]
struct Kept {
    choice: Choice,
    #[serde(default)]
    copied: BTreeMap<String, Version>,
    /// The lists there that can be replaced, as what was in them is here too or was put aside.
    #[serde(default)]
    replaceable: BTreeSet<String>,
    /// The ideas that somebody deleted there, by their ids, so that they are not copied there again.
    #[serde(default)]
    unwanted: BTreeSet<String>,
    /// When the last copying was done, in seconds since 1970.
    #[serde(default)]
    last: Option<u64>,
}

impl Kept {
    /// Read it from the folder with everything else, if it is there.
    fn load(home: &Path) -> Result<Self, String> {
        match std::fs::read(home.join(FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{FILE}: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{FILE}: {e}")),
        }
    }
}

#[derive(Default)]
struct Now {
    kept: Kept,
    /// The key typed into the app. It goes before any other that the server has.
    typed: Option<Keys>,
    /// Goes up with every choice, so that copying knows it is out of date.
    turn: u64,
    /// Somebody asked for it, so do not wait.
    asked: bool,
    copying: bool,
    waiting: usize,
    problem: Option<String>,
    /// Since when there has been one each time.
    failing: Option<Instant>,
    /// What there was when the key was not allowed to remove an old backup there. It is tried again once that
    /// is different, or somebody asks.
    refused: Option<tidying::Refused>,
    /// The ideas that somebody wants back from there, in the order in which they come.
    wanted: Vec<String>,
    /// The ideas that are being deleted there just now, once for everybody who does.
    deleting: Vec<String>,
    /// Why the last of those that are wanted did not come.
    not_back: Option<String>,
    /// Somebody asked to have everything back, and it is not all here yet.
    restoring: bool,
    /// What came of that the last time: how many files, or what went wrong.
    restored: Option<Result<usize, String>>,
}

/// What the page shows.
#[derive(Debug, Clone, Serialize)]
pub struct Status {
    #[serde(flatten)]
    pub choice: Choice,
    /// Whether the server has keys.
    pub has_keys: bool,
    /// The access key ID of one that was typed into the app, and can be removed there. Never
    /// its secret, and nothing of a key that the server found on its own computer.
    pub key_id: Option<String>,
    /// Where the storage is, if it is not Amazon's.
    pub endpoint: Option<String>,
    /// Whether this server keeps anything at all. A pretend pedal does not.
    pub can_copy: bool,
    /// Whether there is anything to copy of how the computer is set up.
    pub has_setup: bool,
    /// Files of that which are not copied, as they seem to have a key or a password in them.
    pub left_out: Vec<String>,
    /// Those that are not copied as they cannot be read, or are far too large.
    pub unread: Vec<String>,
    pub copying: bool,
    /// How many files are still to go.
    pub waiting: usize,
    /// How many files are there.
    pub copied: usize,
    pub last: Option<u64>,
    pub problem: Option<String>,
    /// The problem has lasted for so long that somebody should look at it.
    pub stopped: bool,
    /// Old backups stay there, as the key may not delete.
    pub may_not_delete: bool,
    pub restoring: bool,
    /// How many files the last restore brought back.
    pub restored: Option<usize>,
    pub restore_problem: Option<String>,
}

impl Now {
    /// Whether somebody waits for something from there. That goes before sending anything.
    fn is_awaited(&self) -> bool {
        self.restoring || !self.wanted.is_empty()
    }
}

/// Where songs and ideas go when they come back from S3. Without a place they stay there.
#[derive(Clone, Default)]
pub struct Sounds {
    pub tracks: Option<Tracks>,
    pub ideas: Option<Ideas>,
}

struct Inner {
    /// Where everything is kept. `None` copies nothing.
    home: Option<PathBuf>,
    /// Where this computer's own files begin.
    system: PathBuf,
    access: Box<dyn Fn() -> Access + Send + Sync>,
    favorites: Favorites,
    sounds: Sounds,
    /// Asks for a copy of what is only on the pedal, to find among the backups later.
    keep: Box<dyn Fn() + Send + Sync>,
    /// Whether something plays or is recorded. Sending meanwhile could make it click: the network and the pedal share
    /// one line in a Raspberry Pi 3.
    calm: Calm,
    now: Mutex<Now>,
    /// What the small files of ideas there said, and when they were put there.
    read: Mutex<BTreeMap<String, (String, crate::ideas::About)>>,
    /// Lets only a few phones ask S3 at once. Each has a program of its own, which goes on if the phone gives up.
    askers: Semaphore,
    wake: Condvar,
}

/// A handle to the copying, which goes on by itself.
#[derive(Clone)]
pub struct Remote {
    inner: Arc<Inner>,
}

impl Remote {
    /// Start copying what is in this folder, if that was chosen before. `keep` is called
    /// each time before looking for something new. `system` is where this computer's own files
    /// begin, which is `/` except in tests. Nothing is sent while it should be `calm`.
    pub fn start(
        home: Option<PathBuf>,
        system: &Path,
        favorites: Favorites,
        sounds: Sounds,
        access: impl Fn() -> Access + Send + Sync + 'static,
        keep: impl Fn() + Send + Sync + 'static,
        calm: Calm,
    ) -> Self {
        let (mut kept, mut typed) = (Kept::default(), None);
        if let Some(home) = &home {
            kept = or_put_aside(&home.join(FILE), Kept::load(home));
            typed = keys::load_or_none(home);
        }
        // A list that is no longer here, or not all of it, must not take the place of the whole one there.
        let is_shorter = |name: &str| {
            let is_aside = |home: &PathBuf| is_aside(&home.join(name));
            let is_whole = |home: &PathBuf| !is_aside(home) && restoring::is_readable(home, name);
            let tracks = sounds.tracks.as_ref().filter(|_| name == tracks::LIST);
            !home.as_ref().is_some_and(is_whole) || tracks.is_some_and(Tracks::is_missing_some)
        };
        let mut has_shorter = false;
        for name in restoring::LISTS.into_iter().filter(|name| is_shorter(name)) {
            let was_there = kept.copied.remove(name).is_some();
            has_shorter |= kept.replaceable.remove(name) || was_there;
        }
        let remote = Self {
            inner: Arc::new(Inner {
                home,
                system: system.into(),
                access: Box::new(access),
                favorites,
                sounds,
                keep: Box::new(keep),
                calm,
                read: Mutex::default(),
                askers: Semaphore::new(MOST_ASKERS),
                now: Mutex::new(Now {
                    kept,
                    typed,
                    ..Now::default()
                }),
                wake: Condvar::new(),
            }),
        };
        if has_shorter && let Err(problem) = remote.inner.store(&remote.inner.now().kept) {
            log::error(format_args!("{problem}"));
        }
        if remote.inner.home.is_some() {
            let inner = remote.inner.clone();
            std::thread::spawn(move || inner.work());
        }
        remote
    }

    /// How it goes.
    pub fn status(&self) -> Status {
        let access = self.inner.access();
        let now = self.inner.now();
        let restored = now.restored.clone().transpose();
        let [left_out, unread] = if now.kept.choice.enabled {
            setup::left_out(&self.inner.system)
        } else {
            Default::default()
        };
        Status {
            choice: now.kept.choice.clone(),
            has_keys: access.keys.is_some(),
            key_id: now.typed.as_ref().map(|keys| keys.id.clone()),
            endpoint: access.endpoint,
            can_copy: self.inner.home.is_some(),
            left_out,
            unread,
            has_setup: !setup::files(&self.inner.system).is_empty(),
            copying: now.copying,
            waiting: now.waiting,
            copied: now.kept.copied.len(),
            last: now.kept.last,
            problem: now.problem.clone(),
            stopped: has_stopped(now.failing.map(|since| since.elapsed())),
            may_not_delete: now.refused.is_some(),
            restoring: now.restoring,
            restored: restored.clone().ok().flatten(),
            restore_problem: restored.err(),
        }
    }

    /// Copy to there from now on, or no longer.
    pub fn choose(&self, choice: Choice) -> Result<(), String> {
        let choice = choice.check()?;
        let mut now = self.inner.now();
        let before = &now.kept.choice;
        let elsewhere = (&choice.bucket, &choice.region, &choice.folder)
            != (&before.bucket, &before.region, &before.folder);
        let mut kept = Kept {
            choice,
            ..Kept::default()
        };
        if !elsewhere {
            kept.copied = std::mem::take(&mut now.kept.copied);
            kept.replaceable = std::mem::take(&mut now.kept.replaceable);
            kept.unwanted = std::mem::take(&mut now.kept.unwanted);
            kept.last = now.kept.last;
        }
        now.kept = kept;
        now.wanted.clear();
        now.not_back = None;
        now.turn += 1;
        now.waiting = 0;
        now.refused = None;
        now.problem = None;
        now.restored = None;
        self.inner.store(&now.kept)?;
        self.inner.hurry(now);
        Ok(())
    }

    /// Get in with this key from now on, or with the server's own again.
    pub fn take_keys(&self, typed: Typed) -> Result<(), String> {
        let keys = typed.check()?;
        let Some(home) = &self.inner.home else {
            return Err("This server has a pretend pedal, so it keeps nothing.".into());
        };
        let mut now = self.inner.now();
        keys::store(home, keys.as_ref())?;
        now.typed = keys;
        now.refused = None;
        now.problem = None;
        now.restored = None;
        self.inner.hurry(now);
        Ok(())
    }

    /// Look for something to copy right away.
    pub fn copy_now(&self) {
        self.inner.hurry(self.inner.now());
    }

    /// Bring back what is there and not here. It works with copying off too.
    pub fn restore(&self) -> Result<(), String> {
        let mut now = self.inner.now();
        if self.inner.home.is_none() {
            return Err("This server has a pretend pedal, so it keeps nothing.".into());
        }
        if now.kept.choice.bucket.is_empty() {
            return Err("Save a bucket first.".into());
        }
        now.restoring = true;
        now.restored = None;
        self.inner.hurry(now);
        Ok(())
    }
}

impl Inner {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How to get in, by now.
    fn access(&self) -> Access {
        let mut access = (self.access)();
        if let Some(keys) = &self.now().typed {
            access.keys = Some(keys.clone());
        }
        access
    }

    fn hurry(&self, mut now: MutexGuard<'_, Now>) {
        now.asked = true;
        // So that the page does not say it is done before it has begun.
        now.copying = now.kept.choice.enabled && self.home.is_some();
        self.wake.notify_all();
    }

    /// Write down what was chosen and copied.
    fn store(&self, kept: &Kept) -> Result<(), String> {
        let Some(home) = &self.home else {
            return Ok(());
        };
        keep(&home.join(FILE), kept)
            .map_err(|e| format!("This could not be stored on the server: {e}"))
    }

    /// Copy what is new, wait, and look again, for as long as the program runs.
    fn work(&self) {
        let home = self.home.as_deref().expect("not started without one");
        // What the power cut off.
        let _ = std::fs::remove_dir_all(home.join(ideas::ARRIVING));
        loop {
            if self.now().restoring {
                let result = self.restore(home);
                let mut now = self.now();
                now.restoring = false;
                now.waiting = 0;
                now.restored = match result {
                    Ok(files) => Some(Ok(files)),
                    Err(problem) => problem.map(Err),
                };
            }
            self.fetch_wanted(home);
            // A restore asked for during this is not missed: it stays asked for.
            let copied = self.copy(home);
            // Only ever holds what was on its way.
            let _ = std::fs::remove_dir_all(home.join(setup::HELD));
            let mut now = self.now();
            now.copying = now.asked && now.kept.choice.enabled; // it looks again at once
            let pause = if copied.is_err() {
                AFTER_PROBLEM
            } else {
                EVERY
            };
            // Having to wait says nothing about whether the problem from before is over.
            if copied != Ok(false) {
                now.problem = copied.err().flatten();
                now.failing = now
                    .problem
                    .is_some()
                    .then(|| now.failing.unwrap_or_else(Instant::now));
                if let Some(problem) = &now.problem {
                    log::warn(format_args!("Copying to S3 stopped: {problem}"));
                }
            }
            let _waited = self
                .wake
                .wait_timeout_while(now, pause, |now| !now.asked && !now.is_awaited())
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Copy everything that is not there yet. An error without words means that
    /// something else was chosen meanwhile. Says whether it got to the end, and not if it has to be calm.
    fn copy(&self, home: &Path) -> Result<bool, Option<String>> {
        let (choice, turn, was_asked) = {
            let mut now = self.now();
            let was_asked = std::mem::take(&mut now.asked);
            (now.kept.choice.clone(), now.turn, was_asked)
        };
        if !choice.enabled {
            return Ok(true);
        }
        // It takes the pedal a moment, so what comes of it is found the next time.
        (self.keep)();
        let bucket = Bucket::new(&choice.bucket, &choice.region, &self.access())?;
        let mut found = files_in(home);
        found.extend(setup::files(&self.system));
        // They are large and many, so all else goes first.
        found.extend(ideas::files(home));
        let new: Vec<_> = {
            let mut now = self.now();
            let copied = &now.kept.copied;
            let new = found.into_iter();
            let new = new.filter(|(n, v)| copied.get(n) != Some(v) && !now.kept.is_unwanted(n));
            // One that is damaged and could not be put aside would be of no use there.
            let is_list = |name: &str| restoring::LISTS.contains(&name);
            let new = new.filter(|(n, _)| !is_list(n) || restoring::is_readable(home, n));
            let new = new.collect();
            let new = setup::hold(home, &self.system, new)
                .map_err(|e| format!("This could not be stored on the server: {e}"))?;
            now.waiting = new.len();
            now.copying = !new.is_empty() && !self.calm.is_on();
            new
        };
        if self.calm.is_on() {
            return Ok(false);
        }
        self.keep_earlier(home, &bucket, &choice, turn, &new)?;
        let first_idea = new
            .iter()
            .position(|(name, _)| ideas::id_in(name).is_some());
        let (others, ideas) = new.split_at(first_idea.unwrap_or(new.len()));
        // Nothing that goes wrong with an idea holds up a backup.
        if !self.send(home, &bucket, &choice, turn, others)? {
            return Ok(false);
        }
        self.tidy(home, &bucket, &choice, turn, was_asked)?;
        let swept = self.sweep(home, &bucket, &choice, turn);
        if swept == Err(None) {
            return Err(None);
        }
        let is_done = self.send(home, &bucket, &choice, turn, ideas)?;
        swept.map(|()| is_done)
    }

    /// Send these. Says whether all of them went. If it has to be calm, they go later, which is no problem.
    fn send(
        &self,
        home: &Path,
        bucket: &Bucket,
        choice: &Choice,
        turn: u64,
        new: &[(String, Version)],
    ) -> Result<bool, Option<String>> {
        let is_large = |name: &str| {
            let folder = name.split('/').next().filter(|_| name.contains('/'));
            [Some(tracks::FOLDER), Some(crate::ideas::FOLDER)].contains(&folder)
        };
        // One of an idea can be as large as all that goes at once, and what has arrived is only known at the end.
        let are_ideas = new
            .first()
            .is_some_and(|(name, _)| ideas::id_in(name).is_some());
        let parts = if are_ideas {
            new.chunks(1).collect()
        } else {
            portions(new)
        };
        for some in parts {
            let files: Vec<_> = some
                .iter()
                .map(|(name, _)| (setup::place(home, name), restoring::there(choice, name)))
                .collect();
            let was_stopped = Cell::new(false);
            let (arrived, problem) = bucket.put_until(&files, || {
                was_stopped.set(self.calm.is_on() || self.now().is_awaited());
                was_stopped.get()
            });
            let mut now = self.now();
            if now.turn != turn {
                now.asked = true; // look again at once, for the new choice
                return Err(None);
            }
            now.kept.copied.extend(some[..arrived].iter().cloned());
            now.waiting -= arrived;
            log::debug(format_args!("Copied {arrived} files to S3"));
            now.kept.last = Some(seconds_since_1970(SystemTime::now()));
            self.store(&now.kept)?;
            if arrived < some.len() && was_stopped.get() {
                now.asked |= now.is_awaited(); // then it goes on right after that
                return Ok(false);
            }
            // Songs and ideas take long, so what is new by now goes first, and so does somebody who wants to restore.
            // One can also have been deleted before its turn came, which is no problem.
            let next = some.get(arrived).map(|(name, _)| name);
            let is_gone = next.is_some_and(|name| !setup::place(home, name).exists());
            let is_long = problem.is_none() && some.iter().any(|(name, _)| is_large(name));
            if is_gone || (is_long && now.waiting > 0) {
                now.asked = true;
                return Err(None);
            }
            if let Some(problem) = problem {
                return Err(Some(problem));
            }
        }
        Ok(true)
    }

    /// Another server can have left its lists there, such as the one that this one replaces. What is only
    /// in those would be lost when the ones from here go in their place, so they are put aside there.
    fn keep_earlier(
        &self,
        home: &Path,
        bucket: &Bucket,
        choice: &Choice,
        turn: u64,
        new: &[(String, Version)],
    ) -> Result<(), Option<String>> {
        let first: Vec<_> = {
            let now = self.now();
            let is_first = |name: &&str| {
                let is_new = !now.kept.copied.contains_key(*name);
                let is_safe = now.kept.replaceable.contains(*name);
                is_new && !is_safe && new.iter().any(|(n, _)| n == name)
            };
            restoring::LISTS.into_iter().filter(is_first).collect()
        };
        let folder = home.join(restoring::ARRIVING);
        let time = seconds_since_1970(SystemTime::now());
        let result = first
            .into_iter()
            .try_for_each(|name| -> Result<(), String> {
                restoring::put_aside(bucket, choice, name, &home.join(name), &folder, time)?;
                // At once, or it would be put aside again if something goes wrong before the list is there.
                let mut now = self.now();
                if now.turn == turn {
                    now.kept.replaceable.insert(name.into());
                    self.store(&now.kept)?;
                }
                Ok(())
            });
        // Only ever holds what was on its way.
        let _ = std::fs::remove_dir_all(&folder);
        match result {
            // A key that may only put files there cannot look. Nothing can be restored with that one either.
            Err(problem) if s3::is_forbidden(&problem) => Ok(()),
            other => other.map_err(Some),
        }
    }
}

/// Split these up into as many as go at once.
fn portions(files: &[(String, Version)]) -> Vec<&[(String, Version)]> {
    let mut portions = vec![];
    let (mut start, mut size) = (0, 0);
    for (at, (_, (bytes, _))) in files.iter().enumerate() {
        if at > start && (at - start == AT_ONCE || size + bytes > MOST_AT_ONCE) {
            portions.push(&files[start..at]);
            (start, size) = (at, 0);
        }
        size += bytes;
    }
    if start < files.len() {
        portions.push(&files[start..]);
    }
    portions
}

/// How a file is, to tell later whether it has changed.
fn version_of(about: &std::fs::Metadata) -> Version {
    let changed = about.modified().unwrap_or(UNIX_EPOCH);
    let changed = changed.duration_since(UNIX_EPOCH).unwrap_or_default();
    (about.len(), changed.as_millis() as u64)
}

fn seconds_since_1970(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs())
}

/// Whether copying has failed for too long to wait for it to get better.
fn has_stopped(failing_for: Option<Duration>) -> bool {
    failing_for.is_some_and(|time| time >= TOO_LONG)
}

/// The files worth copying, by their place in the folder, with `/` between the
/// parts. The passcode is not among them: it is a secret, and easily made again.
fn files_in(home: &Path) -> Vec<(String, Version)> {
    let mut found = vec![];
    let places = [
        "favorites.json",
        NOTES,
        BLOCKS,
        SETLISTS,
        "backups",
        tracks::LIST,
        tracks::FOLDER,
    ];
    let mut places = places.map(String::from).to_vec();
    while let Some(place) = places.pop() {
        let path = home.join(&place);
        // Not where a link leads, which may be anywhere on this computer.
        let Ok(about) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if about.is_dir() {
            let inside = std::fs::read_dir(&path).into_iter().flatten().flatten();
            let names = inside.filter_map(|entry| entry.file_name().into_string().ok());
            // An automatic backup that may turn out to have nothing new, or a track that is on its way here.
            let names = names.filter(|name| !name.starts_with('.') && !name.ends_with(".part"));
            places.extend(names.map(|name| format!("{place}/{name}")));
        } else if let Some(version) = settled(&path) {
            found.push((place, version));
        }
    }
    found.sort();
    found
}

/// How a file is, unless it may still be being written, or is something else.
fn settled(path: &Path) -> Option<Version> {
    // Not where a link leads.
    let about = std::fs::symlink_metadata(path).ok()?;
    let changed = about.modified().unwrap_or(UNIX_EPOCH);
    let age = SystemTime::now().duration_since(changed);
    let is_fine = about.is_file() && age.is_ok_and(|age| age >= SETTLED);
    is_fine.then(|| version_of(&about))
}

/// The page asks how it goes, and says where to copy to.
pub fn router(remote: Remote) -> Router {
    Router::new()
        .route("/remote", get(status).post(choose))
        .route("/remote/copy", post(copy_now))
        .route("/remote/keys", post(take_keys))
        .route("/remote/restore", post(restore))
        .route("/remote/ideas", get(ideas::list))
        .route("/remote/ideas/known", get(ideas::known))
        .route("/remote/ideas/restore", post(ideas::restore))
        .route("/remote/ideas/delete", post(ideas::delete))
        .route("/remote/ideas/{id}", get(ideas::look))
        .layer(DefaultBodyLimit::max(LARGEST_CHOICE))
        .with_state(remote)
}

/// Looking for the keys reads a file, so this is not done where phones wait.
async fn status(State(remote): State<Remote>) -> Response {
    match tokio::task::spawn_blocking(move || remote.status()).await {
        Ok(status) => Json(status).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// Answers like `status`, or with what is wrong.
async fn choose(
    State(remote): State<Remote>,
    headers: HeaderMap,
    Json(choice): Json<Choice>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let chosen = remote.clone();
    match in_the_back(move || chosen.choose(choice)).await {
        Ok(()) => status(State(remote)).await,
        Err(problem) => refusal(&problem),
    }
}

/// What to answer when something cannot be done.
fn refusal(problem: &str) -> Response {
    let problem = Json(serde_json::json!({ "problem": problem }));
    (StatusCode::UNPROCESSABLE_ENTITY, problem).into_response()
}

/// Answers like `status`, which has nothing of the key in it.
async fn take_keys(
    State(remote): State<Remote>,
    headers: HeaderMap,
    Json(typed): Json<Typed>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let given = remote.clone();
    match in_the_back(move || given.take_keys(typed)).await {
        Ok(()) => status(State(remote)).await,
        Err(problem) => refusal(&problem),
    }
}

async fn restore(State(remote): State<Remote>, headers: HeaderMap) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let asked = remote.clone();
    match in_the_back(move || asked.restore()).await {
        Ok(()) => status(State(remote)).await,
        Err(problem) => refusal(&problem),
    }
}

async fn copy_now(State(remote): State<Remote>, headers: HeaderMap) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let asked = remote.clone();
    let _ = tokio::task::spawn_blocking(move || asked.copy_now()).await;
    status(State(remote)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(bucket: &str, region: &str, folder: &str) -> Choice {
        Choice {
            enabled: true,
            bucket: bucket.into(),
            region: region.into(),
            folder: folder.into(),
        }
    }

    #[test]
    fn copying_has_stopped_after_a_day_of_problems() {
        assert!(!has_stopped(None));
        assert!(!has_stopped(Some(Duration::from_hours(23))));
        assert!(has_stopped(Some(Duration::from_hours(24))));
    }

    #[test]
    fn only_what_s3_takes_can_be_chosen() {
        let tidy = choice(" my-bucket ", "eu-west-1", "/pedal/live room/").check();
        assert_eq!(
            tidy.unwrap(),
            choice("my-bucket", "eu-west-1", "pedal/live room")
        );
        let by_arn = choice(" arn:aws:s3:::my-bucket ", "eu-west-1", "").check();
        assert_eq!(by_arn.unwrap().bucket, "my-bucket");
        for (arn, why) in [
            ("arn:aws:s3:::my-bucket/*", "files in a bucket"),
            ("arn:aws:iam::123456789012:user/me", "looks like"),
            ("arn:aws:s3:::", "small letters"),
        ] {
            let problem = choice(arn, "eu-west-1", "").check().unwrap_err();
            assert!(problem.contains(why), "{arn}: {problem}");
        }
        assert!(choice("abc", "auto", "").check().is_ok());
        assert!(Choice::default().check().is_ok());
        for (bucket, region, folder) in [
            ("", "eu-west-1", ""),
            ("My-Bucket", "eu-west-1", ""),
            ("a..b", "eu-west-1", ""),
            ("bucket/other", "eu-west-1", ""),
            ("bucket", "", ""),
            ("bucket", "evil.example/", ""),
            ("bucket", "x@evil", ""),
            ("bucket", "eu-west-1", "../up"),
            ("bucket", "eu-west-1", "a//b"),
            ("bucket", "eu-west-1", "a?b"),
            // curl on a Raspberry Pi signs a plus in a question wrongly, so it could not be listed.
            ("bucket", "eu-west-1", "my+pedal"),
        ] {
            let checked = choice(bucket, region, folder).check();
            assert!(checked.is_err(), "{bucket} {region} {folder}");
        }
    }

    #[test]
    fn many_small_files_go_at_once_and_large_ones_alone() {
        let files = |sizes: &[u64]| -> Vec<_> {
            let files = sizes.iter().enumerate();
            files.map(|(n, size)| (n.to_string(), (*size, 0))).collect()
        };
        let counts = |sizes: &[u64]| -> Vec<_> {
            let files = files(sizes);
            portions(&files).iter().map(|some| some.len()).collect()
        };
        assert_eq!(counts(&[]), [0; 0]);
        assert_eq!(counts(&[1; 60]), [25, 25, 10]);
        let large = MOST_AT_ONCE + 1;
        assert_eq!(counts(&[1, 1, large, large, 1]), [2, 1, 1, 1]);
    }

    #[test]
    fn a_pretend_pedal_copies_nothing() {
        let remote = Remote::start(
            None,
            Path::new("/"),
            Favorites::load(None),
            Sounds::default(),
            Access::default,
            || (),
            Calm::default(),
        );
        remote.choose(choice("bucket", "eu-west-1", "")).unwrap();
        remote.copy_now();
        assert!(remote.restore().is_err());
        let status = remote.status();
        assert!(status.choice.enabled && !status.can_copy && !status.copying);
    }
}
