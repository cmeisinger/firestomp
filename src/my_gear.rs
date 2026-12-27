//! Somebody's own names, notes, photos and stripes, which stand in for those that come with the app.
//!
//! They are in the folder `my-gear`, beside the app's own files, and an update leaves it alone. Each part of it is
//! optional, and says only what is to be another way. What does not make sense is left out, with a word in the log:
//! a mistake there must not keep the app from starting.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::log;
use crate::models::{About, Photo, read_json, read_names};

/// What the folder is called.
pub const FOLDER: &str = "my-gear";
/// The pictures of the app that can be replaced.
pub const ART: [&str; 3] = ["stripes.svg", "stripes-yellow.svg", "stripes-white.svg"];
/// Far more than such a picture has.
const LARGEST_ART: u64 = 200_000;

/// What is in the folder.
#[derive(Default)]
pub struct MyGear {
    folder: PathBuf,
    /// Model id to the real gear it is based on.
    names: HashMap<String, String>,
    notes: Vec<Note>,
    photos: Vec<Photo>,
}

/// What to say about some models. What is left out here stays as it is.
#[derive(Deserialize)]
struct Note {
    ids: Vec<String>,
    about: Option<String>,
    users: Option<Vec<String>>,
    videos: Option<Vec<String>>,
}

impl MyGear {
    /// Look into the folder `my-gear` in this one.
    pub fn load(beside: &Path) -> Self {
        let folder = beside.join(FOLDER);
        if !folder.is_dir() {
            return Self::default();
        }
        let photos: Vec<Photo> = or_none(&folder.join("photos/photos.json"), read_json);
        let photos = photos.into_iter().filter(|photo| {
            // Only a name, so that it cannot lead out of the folder.
            let is_name = Path::new(&photo.file).file_name() == Some(photo.file.as_ref());
            let is_there = is_name && is_plain(&folder.join("photos").join(&photo.file));
            if !is_there {
                log::warn(format_args!("{FOLDER} has no photo {}", photo.file));
            }
            is_there
        });
        Self {
            photos: photos.collect(),
            names: or_none(&folder.join("real-names.json"), read_names),
            notes: or_none(&folder.join("gear-notes.json"), read_json),
            folder,
        }
    }

    /// Put its names in place of those that come with the app.
    pub fn rename(&self, names: &mut HashMap<String, String>) {
        names.extend(self.names.clone());
    }

    /// Put what it says about the gear in place of what comes with the app.
    pub fn describe(&self, about: &mut HashMap<String, About>) {
        for note in &self.notes {
            for id in &note.ids {
                let known = about.entry(id.clone()).or_default();
                if let Some(text) = &note.about {
                    known.about.clone_from(text);
                }
                if let Some(users) = &note.users {
                    known.users.clone_from(users);
                }
                if let Some(videos) = &note.videos {
                    known.videos.clone_from(videos);
                }
            }
        }
    }

    /// Its photos, and then those of the app that still show something.
    pub fn with_photos(&self, theirs: Vec<Photo>) -> Vec<Photo> {
        let is_mine = |gear: &String| self.photos.iter().any(|photo| photo.gear.contains(gear));
        let left = theirs.into_iter().filter(|photo| {
            !photo.gear.iter().all(is_mine)
                && self.photos.iter().all(|mine| mine.file != photo.file)
        });
        self.photos.iter().cloned().chain(left).collect()
    }

    /// Where one of its photos is.
    pub fn photo(&self, name: &str) -> Option<PathBuf> {
        let is_mine = self.photos.iter().any(|photo| photo.file == name);
        is_mine.then(|| self.folder.join("photos").join(name))
    }

    /// Its own version of one of the app's pictures.
    pub fn art(&self, name: &str) -> Option<Vec<u8>> {
        if !ART.contains(&name) {
            return None;
        }
        let path = self.folder.join(name);
        if !is_plain(&path) {
            return None;
        }
        if std::fs::metadata(&path).ok()?.len() > LARGEST_ART {
            log::warn(format_args!("{FOLDER}/{name} is too large"));
            return None;
        }
        std::fs::read(path).ok()
    }
}

/// Whether it is a file and no link. Everybody can see these, so none may lead to a file elsewhere.
fn is_plain(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|about| about.is_file())
}

/// What a file has, or nothing if it is not there or makes no sense.
fn or_none<T: Default>(path: &Path, read: impl Fn(&Path) -> Result<T, String>) -> T {
    if !is_plain(path) {
        return T::default();
    }
    read(path).unwrap_or_else(|problem| {
        log::warn(format_args!("Left out: {problem}"));
        T::default()
    })
}
