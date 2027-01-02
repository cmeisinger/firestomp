//! The ideas in S3. Each has up to three files there: its two sounds, and a small one that says what it is, which goes
//! last. People can look through them, download them and delete them, whether the server still has them or not.
//! What is deleted on one side stays on the other, and what was deleted there is not copied there again.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::PoisonError;

use axum::Json;
use axum::extract::{Path as Asked, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::{Choice, Inner, Kept, Remote, Version, refusal, restoring, settled};
use crate::ideas::{self, About, FOLDER, Which, is_id};
use crate::s3::{Bucket, Coming, Found};
use crate::web::{OWN_MARK, in_the_back, is_own_page};

/// How many of the small files to read at once.
const AT_ONCE: usize = 100;
/// More than one of the small files can have, in bytes.
const LARGEST_ABOUT: u64 = 4096;

const PRETEND: &str = "This server has a pretend pedal, so it keeps nothing.";
const NO_BUCKET: &str = "Save a bucket under Remote storage first.";
const NOT_NOW: &str = "Something is playing or being recorded, and a download could make it click. Try again after \
                       that.";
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
    /// The ideas that were copied with all their files.
    whole: BTreeSet<String>,
    /// Those of which only some files are there yet.
    partly: BTreeSet<String>,
}

/// One that somebody wants to have deleted there.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Unwanted {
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
        let start = restoring::there(&choice, "");
        let mut found: BTreeMap<String, Vec<Found>> = BTreeMap::new();
        for mut file in bucket.list(&format!("{start}{FOLDER}/"))? {
            file.name = file.name.split_off(start.len());
            if let Some(id) = id_in(&file.name) {
                found.entry(id.into()).or_default().push(file);
            }
        }
        let mut abouts = BTreeMap::new();
        let mut unknown = BTreeMap::new();
        for (id, files) in &found {
            // The one here is never older.
            if let Some(about) = About::read(home, id) {
                abouts.insert(id.clone(), about);
            } else if let Some(file) = files.iter().find(|f| f.name == ideas::name_of_about(id)) {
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
                bytes: files.iter().map(|file| file.size).sum(),
                is_here: is_here(home, &id),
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
        Known {
            can_look: has_keys && self.inner.home.is_some() && !now.kept.choice.bucket.is_empty(),
            whole,
            partly,
        }
    }

    /// Have one of the two sounds come from there. Says how large it is, too.
    fn fetch_idea(&self, id: &str, which: Which) -> Result<(Coming, u64), String> {
        let (_, bucket, choice, _) = self.inner.place()?;
        if !is_id(id) {
            return Err(GONE.into());
        }
        if self.inner.calm.is_on() {
            return Err(NOT_NOW.into());
        }
        let name = restoring::there(&choice, &ideas::name_of(id, which));
        let found = bucket.list(&name)?;
        let file = found.iter().find(|file| file.name == name).ok_or(GONE)?;
        Ok((bucket.open(&name)?, file.size))
    }

    /// Delete an idea there. The one here stays, and is not copied again.
    fn delete_idea(&self, id: &str) -> Result<(), String> {
        let (_, bucket, choice, turn) = self.inner.place()?;
        if !is_id(id) {
            return Err(GONE.into());
        }
        // First, so that copying does not bring it back meanwhile.
        self.inner.change_if(turn, |kept| {
            kept.unwanted.insert(id.into());
        })?;
        let start = restoring::there(&choice, &format!("{FOLDER}/{id}"));
        let (gone, problem) = match bucket.list(&start) {
            Err(problem) => (vec![], Some(problem)),
            Ok(found) => {
                // The small one goes last. Until then, somebody can see it and try again.
                let mut names = names_of(id).to_vec();
                let there = |name: &String| restoring::there(&choice, name);
                names.retain(|name| found.iter().any(|file| file.name == there(name)));
                let (count, problem) = bucket.remove(&names.iter().map(there).collect::<Vec<_>>());
                names.truncate(count);
                (names, problem)
            }
        };
        self.inner.change_if(turn, |kept| {
            for name in &gone {
                kept.copied.remove(name);
            }
            if problem.is_some() {
                kept.unwanted.remove(id); // so what is gone of it is copied again
            }
        })?;
        problem.map_or(Ok(()), Err)
    }
}

impl Inner {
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

/// One of the two sounds, passed on to the phone while it comes.
pub(super) async fn download(
    State(remote): State<Remote>,
    Asked((id, which)): Asked<(String, Which)>,
) -> Response {
    match in_the_back(move || remote.fetch_idea(&id, which)).await {
        Ok((sound, size)) => ideas::pass_on(sound, size),
        Err(problem) => refusal(&problem),
    }
}

pub(super) async fn delete(
    State(remote): State<Remote>,
    headers: HeaderMap,
    Json(Unwanted { id }): Json<Unwanted>,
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
}
