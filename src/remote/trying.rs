//! Tries out whether everything on S3 can be brought back. It does what a restore does, but into
//! a new folder that is removed again, and compares what came with what is here. Nothing here,
//! on S3 or on the pedal is changed by it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use serde::de::DeserializeOwned;
use tokio::sync::Semaphore;

use super::{Inner, Kept, Now, Sounds, Version, files_in, ideas, keys};
use crate::backup::{Checked, Library};
use crate::calm::Calm;
use crate::favorites::{Favorites, NOTES};
use crate::keeping::read_kept;
use crate::kept_blocks::{BLOCKS, KeptBlock};
use crate::log;
use crate::notes::ByPreset;
use crate::s3::Access;
use crate::setlists::{SETLISTS, Setlist};
use crate::tracks;

const STARS: &str = "favorites.json";
/// How many names of files to list before only saying how many more there are.
const MOST_NAMES: usize = 5;

/// What came of trying it out.
pub struct Trial {
    /// Whether everything that was copied came back as it should.
    pub went_well: bool,
    /// The rest, in words for a person. It has no key in it, and not the bucket.
    pub report: String,
}

/// Bring everything on S3 back into a new folder, check it, and remove the folder. `home` is
/// where the server keeps its files, which are only read. An error means that nothing came back.
/// If it is `stopped`, the folder is removed too.
pub async fn try_restore(
    home: PathBuf,
    access: Access,
    stopped: impl Future<Output = ()>,
) -> Result<Trial, String> {
    // The reason could repeat a part of the file.
    let unread = |_| "The choices for remote storage on this computer cannot be read.";
    let kept = Kept::load(&home).map_err(unread)?;
    if kept.choice.bucket.is_empty() {
        return Err("No remote storage has been set up on this server.".into());
    }
    let folder = Folder::new()?;
    let inner = Arc::new(Inner {
        system: "/".into(),
        home: Some(folder.0.clone()),
        access: Box::new(move || access.clone()),
        favorites: Favorites::load(Some(folder.0.join(STARS))),
        // They are large, and there may be no room for all of them twice.
        sounds: Sounds::default(),
        keep: Box::new(|| ()),
        calm: Calm::default(),
        read: Mutex::default(),
        askers: Semaphore::new(1),
        now: Mutex::new(Now {
            kept: Kept {
                choice: kept.choice,
                ..Kept::default()
            },
            typed: keys::load(&home)?,
            ..Now::default()
        }),
        wake: Condvar::new(),
    });
    let restoring = inner.clone();
    let work = move || {
        let problem = restoring.restore(&folder.0).err();
        let came = restoring.now().kept.copied.clone();
        match problem {
            Some(None) => Err("Stopped before the end.".into()),
            Some(Some(problem)) if came.is_empty() => Err(problem),
            problem => Ok(compare(
                &home,
                &kept.copied,
                &folder.0,
                &came,
                problem.flatten(),
            )),
        }
    };
    let mut work = tokio::task::spawn_blocking(work);
    let done = tokio::select! {
        done = &mut work => done,
        () = stopped => {
            // As if something else had been chosen, which ends it after the files on their way.
            inner.now().turn += 1;
            work.await
        }
    };
    done.map_err(|_| "The trial broke off.")?
}

/// A folder of its own, which goes away with everything in it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Self, String> {
        let trouble = |e: &dyn Display| format!("No temporary folder could be made: {e}");
        let number = getrandom::u64().map_err(|e| trouble(&e))?;
        let folder = std::env::temp_dir().join(format!("firewalker-trial-{number:016x}"));
        // This fails if there is one already, so everything in it is from here.
        new_private_folder(&folder).map_err(|e| trouble(&e))?;
        Ok(Self(folder))
    }
}

/// Make a folder that only its owner can look into.
#[cfg(unix)]
fn new_private_folder(folder: &Path) -> std::io::Result<()> {
    std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(folder)
}

/// Make a folder. The one for temporary files is each person's own here.
#[cfg(not(unix))]
fn new_private_folder(folder: &Path) -> std::io::Result<()> {
    fs::create_dir(folder)
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            let folder = self.0.display();
            log::error(format_args!("Remove {folder} yourself: {error}"));
        }
    }
}

/// The lines of the report, and whether one of them is about something wrong.
#[derive(Default)]
struct Lines {
    all: Vec<String>,
    wrong: bool,
}

impl Lines {
    fn say(&mut self, line: String) {
        self.all.push(line);
    }

    /// Say what is wrong with these, if there are any.
    fn complain(&mut self, what: &str, names: &[String]) {
        if names.is_empty() {
            return;
        }
        self.wrong = true;
        self.say(format!("{what}: {}", names.len()));
        let shown = names.iter().take(MOST_NAMES);
        self.all.extend(shown.map(|name| format!("  {name}")));
        if names.len() > MOST_NAMES {
            self.say(format!("  and {} more", names.len() - MOST_NAMES));
        }
    }
}

/// Check what `came` into the `folder`, against what is at `home` and was `copied` from there.
fn compare(
    home: &Path,
    copied: &BTreeMap<String, Version>,
    folder: &Path,
    came: &BTreeMap<String, Version>,
    problem: Option<String>,
) -> Trial {
    let mut lines = Lines::default();
    let here: BTreeMap<_, _> = files_in(home).into_iter().collect();
    // Whether something was copied after it last changed.
    let is_copied = |name: &str| here.get(name).is_some_and(|v| copied.get(name) == Some(v));

    let checked = Library::new(folder.join("backups")).check();
    lines.say("Brought back from S3, into a folder of its own:".into());
    lines.say(format!("  Backups: {}", inside(&checked)));
    lines.say(format!("  Copies made before saving: {}", checked.copies));
    let stars = Small::<BTreeSet<u8>>::read(home, folder, STARS);
    stars.tell(
        &mut lines,
        "Starred presets",
        BTreeSet::len,
        is_copied(STARS),
    );
    let notes = Small::<ByPreset>::read(home, folder, NOTES);
    notes.tell(&mut lines, "Notes", BTreeMap::len, is_copied(NOTES));
    let blocks = Small::<Vec<KeptBlock>>::read(home, folder, BLOCKS);
    blocks.tell(&mut lines, "Kept blocks", Vec::len, is_copied(BLOCKS));
    let setlists = Small::<Vec<Setlist>>::read(home, folder, SETLISTS);
    setlists.tell(&mut lines, "Set lists", Vec::len, is_copied(SETLISTS));

    let is_song = |name: &&String| name.starts_with(tracks::FOLDER) && **name != tracks::LIST;
    lines.say(format!(
        "  Backing tracks: {} of {} were copied to S3. They are large, so this does not fetch them.",
        here.keys().filter(is_song).filter(|name| is_copied(name)).count(),
        here.keys().filter(is_song).count()
    ));

    let sounds = ideas::files(home);
    let is_sound = |name: &str| name.ends_with("-sound.wav");
    let is_there = |(name, version): &&(String, Version)| copied.get(name) == Some(version);
    lines.say(format!(
        "  Ideas: {} of {} were copied to S3. They are large, so this does not fetch them.",
        sounds
            .iter()
            .filter(is_there)
            .filter(|(name, _)| is_sound(name))
            .count(),
        sounds.iter().filter(|(name, _)| is_sound(name)).count()
    ));

    let (mut same, mut only_there, mut newer) = (0, 0, 0);
    let (mut different, mut unread) = (vec![], vec![]);
    for name in came.keys() {
        let Ok(there) = fs::read(folder.join(name)) else {
            unread.push(name.clone());
            continue;
        };
        match fs::read(home.join(name)) {
            Ok(own) if own == there => same += 1,
            Ok(_) if is_copied(name) => different.push(name.clone()),
            Ok(_) => newer += 1,
            Err(error) if error.kind() == ErrorKind::NotFound => only_there += 1,
            Err(_) => unread.push(format!("{name}, the one on this server")),
        }
    }
    let is_missing = |name: &&String| name.starts_with("backups/") && !came.contains_key(*name);
    let missing: Vec<_> = copied.keys().filter(is_missing).cloned().collect();
    let not_yet = here.keys().filter(is_missing);
    newer += not_yet.filter(|name| !copied.contains_key(*name)).count();
    unread.extend(checked.damaged.iter().map(|name| format!("backups/{name}")));

    lines.say("Compared with this server:".into());
    lines.say(format!("  Files that are the same: {same}"));
    lines.say(format!("  Only on S3, and no longer here: {only_there}"));
    lines.say(format!("  Changed here, or not copied yet: {newer}"));
    lines.complain("Copied once, but did not come back", &missing);
    lines.complain("Not the same as here", &different);
    lines.complain("Cannot be read", &unread);
    if let Some(problem) = problem {
        lines.complain("It did not get to the end", &[problem]);
    }
    if came.is_empty() {
        lines.complain(
            "Nothing to bring back",
            &["There are no backups on S3.".into()],
        );
    }
    let verdict = if lines.wrong {
        "Not everything can be brought back as it should."
    } else {
        "Everything that was copied can be brought back."
    };
    lines.say(verdict.into());
    Trial {
        went_well: !lines.wrong,
        report: lines.all.join("\n"),
    }
}

/// How many backups there are, and of what.
fn inside(checked: &Checked) -> String {
    format!(
        "{}, with {} presets, {} impulse responses and {} favorite blocks",
        checked.backups, checked.presets, checked.responses, checked.favorites
    )
}

/// One of the small files, as it is here and as it came.
struct Small<T> {
    file: &'static str,
    here: Result<T, String>,
    came: Result<T, String>,
}

impl<T: DeserializeOwned + Default + PartialEq> Small<T> {
    fn read(home: &Path, folder: &Path, file: &'static str) -> Self {
        let read = |place: &Path| read_kept(&place.join(file)).map(Option::unwrap_or_default);
        Self {
            file,
            here: read(home),
            came: read(folder),
        }
    }

    /// Say how many came, and how that compares. `is_copied` is whether it has not changed
    /// here since it was copied.
    fn tell(&self, lines: &mut Lines, what: &str, count: fn(&T) -> usize, is_copied: bool) {
        let (Ok(here), Ok(came)) = (&self.here, &self.came) else {
            lines.complain("Cannot be read", &[self.file.into()]);
            return;
        };
        let compared = if here == came {
            "the same as here"
        } else if is_copied {
            lines.wrong = true;
            "NOT the same as here"
        } else {
            "changed here since they were copied"
        };
        lines.say(format!("  {what}: {}, {compared}", count(came)));
    }
}
