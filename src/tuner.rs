//! Listens to the string that is played, for as long as somebody has the tuner open.
//!
//! Over USB, the pedal is also a sound card. Two of its channels have what comes in from the guitar, before
//! any amp or effect. Nothing of it is kept or sent on, only how high the string sounds.

use std::io::{ErrorKind, Read};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::watch;

use crate::card::{CARDS, Card, SAMPLE, Turn, find_card, run, stop};
use crate::mute::{Mute, Muting};
use crate::pitch::{Listener, RATE};
use crate::strobe::Rings;
use crate::xl::{DRY, SOUND, SWITCH_TUNER};

/// Quieter than this is the pedal's tuner. The noise of a real one is a thousand times as loud, even at rest.
const SILENT: f32 = 1e-7;
/// How many samples of a channel are looked at together.
const PIECE: usize = RATE / 50;
/// After how many pieces there is news for the strobe, so that it moves evenly: 25 times a second.
const EVERY: usize = 2;
/// How long to wait when the program stops, in steps of 20 ms. A piece of sound is as long.
const STOPPING: usize = LEAVING + 10;
/// For how many pieces of sound to listen for the pedal to be heard again when everybody has gone.
const LEAVING: usize = 300;
/// How often to try to end a mute when no sound comes any more.
const TRIES: usize = 5;
const NO_PEDAL: &str =
    "The server cannot hear the pedal. Is it switched on, and plugged into a Raspberry Pi?";
const NO_SOUND: &str = "The sound of the pedal stopped. Trying again.";
const NO_PROGRAM: &str =
    "The server needs alsa-utils to hear the pedal. Install Firewalker again to add it.";

/// What a phone with an open tuner is told.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Heard {
    /// How high the string sounds, in waves per second. Nothing if none is played.
    pub hz: Option<f32>,
    /// The same string on a strobe. It goes on for a moment after the string has rung out.
    pub strobe: Option<Rings>,
    /// Why nothing can be heard at all.
    pub problem: Option<&'static str>,
    /// Whether the pedal is muted meanwhile.
    pub mute: Mute,
}

/// Where the sound comes from, a fiftieth of a second at a time.
trait Source {
    /// Wait for the next piece: what the string sounds like, and whether the pedal's own sound is silent.
    fn next(&mut self) -> Result<(Vec<f32>, bool), &'static str>;
    /// Open the pedal's own tuner, or close it. Says whether the pedal got that.
    fn switch_tuner(&mut self) -> bool;
}

/// Hears the string for everybody who has the tuner open, and stops when nobody does.
#[derive(Clone)]
pub struct Tuner {
    is_pretend: bool,
    may_mute: bool,
    /// Where the news is, while somebody listens.
    news: Arc<Mutex<Option<watch::Sender<Heard>>>>,
    /// Whether somebody wants the pedal muted.
    is_mute_wanted: Arc<AtomicBool>,
    is_stopping: Arc<AtomicBool>,
    /// The program that gets the sound, to end it if nothing comes from it any more.
    recorder: Arc<Mutex<Option<Child>>>,
    /// So that a track or a recording makes way.
    turn: Turn,
    /// Held by whoever listens, as only one can.
    at_work: Arc<Mutex<()>>,
}

impl Tuner {
    /// Listens to the pedal that is plugged in. Unless it may, it never mutes it.
    pub fn of_the_pedal(may_mute: bool) -> Self {
        Self::new(false, may_mute)
    }

    /// Has a string that nobody plays.
    pub fn pretend(may_mute: bool) -> Self {
        Self::new(true, may_mute)
    }

    fn new(is_pretend: bool, may_mute: bool) -> Self {
        Self {
            is_pretend,
            may_mute,
            news: Arc::default(),
            is_mute_wanted: Arc::default(),
            is_stopping: Arc::default(),
            recorder: Arc::default(),
            turn: Turn::default(),
            at_work: Arc::default(),
        }
    }

    /// Whose turn it is to send the pedal sound, for the tracks and the ideas.
    pub fn turn(&self) -> Turn {
        self.turn.clone()
    }

    /// Begin to listen, or join whoever does. It goes on until all that this gave out are dropped.
    pub fn listen(&self) -> watch::Receiver<Heard> {
        let mut news = lock(&self.news);
        if let Some(news) = &*news {
            return news.subscribe();
        }
        let (sender, receiver) = watch::channel(Heard::default());
        *news = Some(sender.clone());
        let tuner = self.clone();
        thread::spawn(move || {
            let _at_work = lock(&tuner.at_work);
            let _turn = tuner.turn.of_the_tuner();
            let source: Result<Box<dyn Source>, _> = if tuner.is_pretend {
                Ok(Box::new(Pretend::new()))
            } else {
                Recorder::start(tuner.recorder.clone()).map(|recorder| Box::new(recorder) as _)
            };
            let result = source.and_then(|mut source| tuner.hear(&sender, source.as_mut()));
            // After a problem the next one to open it tries again.
            if let Err(problem) = result {
                tuner.end(&sender);
                let problem = Some(problem);
                sender.send_replace(Heard {
                    problem,
                    ..Heard::default()
                });
            }
        });
        receiver
    }

    /// Mute the pedal, or let it be heard again. Without anybody left who listens, it is heard again by itself.
    pub fn mute(&self, is_wanted: bool) {
        // A wish that comes too late must not count for whoever is next.
        if lock(&self.news).is_some() {
            self.is_mute_wanted
                .store(is_wanted && self.may_mute, Ordering::Relaxed);
        }
    }

    /// Stop listening, and wait until the pedal can be heard again.
    pub fn stop(&self) {
        self.is_stopping.store(true, Ordering::Relaxed);
        for waited in 0..STOPPING + 100 {
            if self.at_work.try_lock().is_ok() {
                return;
            }
            // It may be waiting for sound that does not come.
            if waited == STOPPING
                && let Some(recorder) = &mut *lock(&self.recorder)
            {
                let _ = recorder.kill();
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether everybody has gone. If so, the next one begins anew.
    fn is_done(&self, sender: &watch::Sender<Heard>) -> bool {
        let mut news = lock(&self.news);
        let is_done = sender.is_closed() || self.is_stopping.load(Ordering::Relaxed);
        if is_done {
            *news = None;
            self.is_mute_wanted.store(false, Ordering::Relaxed);
        }
        is_done
    }

    /// Nothing can be heard. The next one begins anew.
    fn end(&self, sender: &watch::Sender<Heard>) {
        let mut news = lock(&self.news);
        // Somebody may have come while the tuner was being closed for those before.
        if news.as_ref().is_some_and(|news| news.same_channel(sender)) {
            *news = None;
            self.is_mute_wanted.store(false, Ordering::Relaxed);
        }
    }

    /// Tell everybody what is heard, until they have gone. Whatever happens, the pedal is not left muted.
    fn hear(
        &self,
        sender: &watch::Sender<Heard>,
        source: &mut dyn Source,
    ) -> Result<(), &'static str> {
        let mut muting = Muting::default();
        let mut listener = Listener::default();
        let mut result = Ok(());
        let (mut hz, mut pieces) = (None, 0);
        while !self.is_done(sender) {
            let (samples, is_silent) = match source.next() {
                Ok(piece) => piece,
                Err(problem) => {
                    result = Err(problem);
                    break;
                }
            };
            let before = muting.now;
            let is_wanted = self.is_mute_wanted.load(Ordering::Relaxed);
            if muting.step(is_silent, is_wanted) && !source.switch_tuner() {
                muting.not_sent();
            }
            let mute = muting.now;
            if mute != before {
                if mute != Mute::On {
                    self.mute(false); // also if it was closed on the pedal, and to be asked again
                }
                sender.send_modify(|heard| heard.mute = mute);
            }
            let looks = samples.into_iter().filter_map(|s| listener.hear(s));
            let look = looks.last();
            hz = look.unwrap_or(hz);
            pieces += 1;
            let strobe = listener.rings();
            if look.is_some() || (strobe.is_some() && pieces % EVERY == 0) {
                sender.send_replace(Heard {
                    hz,
                    strobe,
                    problem: None,
                    mute,
                });
            }
        }
        // Nobody is told any more, but the pedal has to be heard again.
        for _ in 0..LEAVING {
            if result.is_err() || muting.now != Mute::On {
                break;
            }
            match source.next() {
                Ok((_, is_silent)) => {
                    if muting.step(is_silent, false) && !source.switch_tuner() {
                        muting.not_sent();
                    }
                }
                Err(problem) => result = Err(problem),
            }
        }
        if muting.is_ours() {
            for _ in 0..TRIES {
                if source.switch_tuner() {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
        result
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The low E of a guitar 20 cents too low, then right, then a pause that is longer than the app shows a note.
struct Pretend {
    begin: Instant,
    part: u32,
    /// How many waves there were.
    at: f64,
    is_tuner_open: bool,
}

impl Pretend {
    fn new() -> Self {
        Self {
            begin: Instant::now(),
            part: 0,
            at: 0.0,
            is_tuner_open: false,
        }
    }
}

impl Source for Pretend {
    fn next(&mut self) -> Result<(Vec<f32>, bool), &'static str> {
        use std::f64::consts::TAU;
        let (hz, loud) = match f64::from(self.part) / 50.0 % 5.5 {
            s if s < 1.5 => (81.46, 0.1),
            s if s < 3.0 => (82.41, 0.1),
            _ => (82.41, 0.0),
        };
        let samples = (0..PIECE).map(|_| {
            self.at += hz / RATE as f64;
            let tones = [1.0, 2.0, 4.0].map(|n| (self.at * n * TAU).sin());
            (tones.iter().sum::<f64>() * loud) as f32
        });
        let samples = samples.collect();
        self.part += 1;
        let due = self.begin + Duration::from_millis(20) * self.part;
        thread::sleep(due.saturating_duration_since(Instant::now()));
        Ok((samples, self.is_tuner_open))
    }

    fn switch_tuner(&mut self) -> bool {
        self.is_tuner_open = !self.is_tuner_open;
        true
    }
}

/// One sample of one channel, from -1 to 1.
fn sample(frame: &[u8], channel: usize) -> f32 {
    let bytes = frame.iter().skip(channel * SAMPLE).take(SAMPLE);
    let mut whole = [0; SAMPLE];
    for (to, from) in whole.iter_mut().zip(bytes) {
        *to = *from;
    }
    i32::from_le_bytes(whole) as f32 / 2_f32.powi(31)
}

/// The programs that get the sound from the pedal. They stop when this is dropped.
pub(crate) struct Recorder {
    card: Card,
    bytes: Vec<u8>,
    /// Sends the pedal silence. It gives no sound to a computer that sends it none.
    silence: Child,
    /// Gets the sound.
    program: Arc<Mutex<Option<Child>>>,
    sound: ChildStdout,
}

impl Recorder {
    /// Begin to listen. The program that gets the sound goes into this `place`, for whoever may have to end it.
    pub(crate) fn start(place: Arc<Mutex<Option<Child>>>) -> Result<Self, &'static str> {
        let card = find_card(Path::new(CARDS)).ok_or(NO_PEDAL)?;
        let mut silence = run("aplay", &card, card.outputs)
            .arg("/dev/zero")
            .stdout(Stdio::null())
            .spawn()
            .map_err(|error| why(&error))?;
        // The pedal has to get some of it first. Otherwise the other one can give up.
        thread::sleep(Duration::from_millis(300));
        let started = run("arecord", &card, card.channels)
            .stdout(Stdio::piped())
            .spawn();
        let (sound, problem) = match started {
            Ok(mut started) => {
                let sound = started.stdout.take();
                *lock(&place) = Some(started);
                (sound, NO_SOUND)
            }
            Err(error) => (None, why(&error)),
        };
        let Some(sound) = sound else {
            stop(&mut silence);
            return Err(problem);
        };
        Ok(Self {
            bytes: vec![0; card.channels * SAMPLE * PIECE],
            card,
            silence,
            program: place,
            sound,
        })
    }

    /// Wait for the next piece, as it comes: a sample of each channel, and so on.
    pub(crate) fn read(&mut self) -> Result<&[u8], &'static str> {
        self.sound
            .read_exact(&mut self.bytes)
            .map_err(|_| NO_SOUND)?;
        Ok(&self.bytes)
    }

    /// How many channels there are in it.
    pub(crate) fn channels(&self) -> usize {
        self.card.channels
    }
}

impl Source for Recorder {
    fn next(&mut self) -> Result<(Vec<f32>, bool), &'static str> {
        self.read()?;
        let frames = || self.bytes.chunks_exact(self.card.channels * SAMPLE);
        let is_silent =
            frames().all(|frame| SOUND.iter().all(|&c| sample(frame, c).abs() < SILENT));
        Ok((
            frames().map(|frame| sample(frame, DRY)).collect(),
            is_silent,
        ))
    }

    fn switch_tuner(&mut self) -> bool {
        Command::new("amidi")
            .arg(format!("--port=hw:{},0,0", self.card.number))
            .arg(format!("--send-hex={SWITCH_TUNER}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(mut program) = lock(&self.program).take() {
            stop(&mut program);
        }
        stop(&mut self.silence);
    }
}

fn why(error: &std::io::Error) -> &'static str {
    match error.kind() {
        ErrorKind::NotFound => NO_PROGRAM,
        _ => NO_PEDAL,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_guitars_channel_counts() {
        let mut frame = vec![0; 8 * SAMPLE];
        frame[DRY * SAMPLE..][..SAMPLE].copy_from_slice(&(i32::MAX / 2 + 1).to_le_bytes());
        assert_eq!(sample(&frame, DRY), 0.5);
        assert_eq!(sample(&frame, 0), 0.0);
        frame[DRY * SAMPLE..][..SAMPLE].copy_from_slice(&i32::MIN.to_le_bytes());
        assert_eq!(sample(&frame, DRY), -1.0);
    }

    #[test]
    fn it_listens_only_while_somebody_has_it_open() {
        let tuner = Tuner::pretend(true);
        let is_on = || tuner.news.lock().unwrap().is_some();
        assert!(!is_on());
        let (one, other) = (tuner.listen(), tuner.listen());
        drop(one);
        thread::sleep(Duration::from_millis(100));
        assert!(is_on(), "somebody still has it open");
        drop(other);
        for _ in 0..100 {
            if !is_on() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("it went on listening");
    }

    /// Wait until this is so, for two seconds at most.
    fn wait_for(what: &str, is_so: impl Fn() -> bool) {
        for _ in 0..100 {
            if is_so() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("never happened: {what}");
    }

    #[test]
    fn it_mutes_only_if_it_may_and_is_heard_again_when_it_stops() {
        for may_mute in [true, false] {
            let tuner = Tuner::pretend(may_mute);
            let news = tuner.listen();
            tuner.mute(true);
            let is_muted = || news.borrow().mute == Mute::On;
            if may_mute {
                wait_for("it is muted", is_muted);
            } else {
                thread::sleep(Duration::from_millis(200));
                assert!(!is_muted());
            }
            tuner.stop();
            assert!(
                tuner.at_work.try_lock().is_ok(),
                "it has let go of the pedal"
            );
            assert!(!tuner.is_mute_wanted.load(Ordering::Relaxed));
        }
    }

    /// A pedal that is unplugged after a while.
    struct Unplugged {
        left: usize,
        switched: usize,
        /// Does not get the command so many times.
        deaf: usize,
    }

    impl Source for Unplugged {
        fn next(&mut self) -> Result<(Vec<f32>, bool), &'static str> {
            self.left = self.left.checked_sub(1).ok_or(NO_SOUND)?;
            Ok((vec![], self.switched == 1))
        }

        fn switch_tuner(&mut self) -> bool {
            if self.switched == 1 && self.deaf > 0 {
                self.deaf -= 1;
                return false;
            }
            self.switched += 1;
            true
        }
    }

    #[test]
    fn it_is_not_left_muted_after_a_problem() {
        for deaf in [0, 2] {
            let tuner = Tuner::pretend(true);
            tuner.is_mute_wanted.store(true, Ordering::Relaxed);
            let (sender, _receiver) = watch::channel(Heard::default());
            let (left, switched) = (60, 0);
            let mut pedal = Unplugged {
                left,
                switched,
                deaf,
            };
            assert_eq!(tuner.hear(&sender, &mut pedal), Err(NO_SOUND));
            assert_eq!(pedal.switched, 2);
        }
    }

    #[test]
    fn a_wish_is_only_for_as_long_as_somebody_listens() {
        let tuner = Tuner::pretend(true);
        let is_wanted = || tuner.is_mute_wanted.load(Ordering::Relaxed);
        tuner.mute(true);
        assert!(!is_wanted(), "nobody listens");
        let news = tuner.listen();
        tuner.mute(true);
        assert!(is_wanted());
        tuner.end(&watch::channel(Heard::default()).0);
        assert!(is_wanted(), "the problem was that of those before");
        let sender = lock(&tuner.news).clone().unwrap();
        tuner.end(&sender);
        assert!(!is_wanted(), "there was a problem");
        tuner.mute(true);
        assert!(!is_wanted(), "it came too late");
        drop(news);
    }

    #[test]
    #[cfg(windows)]
    fn without_a_pedal_it_says_so_and_can_be_opened_again() {
        let tuner = Tuner::of_the_pedal(true);
        for _ in 0..2 {
            let mut news = tuner.listen();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap();
            let heard = runtime.block_on(async {
                news.wait_for(|heard| heard.problem.is_some())
                    .await
                    .unwrap()
                    .clone()
            });
            assert_eq!(heard.problem, Some(NO_PEDAL));
        }
    }
}
