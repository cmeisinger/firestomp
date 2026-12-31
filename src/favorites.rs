//! The presets somebody starred. Kept here instead of on a phone, so that every
//! phone has the same ones.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::device::Move;
use crate::keeping::{keep, or_put_aside, read_kept};
use crate::kept_blocks::{BLOCKS, KeptBlocks};
use crate::notes::Notes;
use crate::setlists::{SETLISTS, Setlists};
use crate::xl::PRESETS;

/// The file with the notes.
pub const NOTES: &str = "notes.json";

/// A handle to the starred presets, which every phone shares.
#[derive(Clone)]
pub struct Favorites {
    inner: Arc<Inner>,
    /// Always the latest list, ready to send.
    pub news: watch::Receiver<Arc<str>>,
    /// What was written down about presets, which goes where they go too.
    pub notes: Notes,
    /// Amps and effects with their knobs, for any preset.
    pub blocks: KeptBlocks,
    /// Songs in the order they are played. Their presets can be moved too.
    pub setlists: Setlists,
}

struct Inner {
    /// `None` keeps them only until the program ends.
    file: Option<PathBuf>,
    starred: Mutex<BTreeSet<u8>>,
    send: watch::Sender<Arc<str>>,
}

impl Favorites {
    /// Read them from a file, if it is there, and the notes, blocks and set lists from those
    /// beside it. `None` keeps none.
    pub fn load(file: Option<PathBuf>) -> Self {
        let notes = Notes::load(file.as_ref().map(|file| file.with_file_name(NOTES)));
        let blocks = KeptBlocks::load(file.as_ref().map(|file| file.with_file_name(BLOCKS)));
        let setlists = Setlists::load(file.as_ref().map(|file| file.with_file_name(SETLISTS)));
        let read = file
            .as_ref()
            .and_then(|file| or_put_aside(file, read_kept(file)));
        let starred: BTreeSet<u8> = read.unwrap_or_default();
        let (send, news) = watch::channel(message(&starred));
        Self {
            inner: Arc::new(Inner {
                file,
                starred: Mutex::new(starred),
                send,
            }),
            news,
            notes,
            blocks,
            setlists,
        }
    }

    /// Star a preset slot, or take its star away.
    pub fn set(&self, index: u8, starred: bool) -> Result<(), String> {
        if usize::from(index) >= PRESETS {
            return Err("There is no such preset.".into());
        }
        self.change(|wanted| {
            if starred {
                wanted.insert(index)
            } else {
                wanted.remove(&index)
            }
        })?;
        Ok(())
    }

    /// Star these too. Says whether any of them was not starred before.
    pub fn add(&self, more: &BTreeSet<u8>) -> Result<bool, String> {
        let real = more.iter().filter(|&&index| usize::from(index) < PRESETS);
        let real: Vec<u8> = real.copied().collect();
        self.change(|wanted| {
            let before = wanted.len();
            wanted.extend(real);
            wanted.len() > before
        })
    }

    /// A preset was moved, so its star, note and songs go along, and so do those of the ones that made room.
    pub fn follow(&self, going: Move) -> Result<(), String> {
        self.notes.follow(going)?;
        self.setlists.follow(going)?;
        self.change(|wanted| {
            let now = wanted.iter().map(|&index| {
                let slot = going.now_in(index.into());
                u8::try_from(slot).unwrap_or(index)
            });
            let now = now.collect();
            let is_other = *wanted != now;
            *wanted = now;
            is_other
        })?;
        Ok(())
    }

    /// Change the list, and tell every phone. Nothing is stored if `change` says
    /// that it did nothing, and that is passed on.
    fn change(&self, change: impl FnOnce(&mut BTreeSet<u8>) -> bool) -> Result<bool, String> {
        let mut current = self.inner.starred.lock().expect("nothing panics with it");
        let mut wanted = current.clone();
        if !change(&mut wanted) {
            return Ok(false);
        }
        if let Some(file) = &self.inner.file {
            keep(file, &wanted).map_err(|e| format!("The favorite could not be stored: {e}"))?;
        }
        self.inner.send.send_replace(message(&wanted));
        *current = wanted;
        Ok(true)
    }
}

/// What the phones are sent.
fn message(starred: &BTreeSet<u8>) -> Arc<str> {
    serde_json::json!({ "type": "favorites", "presets": starred })
        .to_string()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_starred_or_kept_is_explained() {
        let favorites = Favorites::load(None);
        let none = favorites.set(128, true).unwrap_err();
        assert!(none.contains("no such preset"), "{none}");
        let nowhere = std::env::temp_dir().join("firewalker-no-such-folder/favorites.json");
        let favorites = Favorites::load(Some(nowhere));
        let error = favorites.set(0, true).unwrap_err();
        assert!(error.contains("could not be stored"), "{error}");
    }

    #[test]
    fn stars_go_along_with_their_presets() {
        let favorites = Favorites::load(None);
        favorites.add(&[1, 3, 9].into()).unwrap();
        let going = |from, to, swap| Move { from, to, swap };
        favorites.follow(going(1, 4, false)).unwrap();
        assert!(favorites.news.borrow().contains("[2,4,9]"));
        favorites.follow(going(9, 0, true)).unwrap();
        assert!(favorites.news.borrow().contains("[0,2,4]"));
        favorites.follow(going(20, 30, false)).unwrap();
        assert!(favorites.news.borrow().contains("[0,2,4]"));
    }

    #[test]
    fn stars_are_still_there_after_a_restart() {
        let file = std::env::temp_dir().join(format!("firewalker-stars-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let favorites = Favorites::load(Some(file.clone()));
        for (index, starred) in [(9, true), (3, true), (9, false), (127, true)] {
            favorites.set(index, starred).unwrap();
        }
        assert!(favorites.set(128, true).is_err());
        let again = Favorites::load(Some(file.clone()));
        assert_eq!(*again.news.borrow(), *favorites.news.borrow());
        assert!(again.news.borrow().contains("[3,127]"));

        // More of them, of which one is new and one is no preset at all.
        assert!(again.add(&[3, 4, 200].into()).unwrap());
        assert!(!again.add(&[3, 4].into()).unwrap());
        let again = Favorites::load(Some(file.clone()));
        assert!(again.news.borrow().contains("[3,4,127]"));

        // Not something to write over, and not worth stopping for.
        std::fs::write(&file, "nonsense").unwrap();
        let anew = Favorites::load(Some(file.clone()));
        assert!(anew.news.borrow().contains("[]"));
        anew.set(5, true).unwrap();
        let again = Favorites::load(Some(file.clone()));
        assert!(again.news.borrow().contains("[5]"));
        let aside = file.with_extension("damaged");
        assert_eq!(std::fs::read_to_string(&aside).unwrap(), "nonsense");
        std::fs::remove_file(&aside).unwrap();
        std::fs::remove_file(&file).unwrap();
    }
}
