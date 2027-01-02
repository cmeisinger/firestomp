//! Ideas: what somebody plays, recorded with one tap. Each is kept twice, as it came out of the pedal and as the guitar
//! went in, since nobody knows while playing which of the two they will want.
//!
//! The server records, so it goes on when a phone is locked. Nothing about the preset changes. Small gaps in the sound
//! are filled before it is kept.

mod mend;
mod shelf;

use std::io::Read;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use futures_util::stream;
use serde::Deserialize;
use tokio::sync::watch;

use crate::calm::{Calm, Kept};
use crate::card::{SAMPLE, Turn};
use crate::pitch::RATE;
use crate::tracks::{Track, Tracks};
use crate::tuner::Recorder;
use crate::usage::free_room;
use crate::web::in_the_back;

use mend::{Mender, Moment, kept_of};
use shelf::{Both, Shelf, Taking};
pub(crate) use shelf::{
    Came, FOLDER, Idea as About, LARGEST, Which, is_id, name_of, name_of_about,
};

/// How many pieces of sound there are in a second.
const PIECES: usize = 50;
/// The longest one, in pieces. Tracks have the same limit, and an idea plays as one.
const LONGEST: usize = 15 * 60 * PIECES;
/// How many pieces can wait for a slow disk. A memory card can stand still for seconds.
const WAITING: usize = 30 * PIECES;
/// How often to look how much room is left, in pieces.
const LOOK: usize = 10 * PIECES;
/// How much room has to stay free for backups and all else, in bytes.
const SPARE: u64 = 500 * 1024 * 1024;
/// How often to look whether a track has let go or the tuner is closed, before giving up.
const TRIES: usize = 60;
/// How long the sound may take to end, in steps of 20 ms, before the program that gets it is ended.
const PATIENCE: usize = 50;
/// How much of a file is read at once, in bytes.
const PART: usize = 64 * 1024;

const TUNER_OPEN: &str = "The tuner is open, so nothing can be recorded. Close the tuner first.";
const NOTHING: &str = "No sound came from the pedal, so nothing was recorded. Try again.";
const NO_ROOM: &str = "The server's storage is nearly full. Delete some ideas or tracks first.";
const TOO_LONG: &str = "The recording stopped after 15 minutes, the longest it can be. It is kept.";
const TUNER_CAME: &str =
    "The recording stopped because the tuner was opened. What you played until then is kept.";
const SOUND_ENDED: &str = "The recording stopped because no more sound came from the pedal. What you played until then \
                           is kept.";
const FILLED_UP: &str = "The recording stopped because the server's storage is nearly full. What you played until then \
                         is kept.";
const TOO_SLOW: &str = "The recording stopped because the server's storage was too slow. What you played until then is \
                        kept.";

/// What a phone asks for.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Order {
    /// Begin to record. The preset that is on gives it its name.
    RecordIdea {
        preset: String,
    },
    StopRecording,
    /// Play the finished sound through the pedal. What pauses a track pauses this too.
    PlayIdea {
        id: String,
    },
    RenameIdea {
        id: String,
        name: String,
    },
    DeleteIdea {
        id: String,
    },
}

/// Where the sound comes from, a fiftieth of a second at a time.
trait Ear {
    /// Wait for the next piece. `None` if there is no more.
    fn hear(&mut self) -> Option<Vec<Moment>>;
}

type Open = dyn Fn() -> Result<Box<dyn Ear>, &'static str> + Send + Sync;
type Room = dyn Fn() -> Option<u64> + Send + Sync;

/// A handle to the ideas, and to whatever records them.
#[derive(Clone)]
pub struct Ideas {
    inner: Arc<Inner>,
    /// The list, ready to send.
    pub(crate) list: watch::Receiver<Arc<str>>,
    /// What is being recorded.
    pub(crate) recorder: watch::Receiver<Arc<str>>,
}

/// How far a recording is.
#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Idle,
    /// Nothing is heard yet.
    Starting,
    /// So many seconds of it are there.
    Running(usize),
}

struct Inner {
    shelf: Mutex<Shelf>,
    stage: Mutex<Stage>,
    /// Whether somebody still wants it.
    is_wanted: AtomicBool,
    open: Box<Open>,
    /// How many bytes are free on the disk, if that is known.
    room: Box<Room>,
    /// The program that gets the sound, to end it if nothing comes from it any more.
    program: Arc<Mutex<Option<Child>>>,
    turn: Turn,
    tracks: Tracks,
    tell_list: watch::Sender<Arc<str>>,
    tell_recorder: watch::Sender<Arc<str>>,
    /// The longest one, in pieces.
    longest: usize,
    /// Whether to delete everything at the end.
    is_pretend: bool,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Ideas {
    /// Whether one is being recorded, or about to be.
    pub(crate) fn is_recording(&self) -> bool {
        *lock(&self.inner.stage) != Stage::Idle
    }

    /// Records the pedal that is plugged in, when it is its `turn`, and keeps the ideas in this folder. They are played
    /// like the `tracks`. While it records, it asks for `calm`, so that no sound is lost.
    pub fn of_the_pedal(home: PathBuf, turn: Turn, tracks: Tracks, calm: Calm) -> Self {
        let program = Arc::<Mutex<Option<Child>>>::default();
        let place = program.clone();
        let open = move || -> Result<Box<dyn Ear>, _> {
            let kept = calm.keep();
            let recorder = Recorder::start(place.clone())?;
            Ok(Box::new(ThePedal {
                recorder,
                _kept: kept,
            }))
        };
        let folder = home.clone();
        let room = move || free_room(&folder);
        Self::new(home, turn, tracks, (open, room), program, LONGEST, false)
    }

    /// Records a tone, and keeps the ideas only until the program ends.
    pub fn pretend(turn: Turn, tracks: Tracks) -> Result<Self, String> {
        let number = getrandom::u32().map_err(|e| e.to_string())?;
        let home = format!("firewalker-ideas-{}-{number:08x}", std::process::id());
        let home = std::env::temp_dir().join(home);
        std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
        let open = || Ok(Box::new(Tone::new()) as Box<dyn Ear>);
        let program = Arc::default();
        Ok(Self::new(
            home,
            turn,
            tracks,
            (open, || None),
            program,
            LONGEST,
            true,
        ))
    }

    fn new(
        home: PathBuf,
        turn: Turn,
        tracks: Tracks,
        (open, room): (
            impl Fn() -> Result<Box<dyn Ear>, &'static str> + Send + Sync + 'static,
            impl Fn() -> Option<u64> + Send + Sync + 'static,
        ),
        program: Arc<Mutex<Option<Child>>>,
        longest: usize,
        is_pretend: bool,
    ) -> Self {
        let (tell_list, list) = watch::channel("".into());
        let (tell_recorder, recorder) = watch::channel("".into());
        let inner = Arc::new(Inner {
            shelf: Mutex::new(Shelf::load(home)),
            stage: Mutex::default(),
            is_wanted: AtomicBool::new(false),
            open: Box::new(open),
            room: Box::new(room),
            program,
            turn,
            tracks,
            tell_list,
            tell_recorder,
            longest,
            is_pretend,
        });
        inner.tell_list();
        inner.tell_recorder(Stage::Idle, None);
        Self {
            inner,
            list,
            recorder,
        }
    }

    /// Do what a phone asks for.
    pub fn follow(&self, order: Order) -> Result<(), String> {
        let inner = &self.inner;
        match order {
            Order::RecordIdea { preset } => {
                inner.record(preset);
                Ok(())
            }
            Order::StopRecording => {
                inner.is_wanted.store(false, Ordering::SeqCst);
                let inner = inner.clone();
                thread::spawn(move || inner.wait_for_end());
                Ok(())
            }
            Order::PlayIdea { id } => {
                let shelf = lock(&inner.shelf);
                let idea = shelf.find(&id)?;
                let file = shelf.file(&id, Which::Sound);
                // As loud as it was.
                let about = Track::at_full_volume(id, idea.seconds);
                drop(shelf);
                inner.tracks.play_other(&about, file)
            }
            Order::RenameIdea { id, name } => {
                let renamed = lock(&inner.shelf).rename(&id, &name);
                inner.tell_list();
                renamed
            }
            Order::DeleteIdea { id } => {
                let deleted = lock(&inner.shelf).delete(&id);
                if lock(&inner.shelf).find(&id).is_err() {
                    inner.tracks.let_go(&id);
                }
                inner.tell_list();
                deleted
            }
        }
    }

    /// The list, as the phones get it.
    pub fn list(&self) -> Arc<str> {
        self.list.borrow().clone()
    }

    /// Whether this one is here.
    pub(crate) fn has(&self, id: &str) -> bool {
        lock(&self.inner.shelf).find(id).is_ok()
    }

    /// Whether one of so many bytes may come back from S3.
    pub(crate) fn has_room_for(&self, bytes: u64) -> Result<(), String> {
        lock(&self.inner.shelf).has_room_for(bytes)?;
        let free = (self.inner.room)();
        if free.is_some_and(|free| free < SPARE.saturating_add(bytes)) {
            return Err(NO_ROOM.into());
        }
        Ok(())
    }

    /// Take in one that came back from there, and tell the phones.
    pub(crate) fn take_in(&self, id: &str, came: &Came) -> Result<(), String> {
        let taken = lock(&self.inner.shelf).take_in(id, came);
        self.inner.tell_list();
        taken
    }

    /// Stop recording, and wait until it is kept.
    pub fn stop(&self) {
        self.inner.is_wanted.store(false, Ordering::SeqCst);
        self.inner.wait_for_end();
        if self.inner.is_pretend {
            let _ = std::fs::remove_dir_all(lock(&self.inner.shelf).home());
        }
    }
}

impl Inner {
    fn tell_list(&self) {
        let shelf = lock(&self.shelf);
        let done: Vec<_> = shelf.ideas.iter().filter(|i| i.seconds > 0.0).collect();
        let list = serde_json::json!({ "type": "ideas", "ideas": done });
        self.tell_list.send_replace(list.to_string().into());
    }

    /// Say how far it is, and how the last one `ended`, as `take_down` gives it. A phone that was locked
    /// meanwhile cannot know otherwise. Nothing is said of one that this server did not see end.
    fn tell_recorder(&self, stage: Stage, ended: Option<&Result<bool, String>>) {
        *lock(&self.stage) = stage;
        let (is_on, seconds) = match stage {
            Stage::Idle => (false, None),
            Stage::Starting => (true, None),
            Stage::Running(seconds) => (true, Some(seconds)),
        };
        let recorder = serde_json::json!({
            "type": "recorder", "is_on": is_on, "seconds": seconds,
            "is_kept": ended.and_then(|ended| ended.as_ref().ok()),
            "problem": ended.and_then(|ended| ended.as_ref().err())
        });
        self.tell_recorder.send_replace(recorder.to_string().into());
    }

    /// Begin, unless somebody else has just done that.
    fn record(self: &Arc<Self>, preset: String) {
        {
            let mut stage = lock(&self.stage);
            if *stage != Stage::Idle {
                return;
            }
            *stage = Stage::Starting;
            self.is_wanted.store(true, Ordering::SeqCst); // before anybody can want it to stop
        }
        self.turn.set_recording(true);
        self.tell_recorder(Stage::Starting, None);
        self.tracks.pause();
        let inner = self.clone();
        thread::spawn(move || {
            let ended = inner.take_down(&preset);
            inner.turn.set_recording(false);
            inner.tell_list(); // before the phones hear that it is over, as they look for it then
            inner.tell_recorder(Stage::Idle, Some(&ended));
        });
    }

    /// Record until nobody wants it any more. Gives whether there is an idea now. An error says why it ended otherwise.
    fn take_down(&self, preset: &str) -> Result<bool, String> {
        {
            let mut shelf = lock(&self.shelf);
            shelf.finish_earlier(); // before anything is heard, as it can take a moment
            shelf.has_room()?;
        }
        if !self.has_spare_room() {
            return Err(NO_ROOM.into());
        }
        let mut tries = 0..TRIES;
        let turn = loop {
            if !self.is_wanted.load(Ordering::SeqCst) {
                return Ok(false);
            }
            if let Some(turn) = self.turn.of_a_track() {
                break turn;
            }
            tries.next().ok_or(TUNER_OPEN)?;
            thread::sleep(Duration::from_millis(50));
        };
        let mut ear = (self.open)()?;
        let first = ear.hear();
        if !self.is_wanted.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let first = first.ok_or(NOTHING)?;
        if self.turn.is_tuner_waiting() {
            return Err(TUNER_OPEN.into());
        }
        let taking = lock(&self.shelf).begin(preset)?;
        let id = taking.id.clone();
        self.tell_recorder(Stage::Running(0), None);
        let (to_disk, pieces) = sync_channel(WAITING);
        let ended = thread::scope(|scope| {
            let writing = scope.spawn(|| self.write_down(taking, pieces));
            let mut piece = first;
            let mut count = 0;
            let heard = loop {
                match to_disk.try_send(piece) {
                    Ok(()) => count += 1,
                    Err(TrySendError::Full(_)) => break Err(TOO_SLOW),
                    Err(TrySendError::Disconnected(_)) => break Ok(()), // the other one says why
                }
                if count % PIECES == 0 {
                    self.tell_recorder(Stage::Running(count / PIECES), None);
                }
                if !self.is_wanted.load(Ordering::SeqCst) {
                    break Ok(());
                }
                if count >= self.longest {
                    break Err(TOO_LONG);
                }
                if self.turn.is_tuner_waiting() {
                    break Err(TUNER_CAME);
                }
                piece = match ear.hear() {
                    Some(piece) => piece,
                    // Also if it was ended because somebody wanted it to stop.
                    None if !self.is_wanted.load(Ordering::SeqCst) => break Ok(()),
                    None => break Err(SOUND_ENDED),
                };
            };
            drop(to_disk);
            // The tuner need not wait for the disk.
            drop(ear);
            drop(turn);
            writing.join().unwrap_or(Err(FILLED_UP)).and(heard)
        });
        lock(&self.shelf).finish(&id)?;
        ended.map(|()| true).map_err(Into::into)
    }

    /// Write what comes, until nothing does. A slow disk holds up nobody but this.
    fn write_down(
        &self,
        mut taking: Taking,
        pieces: Receiver<Vec<Moment>>,
    ) -> Result<(), &'static str> {
        let mut mender = Mender::default();
        let mut ended = Ok(());
        for (count, piece) in (1_usize..).zip(pieces) {
            let ready = Both::of(&mender.add(&piece));
            taking.write(&ready).map_err(|_| FILLED_UP)?;
            if count.is_multiple_of(PIECES) {
                taking.sync().map_err(|_| FILLED_UP)?;
            }
            if count.is_multiple_of(LOOK) && !self.has_spare_room() {
                ended = Err(FILLED_UP);
                break;
            }
        }
        let rest = Both::of(&mender.finish());
        taking.write(&rest).map_err(|_| FILLED_UP)?;
        ended
    }

    fn has_spare_room(&self) -> bool {
        (self.room)().is_none_or(|free| free > SPARE)
    }

    /// Wait until nothing is recorded any more. It may be waiting for sound that does not come.
    fn wait_for_end(&self) {
        for waited in 0..3 * PATIENCE {
            // Somebody may have begun another one already.
            if *lock(&self.stage) == Stage::Idle || self.is_wanted.load(Ordering::SeqCst) {
                return;
            }
            if waited == PATIENCE
                && let Some(program) = &mut *lock(&self.program)
            {
                let _ = program.kill();
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The pedal over USB, heard in the same way as by the tuner.
struct ThePedal {
    recorder: Recorder,
    _kept: Kept,
}

impl Ear for ThePedal {
    fn hear(&mut self) -> Option<Vec<Moment>> {
        let channels = self.recorder.channels();
        let all = self.recorder.read().ok()?;
        Some(kept_of(all, channels))
    }
}

/// A quiet tone on every channel, as long as the real thing takes.
struct Tone {
    begin: Instant,
    pieces: u32,
}

impl Tone {
    /// How many channels the real one has.
    const CHANNELS: usize = 8;

    fn new() -> Self {
        Self {
            begin: Instant::now(),
            pieces: 0,
        }
    }
}

impl Ear for Tone {
    fn hear(&mut self) -> Option<Vec<Moment>> {
        // 200 waves in a second are 4 in a piece, so the pieces fit together.
        let wave = |at: usize| (at as f64 * 200.0 / RATE as f64 * std::f64::consts::TAU).sin();
        let samples = (0..RATE / PIECES).map(|at| (wave(at) * 0.05 * f64::from(i32::MAX)) as i32);
        let all: Vec<u8> = samples
            .flat_map(|sample| sample.to_le_bytes().repeat(Self::CHANNELS))
            .collect();
        debug_assert!(all.len().is_multiple_of(Self::CHANNELS * SAMPLE));
        self.pieces += 1;
        let due = self.begin + Duration::from_secs(1) / PIECES as u32 * self.pieces;
        thread::sleep(due.saturating_duration_since(Instant::now()));
        Some(kept_of(&all, Self::CHANNELS))
    }
}

pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new().route("/ideas/{id}/{which}", get(download))
}

/// One of the two files of an idea, to keep elsewhere. It is large, so it is read while it is sent.
async fn download(
    ideas: Option<Extension<Ideas>>,
    Path((id, which)): Path<(String, Which)>,
) -> Response {
    let Some(Extension(ideas)) = ideas else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let opened = in_the_back(move || {
        let shelf = lock(&ideas.inner.shelf);
        if shelf.find(&id)?.seconds == 0.0 {
            return Err("It is not over yet.".into());
        }
        let file = shelf.file(&id, which);
        drop(shelf);
        let file = std::fs::File::open(file).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        Ok((file, size))
    });
    let Ok((file, size)) = opened.await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let parts = stream::unfold(Some(file), async |file| {
        let mut file = file?; // none after a mistake, which ends the answer
        let read = in_the_back(move || {
            let mut part = vec![0; PART];
            let count = file.read(&mut part).map_err(|e| e.to_string())?;
            part.truncate(count);
            Ok((part, file))
        });
        match read.await {
            Ok((part, _)) if part.is_empty() => None,
            Ok((part, file)) => Some((Ok(part), Some(file))),
            Err(problem) => Some((Err(problem), None)),
        }
    });
    let headers = [
        (header::CONTENT_TYPE, "audio/wav".to_string()),
        (header::CONTENT_DISPOSITION, "attachment".into()),
        (header::CACHE_CONTROL, "no-store".into()),
        (header::CONTENT_LENGTH, size.to_string()),
    ];
    (headers, Body::from_stream(parts)).into_response()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use serde_json::Value;

    use super::*;

    /// Hears a sound faster than it is played, for so many pieces. A bit of some is lost.
    struct Quick {
        left: usize,
        wait: Duration,
    }

    impl Ear for Quick {
        fn hear(&mut self) -> Option<Vec<Moment>> {
            self.left = self.left.checked_sub(1)?;
            thread::sleep(self.wait);
            let all = shelf::tests::frame().repeat(RATE / PIECES);
            let mut piece = kept_of(&all, 8);
            if self.left.is_multiple_of(20) {
                piece[100..148].fill([0; 3]);
            }
            Some(piece)
        }
    }

    struct Studio {
        ideas: Ideas,
        tracks: Tracks,
        turn: Turn,
        /// How many bytes are free on the disk.
        free: Arc<AtomicUsize>,
        disk: Arc<AtomicUsize>,
    }

    /// What `Studio::disk` can be.
    const QUICK: usize = 0;
    const TO_STOP: usize = 1;
    const STANDS_STILL: usize = 2;

    impl Studio {
        /// One where the sound ends after so many pieces, and a recording after `longest`.
        fn new(name: &str, pieces: usize, longest: usize) -> Self {
            let turn = Turn::default();
            let tracks = Tracks::pretend(turn.clone(), true, None).unwrap();
            let home = shelf::tests::shelf(name).home().to_path_buf();
            let free = Arc::new(AtomicUsize::new(usize::MAX));
            let left = free.clone();
            let disk = Arc::new(AtomicUsize::new(QUICK));
            let state = disk.clone();
            let room = move || {
                while state.load(Ordering::SeqCst) != QUICK {
                    let _ = state.compare_exchange(
                        TO_STOP,
                        STANDS_STILL,
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    );
                    thread::sleep(Duration::from_millis(1));
                }
                Some(left.load(Ordering::SeqCst) as u64)
            };
            let open = move || {
                Ok(Box::new(Quick {
                    left: pieces,
                    // Not so fast that a slow disk, as of a busy computer, cannot follow.
                    wait: Duration::from_millis(5),
                }) as Box<dyn Ear>)
            };
            let parts = (open, room);
            let (to_use, along) = (turn.clone(), tracks.clone());
            let ideas = Ideas::new(home, to_use, along, parts, Arc::default(), longest, true);
            Self {
                ideas,
                tracks,
                turn,
                free,
                disk,
            }
        }

        fn record(&self) {
            let preset = "01A Green Push".into();
            self.ideas.follow(Order::RecordIdea { preset }).unwrap();
        }

        fn recorder(&self) -> Value {
            serde_json::from_str(&self.ideas.recorder.borrow()).unwrap()
        }

        fn list(&self) -> Vec<Value> {
            let list: Value = serde_json::from_str(&self.ideas.list.borrow()).unwrap();
            list["ideas"].as_array().unwrap().clone()
        }

        fn until(&self, what: &str, is_so: impl Fn(&Self) -> bool) {
            for _ in 0..2000 {
                if is_so(self) {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            panic!("never happened: {what}: {}", self.recorder());
        }

        /// Wait until it is over, and say why it was.
        fn end(&self) -> Value {
            self.until("the end", |studio| studio.recorder()["is_on"] == false);
            self.recorder()["problem"].clone()
        }
    }

    impl Drop for Studio {
        fn drop(&mut self) {
            self.ideas.stop();
            self.tracks.stop();
        }
    }

    #[test]
    fn what_is_played_is_kept_until_somebody_deletes_it() {
        let studio = Studio::new("kept", usize::MAX, LONGEST);
        assert_eq!(
            studio.recorder()["is_kept"],
            Value::Null,
            "it knows of none"
        );
        studio.record();
        assert_eq!(studio.recorder()["is_on"], true);
        studio.until("a second", |s| s.recorder()["seconds"].as_u64() > Some(0));
        studio.record(); // somebody else taps it too
        assert!(studio.list().is_empty(), "it is not over yet");
        studio.ideas.follow(Order::StopRecording).unwrap();
        assert_eq!(studio.end(), Value::Null, "that was wanted");
        assert_eq!(studio.recorder()["is_kept"], true);
        let idea = studio.list().remove(0);
        assert!(idea["seconds"].as_f64() >= Some(1.0), "{idea}");
        assert_eq!(idea["preset"], "01A Green Push");
        let shelf = lock(&studio.ideas.inner.shelf);
        for (which, moment) in [(Which::Sound, 4), (Which::Guitar, 3)] {
            let file = std::fs::read(shelf.file(idea["id"].as_str().unwrap(), which)).unwrap();
            let mut moments = file[44..].chunks(moment);
            assert!(moments.all(|m| m.iter().any(|b| *b != 0)), "no gap is left");
        }
        drop(shelf);

        let id = idea["id"].as_str().unwrap().to_string();
        let name = "Riff".to_string();
        let order = Order::RenameIdea {
            id: id.clone(),
            name,
        };
        studio.ideas.follow(order).unwrap();
        assert_eq!(studio.list()[0]["name"], "Riff");
        studio
            .ideas
            .follow(Order::PlayIdea { id: id.clone() })
            .unwrap();
        let player =
            || serde_json::from_str::<Value>(&studio.tracks.player.borrow().clone()).unwrap();
        studio.until("it plays", |_| player()["at"].as_f64() > Some(0.3));
        assert_eq!(player()["id"], id);
        studio
            .ideas
            .follow(Order::DeleteIdea { id: id.clone() })
            .unwrap();
        assert_eq!(player()["id"], Value::Null);
        assert_eq!(studio.list().len(), 0);
        assert!(studio.ideas.follow(Order::PlayIdea { id }).is_err());
    }

    #[test]
    fn a_track_makes_way_and_cannot_begin_meanwhile() {
        let studio = Studio::new("track", usize::MAX, 100);
        studio.record();
        assert_eq!(studio.end(), TOO_LONG);
        let idea = studio.list().remove(0);
        assert_eq!(idea["seconds"], 2.0);
        let play = || Order::PlayIdea {
            id: idea["id"].as_str().unwrap().into(),
        };
        studio.ideas.follow(play()).unwrap();
        let is_playing = || studio.tracks.player.borrow().contains(r#""playing":true"#);
        studio.until("it plays", |s| s.turn.of_a_track().is_none());
        studio.record();
        assert!(!is_playing());
        assert!(studio.ideas.follow(play()).is_err());
        assert_eq!(studio.end(), TOO_LONG);
        assert_eq!(studio.list().len(), 2);
        studio.ideas.follow(play()).unwrap();
    }

    #[test]
    fn whatever_ends_it_what_was_played_is_kept() {
        let studio = Studio::new("ends", 75, LONGEST);
        studio.record();
        assert_eq!(studio.end(), SOUND_ENDED);
        assert_eq!(studio.list()[0]["seconds"], 1.5);

        let studio = Studio::new("tuner", usize::MAX, LONGEST);
        studio.record();
        studio.until("sound", |s| s.recorder()["seconds"].is_number());
        let tuner = studio.turn.of_the_tuner();
        assert_eq!(studio.end(), TUNER_CAME);
        assert_eq!(studio.list().len(), 1);
        studio.record();
        assert_eq!(studio.end(), TUNER_OPEN);
        drop(tuner);

        studio.record();
        studio.until("sound", |s| s.recorder()["seconds"].is_number());
        studio.free.store(0, Ordering::SeqCst);
        assert_eq!(studio.end(), FILLED_UP);
        assert_eq!(studio.list().len(), 2);
        studio.record();
        assert_eq!(studio.end(), NO_ROOM);

        let studio = Studio::new("silence", 0, LONGEST);
        studio.record();
        assert_eq!(studio.end(), NOTHING);
        assert_eq!(studio.list().len(), 0);
    }

    #[test]
    fn the_tuner_does_not_wait_for_a_slow_disk() {
        let studio = Studio::new("slow", usize::MAX, LONGEST);
        studio.record();
        studio.until("sound", |s| s.recorder()["seconds"].is_number());
        studio.disk.store(TO_STOP, Ordering::SeqCst);
        let stands_still = || studio.disk.load(Ordering::SeqCst) == STANDS_STILL;
        studio.until("a slow disk", |_| stands_still());
        let disk = studio.disk.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(3));
            disk.store(QUICK, Ordering::SeqCst);
        });
        let tuner = studio.turn.of_the_tuner();
        assert!(stands_still(), "the tuner had to wait for it");
        assert_eq!(studio.recorder()["is_on"], true, "it is not written yet");
        studio.disk.store(QUICK, Ordering::SeqCst);
        assert_eq!(studio.end(), TUNER_CAME);
        drop(tuner);
        assert_eq!(studio.list().len(), 1);
    }

    #[test]
    fn stopping_before_any_sound_leaves_nothing() {
        let studio = Studio::new("early", usize::MAX, LONGEST);
        let tuner = studio.turn.of_the_tuner();
        studio.record();
        studio.ideas.follow(Order::StopRecording).unwrap();
        assert_eq!(studio.end(), Value::Null);
        assert_eq!(studio.recorder()["is_kept"], false);
        drop(tuner);
        assert_eq!(studio.list().len(), 0);
        assert!(!studio.turn.is_recording());
    }

    #[test]
    fn the_pretend_one_takes_as_long_as_it_says() {
        let mut tone = Tone::new();
        let begin = Instant::now();
        for _ in 0..5 {
            assert!(tone.hear().is_some());
        }
        assert!(begin.elapsed() >= Duration::from_millis(99));
    }
}
