//! Set lists: songs in the order they are played, each with its preset. The pedal knows nothing of them. They are kept
//! here instead of on a phone, so that every phone has the same ones.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::device::Move;
use crate::keeping::{keep, or_put_aside, read_kept};
use crate::xl::PRESETS;

/// The file with them.
pub const SETLISTS: &str = "setlists.json";
/// The most characters a name can have.
const LONGEST: usize = 40;
/// How many there can be, and how many songs in each. Every phone is sent all of them.
const MOST: usize = 50;
const MOST_SONGS: usize = 100;
/// The largest whole number that a phone can take exactly.
const LARGEST_ID: u64 = (1 << 53) - 1;

const GONE: &str = "That set list is no longer there.";
const SONG_GONE: &str = "That song is no longer in the set list.";

/// A song, and the slot of the preset it is played with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: u64,
    /// Empty if it is just called what the preset is called.
    #[serde(default)]
    pub name: String,
    pub preset: u8,
}

/// Songs in the order they are played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setlist {
    pub id: u64,
    pub name: String,
    pub songs: Vec<Song>,
}

/// What a phone can ask for.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Wish {
    AddSetlist {
        name: String,
    },
    RenameSetlist {
        id: u64,
        name: String,
    },
    DeleteSetlist {
        id: u64,
    },
    /// It goes to the end.
    AddSong {
        setlist: u64,
        name: String,
        preset: u8,
    },
    ChangeSong {
        setlist: u64,
        song: u64,
        name: String,
        preset: u8,
    },
    /// `to` is its place afterwards, from 0 on.
    MoveSong {
        setlist: u64,
        song: u64,
        to: usize,
    },
    RemoveSong {
        setlist: u64,
        song: u64,
    },
}

/// A handle to the set lists, which every phone shares.
#[derive(Clone)]
pub struct Setlists {
    inner: Arc<Inner>,
    /// Always all of them as they are now, ready to send.
    pub news: watch::Receiver<Arc<str>>,
}

struct Inner {
    /// `None` keeps them only until the program ends.
    file: Option<PathBuf>,
    lists: Mutex<Vec<Setlist>>,
    send: watch::Sender<Arc<str>>,
}

impl Setlists {
    /// Read them from a file, if it is there. `None` keeps none.
    pub fn load(file: Option<PathBuf>) -> Self {
        let read = file
            .as_ref()
            .and_then(|file| or_put_aside(file, read_sound(file)));
        let lists: Vec<Setlist> = read.unwrap_or_default();
        let (send, news) = watch::channel(message(&lists));
        Self {
            inner: Arc::new(Inner {
                file,
                lists: Mutex::new(lists),
                send,
            }),
            news,
        }
    }

    /// Do what a phone asks for.
    pub fn follow_wish(&self, wish: Wish) -> Result<(), String> {
        self.change(|lists| match wish {
            Wish::AddSetlist { name } => add_list(lists, &name),
            Wish::RenameSetlist { id, name } => {
                let name = own_name(lists, &name, Some(id))?;
                find(lists, id)?.name = name;
                Ok(())
            }
            Wish::DeleteSetlist { id } => {
                lists.retain(|list| list.id != id);
                Ok(())
            }
            Wish::AddSong {
                setlist,
                name,
                preset,
            } => add_song(&mut find(lists, setlist)?.songs, &name, preset),
            Wish::ChangeSong {
                setlist,
                song,
                name,
                preset,
            } => {
                let (name, preset) = (song_name(&name)?, real(preset)?);
                let songs = &mut find(lists, setlist)?.songs;
                let song = songs.iter_mut().find(|s| s.id == song).ok_or(SONG_GONE)?;
                (song.name, song.preset) = (name, preset);
                Ok(())
            }
            Wish::MoveSong { setlist, song, to } => {
                let songs = &mut find(lists, setlist)?.songs;
                let from = songs.iter().position(|s| s.id == song).ok_or(SONG_GONE)?;
                let song = songs.remove(from);
                songs.insert(to.min(songs.len()), song);
                Ok(())
            }
            Wish::RemoveSong { setlist, song } => {
                find(lists, setlist)?.songs.retain(|s| s.id != song);
                Ok(())
            }
        })?;
        Ok(())
    }

    /// Take these too, but for those that are here already. One with the name of another gets a number.
    /// Says whether there was one to take.
    pub fn add(&self, more: Vec<Setlist>) -> Result<bool, String> {
        self.change(|lists| {
            for mut list in more {
                let is_new = lists.iter().all(|l| l.id != list.id);
                if is_new && lists.len() < MOST && makes_sense(&list) {
                    list.name = free_name(lists, &list.name);
                    lists.push(list);
                }
            }
            Ok(())
        })
    }

    /// A preset was moved, so its songs go along, and so do those of the ones that made room.
    pub fn follow(&self, going: Move) -> Result<(), String> {
        self.change(|lists| {
            for song in lists.iter_mut().flat_map(|list| &mut list.songs) {
                let slot = going.now_in(song.preset.into());
                song.preset = u8::try_from(slot).unwrap_or(song.preset);
            }
            Ok(())
        })?;
        Ok(())
    }

    /// Change them, and tell every phone. Says whether that made a difference.
    fn change(
        &self,
        change: impl FnOnce(&mut Vec<Setlist>) -> Result<(), String>,
    ) -> Result<bool, String> {
        let mut current = self.inner.lists.lock().expect("nothing panics with it");
        let mut wanted = current.clone();
        change(&mut wanted)?;
        if *current == wanted {
            return Ok(false);
        }
        if let Some(file) = &self.inner.file {
            keep(file, &wanted).map_err(|e| format!("The set lists could not be stored: {e}"))?;
        }
        self.inner.send.send_replace(message(&wanted));
        *current = wanted;
        Ok(true)
    }
}

/// What is in this file, unless something in it is out of bounds.
fn read_sound(file: &Path) -> Result<Option<Vec<Setlist>>, String> {
    let lists: Option<Vec<Setlist>> = read_kept(file)?;
    if lists.iter().flatten().all(makes_sense) {
        Ok(lists)
    } else {
        Err(format!("{}: something in it cannot be", file.display()))
    }
}

fn find(lists: &mut [Setlist], id: u64) -> Result<&mut Setlist, String> {
    let found = lists.iter_mut().find(|list| list.id == id);
    found.ok_or_else(|| GONE.into())
}

fn add_list(lists: &mut Vec<Setlist>, name: &str) -> Result<(), String> {
    if lists.len() >= MOST {
        return Err(format!(
            "There is room for {MOST} set lists, and all of it is used. Delete one first."
        ));
    }
    let name = own_name(lists, name, None)?;
    let id = new_id(lists.iter().map(|list| list.id));
    lists.push(Setlist {
        id,
        name,
        songs: vec![],
    });
    Ok(())
}

fn add_song(songs: &mut Vec<Song>, name: &str, preset: u8) -> Result<(), String> {
    if songs.len() >= MOST_SONGS {
        return Err(format!("A set list has at most {MOST_SONGS} songs."));
    }
    songs.push(Song {
        id: new_id(songs.iter().map(|song| song.id)),
        name: song_name(name)?,
        preset: real(preset)?,
    });
    Ok(())
}

/// A number that none of these has, nor one that was deleted: a phone can still remember that. So it is the time,
/// in milliseconds, or more. A list from S3 can have the last number there is. Then it is the first free one.
fn new_id(taken: impl Iterator<Item = u64>) -> u64 {
    let taken: Vec<_> = taken.collect();
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |time| u64::try_from(time.as_millis()).unwrap_or(0));
    let next = taken.iter().map(|id| id + 1).fold(now, u64::max);
    if next < LARGEST_ID {
        return next;
    }
    let mut free = (now..LARGEST_ID).filter(|id| !taken.contains(id));
    free.next().unwrap_or(now)
}

/// The name for a set list. Each is there only once, as that is how people tell them apart.
fn own_name(lists: &[Setlist], name: &str, but: Option<u64>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > LONGEST {
        return Err(format!("A name has 1 to {LONGEST} characters."));
    }
    if lists.iter().any(|l| l.name == name && Some(l.id) != but) {
        return Err(format!(
            "There is already a set list called {name}. Choose another name."
        ));
    }
    Ok(name.into())
}

/// This name, or one like it if that is taken.
fn free_name(lists: &[Setlist], name: &str) -> String {
    let numbered = |number| {
        let end = format!(" ({number})");
        let start: String = name.chars().take(LONGEST - end.len()).collect();
        start + &end
    };
    let is_free = |name: &String| lists.iter().all(|list| list.name != *name);
    let mut names = std::iter::once(name.to_string()).chain((2..).map(numbered));
    names.find(is_free).expect("there is always another number")
}

fn song_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.chars().count() > LONGEST {
        return Err(format!("A song's name has at most {LONGEST} characters."));
    }
    Ok(name.into())
}

fn real(preset: u8) -> Result<u8, String> {
    if usize::from(preset) < PRESETS {
        Ok(preset)
    } else {
        Err("There is no such preset.".into())
    }
}

/// Whether nothing in it is out of bounds. It may come from a file that somebody changed.
fn makes_sense(list: &Setlist) -> bool {
    let mut ids: Vec<_> = list.songs.iter().map(|song| song.id).collect();
    ids.sort_unstable();
    ids.dedup();
    own_name(&[], &list.name, None).is_ok()
        && list.id < LARGEST_ID
        && list.songs.len() <= MOST_SONGS
        && ids.len() == list.songs.len()
        && ids.last().is_none_or(|id| *id < LARGEST_ID)
        && list
            .songs
            .iter()
            .all(|song| song_name(&song.name).is_ok() && real(song.preset).is_ok())
}

/// What the phones are sent.
fn message(lists: &[Setlist]) -> Arc<str> {
    serde_json::json!({ "type": "setlists", "setlists": lists })
        .to_string()
        .into()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn wish(lists: &Setlists, wish: serde_json::Value) -> Result<(), String> {
        lists.follow_wish(serde_json::from_value(wish).unwrap())
    }

    fn now(lists: &Setlists) -> Vec<Setlist> {
        lists.inner.lists.lock().unwrap().clone()
    }

    /// The presets of the songs in the first list.
    fn order(lists: &Setlists) -> Vec<u8> {
        now(lists)[0].songs.iter().map(|song| song.preset).collect()
    }

    fn list(id: u64, name: &str, preset: u8) -> Setlist {
        let song = Song {
            id: 1,
            name: String::new(),
            preset,
        };
        Setlist {
            id,
            name: name.into(),
            songs: vec![song],
        }
    }

    /// One list with the presets 1, 2 and 3.
    fn three(file: Option<PathBuf>) -> (Setlists, u64) {
        let lists = Setlists::load(file);
        wish(&lists, json!({"type": "add_setlist", "name": " Friday "})).unwrap();
        let id = now(&lists)[0].id;
        for preset in 1..=3 {
            let song = json!({"type": "add_song", "setlist": id, "name": "", "preset": preset});
            wish(&lists, song).unwrap();
        }
        (lists, id)
    }

    #[test]
    fn songs_are_put_in_order_and_kept() {
        let file = std::env::temp_dir().join(format!("firewalker-sets-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let (lists, id) = three(Some(file.clone()));
        let [a, b, c] = [0, 1, 2].map(|i| now(&lists)[0].songs[i].id);
        assert!(a < b && b < c);
        let to = |song: u64, to: usize| {
            let going = json!({"type": "move_song", "setlist": id, "song": song, "to": to});
            wish(&lists, going).unwrap();
            order(&lists)
        };
        assert_eq!(to(a, 2), [2, 3, 1]);
        assert_eq!(to(a, 0), [1, 2, 3]);
        assert_eq!(to(b, 99), [1, 3, 2]);
        wish(
            &lists,
            json!({
                "type": "change_song", "setlist": id, "song": c, "name": " Encore ", "preset": 9
            }),
        )
        .unwrap();
        wish(
            &lists,
            json!({"type": "remove_song", "setlist": id, "song": a}),
        )
        .unwrap();
        let again = Setlists::load(Some(file.clone()));
        assert_eq!(now(&again), now(&lists));
        assert_eq!(order(&again), [9, 2]);
        assert_eq!(now(&again)[0].name, "Friday");
        assert_eq!(now(&again)[0].songs[0].name, "Encore");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_list_with_the_last_number_does_not_cost_the_others() {
        let name = format!("firewalker-last-{}", std::process::id());
        let file = std::env::temp_dir().join(name);
        let mut last = list(LARGEST_ID - 1, "Last", 1);
        last.songs[0].id = LARGEST_ID - 1;
        std::fs::write(&file, serde_json::to_vec(&[last]).unwrap()).unwrap();
        let lists = Setlists::load(Some(file.clone()));
        let song = json!({"type": "add_song", "setlist": LARGEST_ID - 1, "name": "", "preset": 2});
        wish(&lists, song).unwrap();
        for name in ["Friday", "Saturday"] {
            wish(&lists, json!({"type": "add_setlist", "name": name})).unwrap();
        }
        let again = Setlists::load(Some(file.clone()));
        assert_eq!(now(&again).len(), 3);
        assert_eq!(now(&again), now(&lists));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_file_with_nonsense_is_put_aside() {
        let folder =
            std::env::temp_dir().join(format!("firewalker-odd-sets-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(SETLISTS);
        for odd in [list(1, "Friday", 250), list(u64::MAX, "Friday", 1)] {
            keep(&file, &[odd]).unwrap();
            let lists = Setlists::load(Some(file.clone()));
            assert_eq!(now(&lists), []);
            assert!(!file.exists(), "it is still there under another name");
            wish(&lists, json!({"type": "add_setlist", "name": "New"})).unwrap();
        }
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn songs_go_along_with_their_presets() {
        let (lists, _) = three(None);
        let going = |from, to, swap| Move { from, to, swap };
        lists.follow(going(1, 3, false)).unwrap();
        assert_eq!(order(&lists), [3, 1, 2]);
        lists.follow(going(3, 7, true)).unwrap();
        assert_eq!(order(&lists), [7, 1, 2]);
    }

    #[test]
    fn what_cannot_be_done_is_explained() {
        let (lists, id) = three(None);
        let song = now(&lists)[0].songs[0].id;
        let long = "x".repeat(41);
        for (bad, why) in [
            (json!({"type": "add_setlist", "name": "Friday"}), "already"),
            (json!({"type": "add_setlist", "name": " "}), "1 to 40"),
            (
                json!({"type": "rename_setlist", "id": 5, "name": "New"}),
                "no longer",
            ),
            (
                json!({"type": "rename_setlist", "id": id, "name": long}),
                "1 to 40",
            ),
            (
                json!({"type": "add_song", "setlist": 5, "name": "", "preset": 0}),
                "no longer",
            ),
            (
                json!({"type": "add_song", "setlist": id, "name": "", "preset": 128}),
                "no such",
            ),
            (
                json!({"type": "add_song", "setlist": id, "name": long, "preset": 0}),
                "at most 40",
            ),
            (
                json!({"type": "move_song", "setlist": id, "song": 5, "to": 0}),
                "no longer",
            ),
            (
                json!({"type": "change_song", "setlist": id, "song": song, "name": "", "preset": 200}),
                "no such",
            ),
        ] {
            let error = wish(&lists, bad.clone()).unwrap_err();
            assert!(error.contains(why), "{bad}: {error}");
        }
        assert_eq!(order(&lists), [1, 2, 3]);
        for _ in 3..MOST_SONGS {
            wish(
                &lists,
                json!({"type": "add_song", "setlist": id, "name": "", "preset": 0}),
            )
            .unwrap();
        }
        let full = json!({"type": "add_song", "setlist": id, "name": "", "preset": 0});
        assert!(wish(&lists, full).unwrap_err().contains("at most 100"));
        lists
            .add((0..60).map(|i| list(i, &i.to_string(), 0)).collect())
            .unwrap();
        assert_eq!(now(&lists).len(), MOST);
        let full = json!({"type": "add_setlist", "name": "One more"});
        assert!(wish(&lists, full).unwrap_err().contains("room for 50"));
    }

    #[test]
    fn what_comes_back_replaces_nothing() {
        let (lists, id) = three(None);
        assert!(!lists.add(vec![list(id, "Other", 9)]).unwrap());
        assert!(lists.add(vec![list(7, "Friday", 9)]).unwrap());
        let names: Vec<_> = now(&lists).into_iter().map(|list| list.name).collect();
        assert_eq!(names, ["Friday", "Friday (2)"]);

        let mut twice = list(8, "Twice", 0);
        twice.songs.push(twice.songs[0].clone());
        let bad = [
            twice,
            list(9, "", 0),
            list(9, "No such preset", 128),
            list(u64::MAX, "Too large", 0),
        ];
        assert!(!lists.add(bad.into()).unwrap());
        wish(&lists, json!({"type": "delete_setlist", "id": id})).unwrap();
        assert_eq!(now(&lists), [list(7, "Friday (2)", 9)]);
    }
}
