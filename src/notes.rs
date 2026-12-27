//! What somebody wrote down about a preset, such as which pickup to use. The pedal has no room for
//! that, so it is kept here, and every phone has the same.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::device::Move;
use crate::xl::PRESETS;

/// The most characters a note can have. It has to fit above the snapshots on a phone.
const LONGEST: usize = 200;

/// A note for each slot that has one.
pub type ByPreset = BTreeMap<u8, String>;

/// A handle to the notes, which every phone shares.
#[derive(Clone)]
pub struct Notes {
    inner: Arc<Inner>,
    /// Always all of them as they are now, ready to send.
    pub news: watch::Receiver<Arc<str>>,
}

struct Inner {
    /// `None` keeps them only until the program ends.
    file: Option<PathBuf>,
    notes: Mutex<ByPreset>,
    send: watch::Sender<Arc<str>>,
}

impl Notes {
    /// Read them from a file, if it is there. `None` keeps none.
    pub fn load(file: Option<PathBuf>) -> Result<Self, String> {
        let notes = match &file {
            Some(file) => read_kept(file)?.unwrap_or_default(),
            None => ByPreset::new(),
        };
        let (send, news) = watch::channel(message(&notes));
        Ok(Self {
            inner: Arc::new(Inner {
                file,
                notes: Mutex::new(notes),
                send,
            }),
            news,
        })
    }

    /// Write something down about a preset slot, or nothing any more.
    pub fn set(&self, index: u8, note: &str) -> Result<(), String> {
        if usize::from(index) >= PRESETS {
            return Err("There is no such preset.".into());
        }
        let note = note.trim();
        if note.chars().count() > LONGEST {
            return Err(format!("A note has at most {LONGEST} characters."));
        }
        self.change(|wanted| {
            if note.is_empty() {
                wanted.remove(&index);
            } else {
                wanted.insert(index, note.into());
            }
        })?;
        Ok(())
    }

    /// Take these for the slots that have none. Says whether there was one.
    pub fn add(&self, more: ByPreset) -> Result<bool, String> {
        self.change(|wanted| {
            for (index, note) in more {
                if usize::from(index) < PRESETS && note.chars().count() <= LONGEST {
                    wanted.entry(index).or_insert(note);
                }
            }
        })
    }

    /// A preset was moved, so its note goes along, and so do those of the ones that made room.
    pub fn follow(&self, going: Move) -> Result<(), String> {
        self.change(|wanted| {
            let now = std::mem::take(wanted).into_iter().map(|(index, note)| {
                let slot = going.now_in(index.into());
                (u8::try_from(slot).unwrap_or(index), note)
            });
            *wanted = now.collect();
        })?;
        Ok(())
    }

    /// Change them, and tell every phone. Says whether that made a difference.
    fn change(&self, change: impl FnOnce(&mut ByPreset)) -> Result<bool, String> {
        let mut current = self.inner.notes.lock().expect("nothing panics with it");
        let mut wanted = current.clone();
        change(&mut wanted);
        if *current == wanted {
            return Ok(false);
        }
        if let Some(file) = &self.inner.file {
            keep(file, &wanted).map_err(|e| format!("The note could not be stored: {e}"))?;
        }
        self.inner.send.send_replace(message(&wanted));
        *current = wanted;
        Ok(true)
    }
}

/// Read what was kept in a file. `None` if there is no such file yet.
pub fn read_kept<T: serde::de::DeserializeOwned>(file: &Path) -> Result<Option<T>, String> {
    let read = match std::fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => Err(error.to_string()),
    };
    read.map(Some)
        .map_err(|error| format!("{}: {error}", file.display()))
}

/// Keep something in a file. It is swapped in whole, so that losing power cannot leave half of it.
pub fn keep(file: &Path, what: &impl serde::Serialize) -> std::io::Result<()> {
    let new = file.with_extension("new");
    let text = serde_json::to_string(what)?;
    std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, file))
}

/// What the phones are sent.
fn message(notes: &ByPreset) -> Arc<str> {
    serde_json::json!({ "type": "notes", "notes": notes })
        .to_string()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_kept_and_go_along_with_their_presets() {
        let file = std::env::temp_dir().join(format!("firewalker-notes-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let notes = Notes::load(Some(file.clone())).unwrap();
        notes.set(1, " Neck pickup ").unwrap();
        notes.set(3, "Drop D").unwrap();
        notes.set(4, "Gone").unwrap();
        notes.set(4, "  ").unwrap();
        let going = Move {
            from: 1,
            to: 3,
            swap: false,
        };
        notes.follow(going).unwrap();
        let again = Notes::load(Some(file.clone())).unwrap();
        let kept = r#"{"2":"Drop D","3":"Neck pickup"}"#;
        assert!(again.news.borrow().contains(kept));
        assert_eq!(*again.news.borrow(), *notes.news.borrow());

        // From elsewhere, only for those without one.
        let more = [(2, "Other"), (7, "New"), (200, "Nowhere")];
        let more: ByPreset = more.map(|(i, note)| (i, note.to_string())).into();
        assert!(again.add(more.clone()).unwrap());
        assert!(!again.add(more).unwrap());
        assert!(
            again
                .news
                .borrow()
                .contains(r#""2":"Drop D","3":"Neck pickup","7":"New"}"#)
        );

        std::fs::write(&file, "nonsense").unwrap();
        assert!(
            Notes::load(Some(file.clone())).is_err(),
            "not something to write over"
        );
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn what_cannot_be_noted_is_explained() {
        let notes = Notes::load(None).unwrap();
        assert!(notes.set(128, "a").unwrap_err().contains("no such preset"));
        assert!(notes.set(0, &"é".repeat(200)).is_ok());
        assert!(notes.set(0, &"é".repeat(201)).unwrap_err().contains("200"));
        let nowhere = std::env::temp_dir().join("firewalker-no-such-folder/notes.json");
        let error = Notes::load(Some(nowhere)).unwrap().set(0, "a").unwrap_err();
        assert!(error.contains("could not be stored"), "{error}");
    }
}
