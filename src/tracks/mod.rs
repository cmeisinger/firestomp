//! Backing tracks: songs that the server keeps, and plays through the pedal while somebody plays along.
//!
//! The server does the playing, so it goes on when a phone is locked, or shows something else.

mod deck;
mod shelf;
pub mod sound;
mod speaker;
mod tempo;
mod uploads;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::watch;

use crate::calm::Calm;
use crate::card::Turn;
use crate::device::Move;

use deck::{Deck, Loaded};
pub(crate) use shelf::{FOLDER, Kept, LARGEST, LIST};
use shelf::{Piece, Shelf};
pub use shelf::{Track, Trainer};
use sound::Sound;
use speaker::{Nowhere, Speaker, ThePedal};
pub use uploads::router;

/// How long a paused song stays in memory.
const FORGET: Duration = Duration::from_mins(5);
/// How long to wait before the volume or the tempo is written down, as it may change again.
const SETTLED: Duration = Duration::from_secs(1);
/// After how many pieces of sound the phones hear where the song is. They count on by themselves meanwhile, so
/// they also hear when it gets faster.
const OFTEN: usize = 50;
/// How often to look whether the tuner is closed, before giving up. It needs a moment for that.
const TRIES: usize = 60;
/// How long to wait for the end of the sound when the program stops, in steps of 20 ms.
const STOPPING: usize = 75;

const LOOK_ONLY: &str = "This server was started to look at the pedal, so it does not play.";
const TUNER_OPEN: &str = "The tuner is open, so the track cannot play. Close the tuner first.";
const RECORDING: &str =
    "An idea is being recorded, so nothing else can play. Stop the recording first.";

/// What a phone asks for.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Order {
    /// Go on where it was, or begin if another one was on.
    PlayTrack {
        id: String,
    },
    PauseTrack,
    /// Go to this second of the song that is on.
    SeekTrack {
        id: String,
        at: f64,
    },
    SetTrackVolume {
        id: String,
        volume: u8,
    },
    /// How fast it plays, in percent.
    SetTrackTempo {
        id: String,
        tempo: u8,
    },
    /// Repeat from one second to another, or no longer.
    LoopTrack {
        id: String,
        part: Option<[f64; 2]>,
    },
    /// Have the loop get faster each time around, or no longer.
    TrainTrack {
        id: String,
        trainer: Option<Trainer>,
    },
    /// The slot of the preset to play it with. The phones load that, as they ask about unsaved changes first.
    SetTrackPreset {
        id: String,
        preset: Option<u8>,
    },
    SetTrackStereo {
        stereo: bool,
    },
    RenameTrack {
        id: String,
        name: String,
    },
    DeleteTrack {
        id: String,
    },
}

type Open = dyn Fn() -> Result<Box<dyn Speaker>, &'static str> + Send + Sync;

/// A handle to the songs, and to whatever plays them.
#[derive(Clone)]
pub struct Tracks {
    inner: Arc<Inner>,
    /// The list, ready to send.
    pub(crate) list: watch::Receiver<Arc<str>>,
    /// What plays, and where it is.
    pub(crate) player: watch::Receiver<Arc<str>>,
}

struct Inner {
    /// Only for a moment each, and never while the other one is held: writing to a card can take long,
    /// and the sound must not wait for that.
    shelf: Mutex<Shelf>,
    deck: Mutex<Deck>,
    wake: Condvar,
    open: Box<Open>,
    turn: Turn,
    may_play: bool,
    reader: Option<PathBuf>,
    /// Whether a volume or a tempo has to be written down soon.
    is_unsaved: Mutex<bool>,
    /// Held while there is a thread that plays.
    at_work: Mutex<()>,
    tell_list: watch::Sender<Arc<str>>,
    tell_player: watch::Sender<Arc<str>>,
    /// Reading songs takes all of a processor, so one at a time.
    checking: tokio::sync::Semaphore,
    /// So that the program does not wait for a song that is being checked when it stops.
    is_stopping: AtomicBool,
    /// Whether to delete everything at the end.
    is_pretend: bool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tracks {
    /// Plays through the pedal that is plugged in, when it is its `turn`. The songs are kept in this folder.
    /// `reader` is this program, which is started once more for each song. See `sound::READ`.
    /// While one plays, it asks for `calm`.
    pub fn of_the_pedal(
        home: PathBuf,
        turn: Turn,
        may_play: bool,
        reader: Option<PathBuf>,
        calm: Calm,
    ) -> Self {
        let open = move || ThePedal::open(&calm);
        Self::new(home, turn, may_play, reader, false, open)
    }

    /// Plays to nobody, and keeps the songs only until the program ends.
    pub fn pretend(turn: Turn, may_play: bool, reader: Option<PathBuf>) -> Result<Self, String> {
        let number = getrandom::u32().map_err(|e| e.to_string())?;
        let home = format!("firewalker-pretend-{}-{number:08x}", std::process::id());
        let home = std::env::temp_dir().join(home);
        let open = || Ok(Nowhere::open());
        Ok(Self::new(home, turn, may_play, reader, true, open))
    }

    fn new(
        home: PathBuf,
        turn: Turn,
        may_play: bool,
        reader: Option<PathBuf>,
        is_pretend: bool,
        open: impl Fn() -> Result<Box<dyn Speaker>, &'static str> + Send + Sync + 'static,
    ) -> Self {
        let shelf = Shelf::load(home);
        let mut deck = Deck::default();
        deck.stereo = shelf.kept.stereo;
        let (tell_list, list) = watch::channel("".into());
        let (tell_player, player) = watch::channel("".into());
        let inner = Arc::new(Inner {
            shelf: Mutex::new(shelf),
            deck: Mutex::new(deck),
            wake: Condvar::new(),
            open: Box::new(open),
            turn,
            may_play,
            reader,
            is_unsaved: Mutex::default(),
            at_work: Mutex::default(),
            tell_list,
            tell_player,
            checking: tokio::sync::Semaphore::new(1),
            is_stopping: AtomicBool::new(false),
            is_pretend,
        });
        inner.tell_list();
        inner.tell_player(&mut lock(&inner.deck));
        if may_play {
            let inner = inner.clone();
            thread::spawn(move || inner.work());
        }
        Self {
            inner,
            list,
            player,
        }
    }

    /// Whether some tracks are no longer in the list, as it was damaged.
    pub(crate) fn is_missing_some(&self) -> bool {
        lock(&self.inner.shelf).is_missing_some
    }

    /// Do what a phone asks for.
    pub fn follow(&self, order: Order) -> Result<(), String> {
        let inner = &self.inner;
        match order {
            Order::PlayTrack { id } => inner.play(&id),
            Order::PauseTrack => {
                self.pause();
                Ok(())
            }
            Order::SeekTrack { id, at } => {
                let mut deck = lock(&inner.deck);
                if deck.song().is_some_and(|song| song.id == id) {
                    deck.go_to(at);
                    inner.tell_player(&mut deck);
                }
                Ok(())
            }
            Order::SetTrackVolume { id, volume } => {
                inner.change(&id, |shelf| shelf.set_volume(&id, volume))?;
                Inner::store_soon(inner);
                Ok(())
            }
            Order::SetTrackTempo { id, tempo } => {
                inner.change(&id, |shelf| shelf.set_tempo(&id, tempo))?;
                Inner::store_soon(inner);
                // The phones count on at the new speed from where it is now.
                inner.tell_player(&mut lock(&inner.deck));
                Ok(())
            }
            Order::LoopTrack { id, part } => {
                inner.change(&id, |shelf| shelf.repeat(&id, part))?;
                let mut deck = lock(&inner.deck);
                if deck.song().is_some_and(|song| song.id == id) {
                    deck.go_round();
                    inner.tell_player(&mut deck);
                }
                Ok(())
            }
            Order::TrainTrack { id, trainer } => {
                inner.change(&id, |shelf| shelf.train(&id, trainer))?;
                inner.tell_player(&mut lock(&inner.deck));
                Ok(())
            }
            Order::RenameTrack { id, name } => inner.change(&id, |shelf| shelf.rename(&id, &name)),
            Order::SetTrackPreset { id, preset } => {
                inner.change(&id, |shelf| shelf.set_preset(&id, preset))
            }
            Order::SetTrackStereo { stereo } => {
                lock(&inner.shelf).set_stereo(stereo)?;
                lock(&inner.deck).stereo = stereo;
                inner.tell_list();
                Ok(())
            }
            Order::DeleteTrack { id } => inner.delete(&id),
        }
    }

    pub(crate) fn pause(&self) {
        let mut deck = lock(&self.inner.deck);
        deck.wants_to_play = false;
        self.inner.tell_player(&mut deck);
    }

    /// Play something that is in this file and not in the list, such as an idea. It can be paused like a track.
    pub(crate) fn play_other(&self, about: &Track, file: PathBuf) -> Result<(), String> {
        self.inner.start(about, file, true)
    }

    /// Play this no longer, as it was deleted.
    pub(crate) fn let_go(&self, id: &str) {
        self.inner.let_go(id);
    }

    /// A preset was moved, and its tracks go along.
    pub fn follow_move(&self, going: Move) -> Result<(), String> {
        if lock(&self.inner.shelf).follow_move(going)? {
            self.inner.tell_list();
        }
        Ok(())
    }

    /// The preset in this slot was deleted, so no track is for it any more.
    pub(crate) fn forget_preset(&self, gone: u8) -> Result<(), String> {
        if lock(&self.inner.shelf).forget_preset(gone)? {
            self.inner.tell_list();
        }
        Ok(())
    }

    /// Which of these are not here, and whether some would not fit.
    pub(crate) fn missing(&self, others: Vec<Track>) -> (Vec<Track>, bool) {
        lock(&self.inner.shelf).missing(others)
    }

    /// Take in these, of which the files are in their places by now. Says how many are new.
    pub(crate) fn add(&self, tracks: Vec<Track>) -> Result<usize, String> {
        let added = lock(&self.inner.shelf).add(tracks)?;
        self.inner.tell_list();
        Ok(added)
    }

    /// Stop playing, and write down what is not written yet.
    pub fn stop(&self) {
        self.inner.is_stopping.store(true, Ordering::Relaxed);
        lock(&self.inner.deck).is_stopping = true;
        self.inner.wake.notify_all();
        for _ in 0..STOPPING {
            if self.inner.at_work.try_lock().is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        self.inner.store();
        if self.inner.is_pretend {
            let _ = std::fs::remove_dir_all(lock(&self.inner.shelf).home());
        }
    }
}

impl Inner {
    fn tell_list(&self) {
        // Nobody else may change it before this is sent, or an older list could be the last one sent.
        let shelf = lock(&self.shelf);
        let kept = &shelf.kept;
        let list = serde_json::json!({
            "type": "tracks", "tracks": kept.tracks, "stereo": kept.stereo, "may_play": self.may_play
        });
        self.tell_list.send_replace(list.to_string().into());
    }

    fn tell_player(&self, deck: &mut Deck) {
        let at = deck.place();
        // One that was deleted has no ID any more.
        let song = deck.song().filter(|song| !song.id.is_empty());
        let (id, tempo) = song
            .map(|song| (song.id.clone(), (song.pace() * 100.0).round()))
            .unzip();
        let player = serde_json::json!({
            "type": "player",
            "id": id,
            "playing": deck.wants_to_play,
            "at": if id.is_some() { at } else { 0.0 },
            "tempo": tempo,
            "problem": deck.problem,
        });
        self.tell_player.send_replace(player.to_string().into());
    }

    /// Change something about a song, also while it plays.
    fn change(
        &self,
        id: &str,
        change: impl FnOnce(&mut Shelf) -> Result<(), String>,
    ) -> Result<(), String> {
        let track = {
            let mut shelf = lock(&self.shelf);
            change(&mut shelf)?;
            shelf.find(id)?.clone()
        };
        if let Some(song) = lock(&self.deck).song().filter(|song| song.id == id) {
            song.follow(&track);
        }
        self.tell_list();
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<(), String> {
        let (deleted, is_gone) = {
            let mut shelf = lock(&self.shelf);
            (shelf.delete(id), shelf.find(id).is_err())
        };
        // Its file can be gone although the list could not be stored.
        if is_gone {
            self.let_go(id);
            self.tell_list();
        }
        deleted
    }

    fn let_go(&self, id: &str) {
        let mut deck = lock(&self.deck);
        if let Some(song) = deck.song().filter(|song| song.id == id) {
            // What is in memory fades away, and then there is nothing.
            song.id.clear();
            deck.wants_to_play = false;
        }
        self.tell_player(&mut deck);
    }

    fn play(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let (track, file) = {
            let shelf = lock(&self.shelf);
            (shelf.find(id)?.clone(), shelf.file(id))
        };
        self.start(&track, file, false)
    }

    /// Play what is in this file. `is_as_recorded` keeps left and right apart, whatever was chosen for tracks.
    fn start(
        self: &Arc<Self>,
        track: &Track,
        file: PathBuf,
        is_as_recorded: bool,
    ) -> Result<(), String> {
        if !self.may_play {
            return Err(LOOK_ONLY.into());
        }
        let id = &track.id;
        let mut deck = lock(&self.deck);
        // Only now, as a recording that begins says so first, and then pauses what is on the deck.
        if self.turn.is_recording() {
            return Err(RECORDING.into());
        }
        deck.problem = None;
        deck.wants_to_play = true;
        let sound = Arc::new(Sound::default());
        let is_on = match deck.song() {
            Some(song) if song.id == *id => {
                let is_here = song.sound.is_some();
                if !is_here {
                    song.sound = Some(sound.clone());
                }
                is_here
            }
            other => {
                if let Some(before) = other.and_then(|song| song.sound.as_ref()) {
                    before.give_up();
                }
                let mut next = Loaded::new(track, sound.clone());
                next.is_as_recorded = is_as_recorded;
                deck.next = Some(next);
                false
            }
        };
        self.tell_player(&mut deck);
        drop(deck);
        self.wake.notify_all();
        if !is_on {
            let (inner, id) = (self.clone(), id.clone());
            thread::spawn(move || {
                if let Err(problem) = sound.fill(inner.reader.as_deref(), &file) {
                    let mut deck = lock(&inner.deck);
                    if let Some(song) = deck.song().filter(|song| song.id == id) {
                        song.sound = None; // so that it is read again if somebody asks for it again
                        deck.wants_to_play = false;
                        deck.problem = Some(problem);
                        inner.tell_player(&mut deck);
                    }
                }
            });
        }
        Ok(())
    }

    /// Play whenever somebody wants that, for as long as the program runs.
    fn work(&self) {
        let _at_work = lock(&self.at_work);
        loop {
            {
                let deck = lock(&self.deck);
                let is_idle = |deck: &mut Deck| !deck.wants_to_play && !deck.is_stopping;
                let waited = self.wake.wait_timeout_while(deck, FORGET, is_idle);
                let (mut deck, waited) = waited.unwrap_or_else(PoisonError::into_inner);
                if deck.is_stopping {
                    return;
                }
                if waited.timed_out() {
                    if let Some(song) = &mut deck.now {
                        song.sound = None;
                    }
                    continue;
                }
            }
            let problem = self.play_on().err();
            let mut deck = lock(&self.deck);
            deck.end();
            if let Some(problem) = problem {
                deck.wants_to_play = false;
                deck.problem = Some(problem.into());
            }
            self.tell_player(&mut deck);
        }
    }

    /// Send sound until it is over, or nobody wants it any more.
    fn play_on(&self) -> Result<(), &'static str> {
        let mut tries = 0..TRIES;
        let _turn = loop {
            let turn = self.turn.of_a_track();
            let deck = lock(&self.deck);
            if !deck.wants_to_play || deck.is_stopping {
                return Ok(());
            }
            drop(deck);
            if let Some(turn) = turn {
                break turn;
            }
            tries.next().ok_or(TUNER_OPEN)?;
            thread::sleep(Duration::from_millis(50));
        };
        let mut speaker = (self.open)()?;
        lock(&self.deck).begin();
        for number in 1_usize.. {
            let (piece, is_last) = {
                let mut deck = lock(&self.deck);
                if self.turn.is_tuner_waiting() {
                    deck.wants_to_play = false;
                }
                let pace = deck.now.as_ref().map(Loaded::pace);
                let played = deck.play();
                let is_changed = deck.now.as_ref().map(Loaded::pace) != pace;
                if is_changed || number.is_multiple_of(OFTEN) {
                    self.tell_player(&mut deck);
                }
                played
            };
            speaker.send(&piece)?;
            if is_last {
                break;
            }
        }
        speaker.finish();
        Ok(())
    }

    /// Write the volume or the tempo down in a moment, if that is not going to happen already.
    fn store_soon(inner: &Arc<Self>) {
        if !std::mem::replace(&mut *lock(&inner.is_unsaved), true) {
            let inner = inner.clone();
            thread::spawn(move || {
                thread::sleep(SETTLED);
                inner.store();
            });
        }
    }

    fn store(&self) {
        if std::mem::take(&mut *lock(&self.is_unsaved))
            && let Err(problem) = lock(&self.shelf).store()
        {
            crate::log::error(format_args!("{problem}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use serde_json::Value;

    use super::sound::tests::tone;
    use super::*;

    /// Takes sound faster than it plays, and remembers how loud each piece was.
    struct Ear {
        loud: Arc<Mutex<Vec<f32>>>,
        is_broken: bool,
    }

    impl Speaker for Ear {
        fn send(&mut self, piece: &[[f32; 2]]) -> Result<(), &'static str> {
            if self.is_broken {
                return Err("broken");
            }
            let loudest = piece.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
            lock(&self.loud).push(loudest);
            thread::sleep(Duration::from_millis(1));
            Ok(())
        }

        fn finish(self: Box<Self>) {}
    }

    struct Room {
        tracks: Tracks,
        turn: Turn,
        loud: Arc<Mutex<Vec<f32>>>,
        /// How often to fail before it works.
        failures: Arc<AtomicUsize>,
    }

    impl Room {
        fn new(name: &str, may_play: bool) -> Self {
            let home = format!("firewalker-room-{name}-{}", std::process::id());
            let home = std::env::temp_dir().join(home);
            let _ = std::fs::remove_dir_all(&home);
            let (turn, loud) = (Turn::default(), Arc::<Mutex<Vec<f32>>>::default());
            let failures = Arc::<AtomicUsize>::default();
            let (ear, left) = (loud.clone(), failures.clone());
            let open = move || {
                let is_broken = left
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                    .is_ok();
                let loud = ear.clone();
                Ok(Box::new(Ear { loud, is_broken }) as Box<dyn Speaker>)
            };
            let tracks = Tracks::new(home, turn.clone(), may_play, None, true, open);
            Self {
                tracks,
                turn,
                loud,
                failures,
            }
        }

        fn put(&self, name: &str, bytes: &[u8]) -> String {
            let mut shelf = lock(&self.tracks.inner.shelf);
            let id = shelf.begin(name, bytes.len() as u64).unwrap();
            shelf.take(&id, 0, bytes).unwrap();
            shelf.finish(&id, 48_000 * 60).unwrap();
            id
        }

        fn player(&self) -> Value {
            serde_json::from_str(&self.tracks.player.borrow()).unwrap()
        }

        fn list(&self) -> Value {
            serde_json::from_str(&self.tracks.list.borrow()).unwrap()
        }

        fn play(&self, id: &str) {
            self.tracks
                .follow(Order::PlayTrack { id: id.into() })
                .unwrap();
        }

        fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
            for _ in 0..1000 {
                if is_so(self) {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            panic!("never happened: {what}: {}", self.player());
        }

        fn is_silent(&self) -> bool {
            self.tracks.inner.turn.of_a_track().is_some()
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            self.tracks.stop();
        }
    }

    #[test]
    fn a_song_that_cannot_be_read_says_so_each_time() {
        let room = Room::new("unreadable", true);
        let bad = room.put("Bad", b"not a song");
        for _ in 0..2 {
            room.play(&bad);
            room.until("a problem", |room| room.player()["problem"].is_string());
            assert_eq!(room.player()["playing"], false);
        }
    }

    #[test]
    fn pausing_while_it_waits_for_the_tuner_is_no_problem() {
        let room = Room::new("waiting", true);
        let id = room.put("One", &tone(48_000, 5.0, 440.0));
        let tuner = room.turn.of_the_tuner();
        room.play(&id);
        thread::sleep(Duration::from_millis(100));
        room.tracks.follow(Order::PauseTrack).unwrap();
        thread::sleep(Duration::from_millis(50) * (TRIES as u32 + 10));
        assert!(room.player()["problem"].is_null(), "{}", room.player());
        drop(tuner);
        assert!(lock(&room.loud).is_empty());
    }

    #[test]
    fn it_plays_pauses_and_goes_on() {
        let room = Room::new("plays", true);
        let id = room.put("One", &tone(48_000, 60.0, 440.0));
        room.play(&id);
        assert_eq!(room.player()["playing"], true);
        room.until("sound", |room| lock(&room.loud).iter().any(|l| *l > 0.001));
        room.until("the place is told", |room| {
            room.player()["at"].as_f64() > Some(0.5)
        });
        room.tracks.follow(Order::PauseTrack).unwrap();
        room.until("silence", Room::is_silent);
        room.until("told", |room| room.player()["playing"] == false);
        let paused = room.player()["at"].as_f64().unwrap();
        assert!(paused > 0.5);
        let order = Order::SeekTrack {
            id: id.clone(),
            at: 30.0,
        };
        room.tracks.follow(order).unwrap();
        assert_eq!(room.player()["at"], 30.0);
        room.play(&id);
        room.until("it goes on from there", |room| {
            room.player()["at"].as_f64() > Some(30.5)
        });
        // The song in memory can go when it has been paused for long, and comes back.
        room.tracks.follow(Order::PauseTrack).unwrap();
        room.until("silence", Room::is_silent);
        lock(&room.tracks.inner.deck).now.as_mut().unwrap().sound = None;
        lock(&room.loud).clear();
        room.play(&id);
        room.until("sound", |room| lock(&room.loud).iter().any(|l| *l > 0.001));
    }

    #[test]
    fn it_makes_way_for_the_tuner() {
        let room = Room::new("tuner", true);
        let id = room.put("One", &tone(48_000, 60.0, 440.0));
        room.play(&id);
        room.until("sound", |room| !lock(&room.loud).is_empty());
        let tuner = room.turn.of_the_tuner();
        room.until("told", |room| room.player()["playing"] == false);
        assert_eq!(room.player()["problem"], Value::Null, "that is no problem");
        room.play(&id);
        room.until("a refusal", |room| room.player()["problem"] == TUNER_OPEN);
        drop(tuner);
        room.play(&id);
        assert_eq!(room.player()["problem"], Value::Null);
        room.until("sound", |room| room.player()["at"].as_f64() > Some(0.5));
    }

    #[test]
    fn a_problem_is_told_and_the_next_try_can_work() {
        let room = Room::new("problem", true);
        let id = room.put("One", &tone(48_000, 60.0, 440.0));
        room.failures.store(1, Ordering::SeqCst);
        room.play(&id);
        room.until("a problem", |room| room.player()["problem"] == "broken");
        assert_eq!(room.player()["playing"], false);
        room.play(&id);
        room.until("sound", |room| room.player()["at"].as_f64() > Some(0.5));
        let bad = room.put("Bad", b"not a song");
        room.play(&bad);
        room.until("another", |room| room.player()["problem"].is_string());
        assert_eq!(room.player()["id"], bad);
    }

    #[test]
    fn changes_reach_the_song_that_plays() {
        let room = Room::new("changes", true);
        let id = room.put("One", &tone(48_000, 60.0, 440.0));
        room.play(&id);
        let volume = |volume| Order::SetTrackVolume {
            id: id.clone(),
            volume,
        };
        let tempo = |tempo| Order::SetTrackTempo {
            id: id.clone(),
            tempo,
        };
        for (asked, set) in [(10, 50), (200, 120), (75, 75)] {
            room.tracks.follow(tempo(asked)).unwrap();
            assert_eq!(room.list()["tracks"][0]["tempo"], set);
        }
        room.tracks.follow(volume(100)).unwrap();
        room.until("louder", |room| lock(&room.loud).last() > Some(&0.2));
        assert_eq!(room.list()["tracks"][0]["volume"], 100);
        room.tracks
            .follow(Order::SetTrackStereo { stereo: true })
            .unwrap();
        room.until("the left alone", |room| {
            lock(&room.loud).last() > Some(&0.4)
        });
        let part = Some([1.0, 2.0]);
        let order = Order::LoopTrack {
            id: id.clone(),
            part,
        };
        room.tracks.follow(order).unwrap();
        let order = Order::SeekTrack {
            id: id.clone(),
            at: 1.5,
        };
        room.tracks.follow(order).unwrap();
        thread::sleep(Duration::from_millis(300));
        assert!(room.player()["at"].as_f64() <= Some(2.0));
        // The loop gets faster by itself, and the phones hear how fast it is.
        let train = |from, step| Order::TrainTrack {
            id: id.clone(),
            trainer: Some(Trainer { from, step }),
        };
        assert!(room.tracks.follow(train(60, 0)).is_err());
        room.tracks.follow(train(60, 5)).unwrap();
        assert_eq!(room.player()["tempo"], 60.0);
        let trainer = serde_json::json!({ "from": 60, "step": 5 });
        assert_eq!(room.list()["tracks"][0]["trainer"], trainer);
        for faster in [65.0, 75.0] {
            room.until("faster", |room| room.player()["tempo"] == faster);
        }
        // What is written down is what was set last.
        room.until("stored", |room| !*lock(&room.tracks.inner.is_unsaved));
        let home = lock(&room.tracks.inner.shelf).home().to_path_buf();
        let again = Shelf::load(home);
        assert!(again.kept.stereo && again.kept.tracks[0].volume == 100);
        room.tracks
            .follow(Order::DeleteTrack { id: id.clone() })
            .unwrap();
        room.until("silence", Room::is_silent);
        for what in ["id", "tempo"] {
            assert_eq!(room.player()[what], Value::Null);
        }
        assert_eq!(room.player()["at"], 0.0);
        assert_eq!(room.list()["tracks"], serde_json::json!([]));
        assert!(room.tracks.follow(Order::PlayTrack { id }).is_err());
    }

    #[test]
    fn a_server_that_only_looks_does_not_play() {
        let room = Room::new("looks", false);
        let id = room.put("One", b"song");
        let refused = room.tracks.follow(Order::PlayTrack { id });
        assert_eq!(refused, Err(LOOK_ONLY.into()));
        assert_eq!(room.list()["may_play"], false);
    }
}
