//! Keeps small files so that losing power cannot leave half of one, and puts aside those that can no longer be
//! read. The program has to start whatever is in them, as nobody could repair them from a phone otherwise.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use axum::extract::Extension;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::log;
use crate::web::is_own_page;

/// The files that somebody has to hear about when they were put aside.
const TOLD: [&str; 9] = [
    "blocks.json",
    "favorites.json",
    "notes.json",
    "setlists.json",
    "tracks.json",
    "ideas.json",
    "remote-storage.json",
    "s3-keys.json",
    "passcode.txt",
];

/// Put this in a file. It is on the disk before it takes the place of what was there.
pub fn write(file: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    swap_in(file, contents.as_ref(), &mut OpenOptions::new())
}

/// The same for a secret. Where the system allows it, only the file's owner can read it.
pub(crate) fn write_private(file: &Path, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    swap_in(file, contents.as_ref(), &mut options)
}

fn swap_in(file: &Path, contents: &[u8], options: &mut OpenOptions) -> io::Result<()> {
    let new = file.with_extension("new");
    // One that was left behind could be open to others.
    remove(&new)?;
    let mut written = options.write(true).create_new(true).open(&new)?;
    written.write_all(contents)?;
    written.sync_all()?;
    drop(written);
    fs::rename(&new, file)
}

/// Remove a file, if it is there.
pub(crate) fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Keep something in a file.
pub fn keep(file: &Path, what: &impl Serialize) -> io::Result<()> {
    write(file, serde_json::to_string(what)?)
}

/// Read what was kept in a file. `None` if there is no such file yet.
pub fn read_kept<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, String> {
    let read = match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => Err(error.to_string()),
    };
    read.map(Some)
        .map_err(|error| format!("{}: {error}", file.display()))
}

/// What was read from this file, or else what there is without one. Then the file is put aside.
pub(crate) fn or_put_aside<T: Default>(file: &Path, read: Result<T, String>) -> T {
    read.unwrap_or_else(|problem| {
        log::error(format_args!("{problem}"));
        put_aside(file);
        T::default()
    })
}

/// Call a file that is of no use `.damaged`, so that nothing is written over it. One that was put aside before stays,
/// under another name.
pub(crate) fn put_aside(file: &Path) {
    let aside = aside(file);
    match make_room(&aside).and_then(|()| fs::rename(file, &aside)) {
        Ok(()) => log::warn(format_args!("It is kept as {}", aside.display())),
        Err(error) => log::error(format_args!("It could not be put aside: {error}")),
    }
}

fn aside(file: &Path) -> PathBuf {
    file.with_extension("damaged")
}

/// What the earlier ones are called.
fn earlier(aside: &Path) -> impl Iterator<Item = PathBuf> {
    (2..).map(|number| aside.with_extension(format!("damaged-{number}")))
}

/// Give the last one that was put aside a name of its own.
fn make_room(aside: &Path) -> io::Result<()> {
    if !aside.exists() {
        return Ok(());
    }
    let free = earlier(aside).find(|name| !name.exists());
    fs::rename(aside, free.expect("there is always another number"))
}

/// Whether this file was put aside, and nobody has seen that yet.
pub(crate) fn is_aside(file: &Path) -> bool {
    aside(file).exists()
}

/// Remove what was put aside of a file with a secret, which nobody would look for there. If that fails, the new one
/// can be kept all the same.
pub(crate) fn forget_aside(file: &Path) {
    let aside = aside(file);
    let others = earlier(&aside).take_while(|name| name.exists());
    for name in std::iter::once(aside.clone()).chain(others) {
        if let Err(error) = remove(&name) {
            log::warn(format_args!("{} is still there: {error}", name.display()));
        }
    }
}

/// The server's own folder, for telling the phones which files were put aside there.
#[derive(Clone)]
pub struct Home {
    pub folder: PathBuf,
    /// Whether phones may say that they have seen it.
    pub may_change: bool,
}

impl Home {
    /// The files that were put aside, by the names they had, until somebody has seen that.
    pub fn damaged(&self) -> Vec<&'static str> {
        let is_aside = |name: &&str| is_aside(&self.folder.join(name));
        TOLD.into_iter().filter(is_aside).collect()
    }

    /// Somebody has seen it. The files stay.
    pub fn seen(&self) -> io::Result<()> {
        TOLD.iter()
            .try_for_each(|name| make_room(&aside(&self.folder.join(name))))
    }
}

/// Which files were put aside. Without a folder there are none.
pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new().route("/damaged", get(damaged).post(seen))
}

async fn damaged(home: Option<Extension<Home>>) -> Json<Vec<&'static str>> {
    Json(home.map_or_else(Vec::new, |Extension(home)| home.damaged()))
}

async fn seen(home: Option<Extension<Home>>, headers: HeaderMap) -> Response {
    let Some(Extension(home)) = home else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !is_own_page(&headers) || !home.may_change {
        return StatusCode::FORBIDDEN.into_response();
    }
    match home.seen() {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own, which goes away again.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("firewalker-keeping-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn names(&self) -> Vec<String> {
            let found = fs::read_dir(&self.0).unwrap().flatten();
            let mut names: Vec<_> = found
                .map(|file| file.file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_file_is_swapped_in_whole() {
        let folder = Folder::new("whole");
        let file = folder.0.join("notes.json");
        // Left behind when the power went.
        fs::write(folder.0.join("notes.new"), "half of someth").unwrap();
        for text in ["first", "2nd"] {
            write(&file, text).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        assert_eq!(folder.names(), ["notes.json"]);
        assert!(write(&folder.0.join("nowhere/notes.json"), "").is_err());
    }

    #[test]
    fn a_damaged_file_is_told_of_until_somebody_has_seen_it() {
        let folder = Folder::new("told");
        let home = Home {
            folder: folder.0.clone(),
            may_change: true,
        };
        let file = folder.0.join("favorites.json");
        let read = || or_put_aside(&file, read_kept::<Vec<u8>>(&file));
        assert_eq!(read(), None);
        assert_eq!(home.damaged(), [""; 0]);

        // Nothing in it, as after losing power, then half of it.
        for (text, names) in [
            ("", &["favorites.damaged"][..]),
            ("[1,", &["favorites.damaged", "favorites.damaged-2"]),
        ] {
            fs::write(&file, text).unwrap();
            assert_eq!(read(), None);
            assert_eq!(folder.names(), names);
            assert_eq!(home.damaged(), ["favorites.json"]);
        }
        let last = fs::read_to_string(folder.0.join("favorites.damaged"));
        assert_eq!(last.unwrap(), "[1,");

        keep(&file, &[7]).unwrap();
        assert_eq!(read(), Some(vec![7]));
        home.seen().unwrap();
        home.seen().unwrap();
        assert_eq!(home.damaged(), [""; 0]);
        let all = ["favorites.damaged-2", "favorites.damaged-3"];
        assert_eq!(folder.names(), [&all[..], &["favorites.json"]].concat());

        put_aside(&file);
        forget_aside(&file);
        assert_eq!(folder.names(), [""; 0]);
    }
}
