//! How much of the processor and the memory the app and the whole computer use, for the last month, and everything
//! else that the computer tells about itself now. Only Linux tells, in the files below `/proc` and `/sys`.

mod linux;
mod resources;
mod rings;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::Path as InPath;
use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::Serialize;
use tokio::task::spawn_blocking;
use tokio::time::{MissedTickBehavior, interval};

use self::linux::Files;
pub(crate) use self::resources::free_room;
use self::resources::{Resources, Told};
use self::rings::{Rings, Sample, Span};
use crate::log;

/// The file with all of it, beside the others that the app keeps.
pub const FILE: &str = "usage.dat";
/// How often it is measured.
const EVERY: Duration = Duration::from_mins(1);
/// After so many they are written to the file. That is every 15 minutes, to spare the memory card.
const BETWEEN_WRITES: usize = 15;

/// What was used in one minute: in percent of all cores together, on average, and in MB, at its end.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Used {
    app_busy: f32,
    all_busy: f32,
    app_memory: f32,
    all_memory: f32,
    /// In degrees Celsius, if the computer tells.
    temperature: Option<f32>,
}

/// What does not change while the app runs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Computer {
    cores: usize,
    /// In MB.
    memory: f32,
    /// Whether the programs that the app starts are counted with it, such as `aplay`.
    with_helpers: bool,
}

/// What the page gets.
#[derive(Default, Serialize)]
struct Answer {
    cores: usize,
    memory: f32,
    with_helpers: bool,
    /// The last minute, however far back the samples go.
    now: Option<Sample>,
    /// The oldest first. `None` where the computer does not tell.
    samples: Option<Vec<Sample>>,
}

/// The last month. Clones share it.
#[derive(Clone)]
pub struct Usage {
    inner: Arc<Inner>,
}

struct Inner {
    computer: Option<Computer>,
    files: Files,
    resources: Resources,
    /// Where it is kept. `None` keeps it only until the program ends.
    file: Option<PathBuf>,
    /// Held while the file is written, so that nothing older comes after something newer. Whether all from before is in
    /// the file, so that only what is new has to be written.
    writing: Mutex<bool>,
    history: Mutex<History>,
}

struct History {
    rings: Rings,
    /// What is not in the rings yet. Its time of day is only looked up then: a Raspberry Pi has to ask the network for
    /// it, and begins with an old one.
    waiting: Vec<(Instant, Used)>,
}

impl History {
    fn waiting_at(&self, clock: u64) -> Vec<(u64, Used)> {
        let waiting = self.waiting.iter();
        waiting
            .map(|(at, used)| (clock.saturating_sub(at.elapsed().as_secs()), *used))
            .collect()
    }
}

impl Usage {
    /// Measure from now on, for as long as the program runs, and keep it in this folder if `keeps` says so. Where the
    /// computer does not tell, this does nothing.
    pub fn of_this_computer(home: &Path, keeps: bool) -> Self {
        let usage = Self::new(Path::new("/"), home, keeps);
        if usage.inner.computer.is_some() {
            tokio::spawn(usage.clone().measure());
        }
        usage
    }

    /// `root` is `/`, but for tests.
    fn new(root: &Path, home: &Path, keeps: bool) -> Self {
        let files = Files::below(root);
        let computer = files.computer();
        let file = (keeps && computer.is_some()).then(|| home.join(FILE));
        let before = file.as_deref().and_then(|file| {
            // Nothing is lost that matters. It only begins anew.
            Rings::load(file).unwrap_or_else(|problem| {
                log::warn(format_args!(
                    "How much of the computer was in use before is not known: {problem}"
                ));
                None
            })
        });
        let inner = Inner {
            computer,
            resources: Resources::new(root, home, Instant::now()),
            files,
            file,
            writing: Mutex::new(before.is_some()),
            history: Mutex::new(History {
                rings: before.unwrap_or_default(),
                waiting: vec![],
            }),
        };
        Self {
            inner: Arc::new(inner),
        }
    }

    async fn measure(self) {
        let mut clock = interval(EVERY);
        clock.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let (mut last, mut unwritten) = (None, 0);
        loop {
            clock.tick().await;
            let begun = Instant::now();
            // None of this is on a disk, so it is quicker to read it here than to have another thread do it.
            let Some(now) = self.inner.files.counts() else {
                continue;
            };
            if let Some(last) = last.replace(now) {
                let used = now.since(last);
                lock(&self.inner.history).waiting.push((begun, used));
                unwritten += 1;
            }
            log::debug(format_args!(
                "Measured the processor and the memory in {} µs",
                begun.elapsed().as_micros()
            ));
            if unwritten == BETWEEN_WRITES {
                unwritten = 0;
                let usage = self.clone();
                let _ = spawn_blocking(move || usage.write()).await;
            }
        }
    }

    /// Put what is new into its place, also in the file if there is one. Also for just before the program ends.
    pub fn write(&self) {
        let inner = &*self.inner;
        let mut is_all_there = lock(&inner.writing);
        let (changed, rings) = {
            let mut history = lock(&inner.history);
            let samples = history.waiting_at(clock());
            // Nothing new would only wear the memory card.
            if samples.is_empty() {
                return;
            }
            history.waiting.clear();
            (history.rings.add(&samples), history.rings.clone())
        };
        let Some(file) = &inner.file else {
            return;
        };
        let mut kept = Err(std::io::ErrorKind::NotFound.into());
        if *is_all_there {
            kept = rings.keep_these(&changed, file);
        }
        if let Err(error) = kept.or_else(|_| rings.keep_all(file)) {
            *is_all_there = false;
            log::warn(format_args!(
                "How much of the computer was in use could not be kept: {error}"
            ));
        } else {
            *is_all_there = true;
        }
    }

    fn answer(&self, span: Span) -> Answer {
        let inner = &*self.inner;
        let Some(computer) = inner.computer else {
            return Answer::default();
        };
        let clock = clock();
        let rings = {
            let history = lock(&inner.history);
            let mut rings = history.rings.clone();
            rings.add(&history.waiting_at(clock));
            rings
        };
        Answer {
            cores: computer.cores,
            memory: tenths(computer.memory),
            with_helpers: computer.with_helpers,
            now: rings.told(Span::Day, clock).pop(),
            samples: Some(rings.told(span, clock)),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The time of day, in seconds since 1970.
fn clock() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |time| time.as_secs())
}

/// More digits would only make the answer longer.
fn tenths(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

/// Says what was used, and what the whole computer has, for the page about it.
pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/usage/{span}", get(told))
        .route("/resources", get(resources))
}

async fn told(InPath(span): InPath<Span>, usage: Option<Extension<Usage>>) -> Json<Answer> {
    Json(usage.map_or_else(Answer::default, |Extension(usage)| usage.answer(span)))
}

/// Everything about the computer now. `null` where it does not tell.
async fn resources(usage: Option<Extension<Usage>>) -> Json<Option<Told>> {
    let Some(Extension(usage)) = usage else {
        return Json(None);
    };
    // It waits a moment, to see how much there is of something in that time.
    let told = spawn_blocking(move || usage.inner.resources.look()).await;
    Json(told.ok().flatten())
}

#[cfg(test)]
mod tests {
    use super::linux::pretend::Pretend;
    use super::*;

    pub(super) fn used(app_busy: f32) -> Used {
        Used {
            app_busy,
            all_busy: 4.0,
            app_memory: 12.3,
            all_memory: 200.0,
            temperature: Some(51.5),
        }
    }

    #[test]
    fn a_computer_that_does_not_tell_has_no_samples() {
        let nowhere = std::env::temp_dir().join("firewalker-usage-nowhere");
        let usage = Usage::new(&nowhere, &nowhere, true);
        assert!(usage.answer(Span::Day).samples.is_none());
        assert!(usage.inner.resources.look().is_none());
        usage.write();
        assert!(!nowhere.exists());
    }

    fn measured(usage: &Usage, seconds_ago: u64, app_busy: f32) {
        let at = Instant::now().checked_sub(Duration::from_secs(seconds_ago));
        let mut history = lock(&usage.inner.history);
        history.waiting.push((at.unwrap(), used(app_busy)));
    }

    fn busy(usage: &Usage, span: Span) -> Vec<f32> {
        let samples = usage.answer(span).samples.unwrap().into_iter();
        samples.map(|sample| sample.average.app_busy).collect()
    }

    #[test]
    fn the_last_minute_is_there_at_once() {
        let pretend = Pretend::new("now");
        let usage = Usage::new(&pretend.0, &pretend.0, false);
        assert_eq!(usage.answer(Span::Month).now, None);
        measured(&usage, 100, 1.0);
        measured(&usage, 0, 2.0);
        for _ in 0..2 {
            for span in [Span::Day, Span::Week, Span::Month] {
                let now = usage.answer(span).now.unwrap();
                assert_eq!((now.average, now.highest), (used(2.0), None));
                assert!(now.ago < 5);
            }
            assert_eq!(busy(&usage, Span::Day), [1.0, 2.0]);
            // And after it has got its place.
            usage.write();
        }
        assert!(!pretend.0.join(FILE).exists());
    }

    #[test]
    fn it_goes_on_after_a_restart() {
        let pretend = Pretend::new("restart");
        let file = pretend.0.join(FILE);
        let first = Usage::new(&pretend.0, &pretend.0, true);
        first.write();
        assert!(!file.exists(), "there is nothing yet");
        measured(&first, 200, 1.0);
        first.write();
        measured(&first, 100, 2.0);
        first.write();
        let second = Usage::new(&pretend.0, &pretend.0, true);
        measured(&second, 0, 3.0);
        second.write();
        // Somebody takes the file away. Then all of it is written again.
        std::fs::remove_file(&file).unwrap();
        second.write();
        assert!(!file.exists(), "there is nothing new");
        measured(&second, 0, 4.0);
        second.write();
        let third = Usage::new(&pretend.0, &pretend.0, true);
        assert!(busy(&third, Span::Day).starts_with(&[1.0, 2.0]));
        assert!(busy(&third, Span::Day).ends_with(&[4.0]));
        assert!(!pretend.0.join("usage.new").exists());
        // A broken one is replaced.
        std::fs::write(&file, "broken").unwrap();
        let fourth = Usage::new(&pretend.0, &pretend.0, true);
        assert_eq!(busy(&fourth, Span::Day), [0.0; 0]);
        measured(&fourth, 0, 5.0);
        fourth.write();
        let fifth = Usage::new(&pretend.0, &pretend.0, true);
        assert_eq!(busy(&fifth, Span::Day), [5.0]);
    }

    /// The tests of the app draw the same file, so that both sides mean the same.
    #[test]
    fn the_answer_is_what_the_page_expects() {
        let sample = |ago, highest| Sample {
            ago,
            average: used(1.0),
            highest,
        };
        let cold = Sample {
            average: Used {
                temperature: None,
                ..used(0.04)
            },
            ..sample(3000, None)
        };
        let answer = |samples| Answer {
            cores: 4,
            memory: 906.0,
            with_helpers: true,
            now: Some(sample(60, None)),
            samples: Some(samples),
        };
        let told = std::collections::BTreeMap::from([
            ("day", answer(vec![cold, sample(60, None)])),
            (
                "week",
                answer(vec![
                    sample(7200, Some(used(9.0))),
                    sample(60, Some(used(2.0))),
                ]),
            ),
        ]);
        let told = serde_json::to_string(&told).unwrap();
        let read = |text| serde_json::from_str::<serde_json::Value>(text).unwrap();
        assert_eq!(
            read(&told),
            read(include_str!("../../tests/app/usage.json"))
        );
    }
}
