//! What somebody wrote down about a preset, such as which pickup to use. The pedal has no room for
//! that, so it is kept here, and every phone has the same.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::device::Move;
use crate::keeping::{keep, or_put_aside, read_kept};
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
    pub fn load(file: Option<PathBuf>) -> Self {
        let read = file
            .as_ref()
            .and_then(|file| or_put_aside(file, read_kept(file)));
        let notes: ByPreset = read.unwrap_or_default();
        let (send, news) = watch::channel(message(&notes));
        Self {
            inner: Arc::new(Inner {
                file,
                notes: Mutex::new(notes),
                send,
            }),
            news,
        }
    }

    /// Write something down about a preset slot, or nothing any more.
    pub fn set(&self, index: u8, note: &str) -> Result<(), String> {
        self.replace(index, note, None)
    }

    /// The same, but only if the slot still has the note that it `was`. Two people can write at the same time.
    pub fn replace(&self, index: u8, note: &str, was: Option<&str>) -> Result<(), String> {
        if usize::from(index) >= PRESETS {
            return Err("There is no such preset.".into());
        }
        let note = note.trim();
        if note.chars().count() > LONGEST {
            return Err(format!("A note has at most {LONGEST} characters."));
        }
        let mut is_replaced = true;
        self.change(|wanted| {
            let now = wanted.get(&index).map_or("", String::as_str);
            is_replaced = now == note || was.is_none_or(|was| was == now);
            if !is_replaced {
                return;
            }
            if note.is_empty() {
                wanted.remove(&index);
            } else {
                wanted.insert(index, note.into());
            }
        })?;
        if is_replaced {
            Ok(())
        } else {
            Err("Somebody else just changed this note, so yours was not kept. Tap Keep to see theirs.".into())
        }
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
        let notes = Notes::load(Some(file.clone()));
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
        let again = Notes::load(Some(file.clone()));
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
        let anew = Notes::load(Some(file.clone()));
        assert!(anew.news.borrow().contains(r#""notes":{}"#));
        let aside = file.with_extension("damaged");
        std::fs::remove_file(&aside).unwrap();
        anew.set(1, "Anew").unwrap();
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_note_that_somebody_just_changed_is_not_replaced() {
        let notes = Notes::load(None);
        notes.replace(0, "Capo 2", Some("")).unwrap();
        for was in ["", "Capo 3"] {
            let refused = notes.replace(0, "Drop D", Some(was)).unwrap_err();
            assert!(refused.contains("Somebody else"), "{refused}");
            assert!(notes.replace(0, "", Some(was)).is_err());
        }
        assert!(notes.news.borrow().contains(r#"{"0":"Capo 2"}"#));
        notes.replace(0, "Capo 2", Some("Capo 3")).unwrap(); // both wrote the same
        notes.replace(0, "Drop D", Some("Capo 2")).unwrap();
        notes.replace(0, "Drop C", None).unwrap();
        assert!(notes.news.borrow().contains(r#"{"0":"Drop C"}"#));
    }

    #[test]
    fn what_cannot_be_noted_is_explained() {
        let notes = Notes::load(None);
        assert!(notes.set(128, "a").unwrap_err().contains("no such preset"));
        assert!(notes.set(0, &"é".repeat(200)).is_ok());
        assert!(notes.set(0, &"é".repeat(201)).unwrap_err().contains("200"));
        let nowhere = std::env::temp_dir().join("firewalker-no-such-folder/notes.json");
        let error = Notes::load(Some(nowhere)).set(0, "a").unwrap_err();
        assert!(error.contains("could not be stored"), "{error}");
    }
}
