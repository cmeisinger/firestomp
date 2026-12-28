//! How much of the processor and the memory the app and the whole computer use, for the last day, and everything else
//! that the computer tells about itself now. Only Linux tells, in the files below `/proc` and `/sys`.

mod kept;
mod linux;
mod resources;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::routing::get;
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use tokio::task::spawn_blocking;
use tokio::time::{MissedTickBehavior, interval};

use self::kept::Kept;
use self::linux::Files;
use self::resources::{Resources, Told};
use crate::log;

/// The file with the last day, beside the others that the app keeps.
pub const FILE: &str = "usage.json";
/// How often it is measured.
const EVERY: Duration = Duration::from_mins(1);
/// How many of those there are in a day. In memory they take about 50 kB.
const IN_A_DAY: usize = 24 * 60;
/// After so many the file is written again. That is every 15 minutes, to spare the memory card.
const BETWEEN_WRITES: usize = 15;

/// What was used in one minute: in percent of all cores together, on average, and in MB, at its end.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Row", into = "Row")]
struct Used {
    app_busy: f32,
    all_busy: f32,
    app_memory: f32,
    all_memory: f32,
    /// In degrees Celsius, if the computer tells.
    temperature: Option<f32>,
}

/// In this order the page and the file have it. With names it would be three times as long.
type Row = (f32, f32, f32, f32, Option<f32>);

impl From<Row> for Used {
    fn from((app_busy, all_busy, app_memory, all_memory, temperature): Row) -> Self {
        Self {
            app_busy,
            all_busy,
            app_memory,
            all_memory,
            temperature,
        }
    }
}

impl From<Used> for Row {
    fn from(used: Used) -> Self {
        (
            used.app_busy,
            used.all_busy,
            used.app_memory,
            used.all_memory,
            used.temperature,
        )
    }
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
    /// The oldest first, each after how many seconds ago it was. `None` where the computer does not tell.
    samples: Option<Vec<(u64, Used)>>,
}

/// The last day. Clones share it.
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
    /// Held while the file is written, so that nothing older comes after something newer.
    writing: Mutex<()>,
    /// From before the app was started.
    before: Kept,
    begun: Instant,
    samples: Mutex<VecDeque<(Instant, Used)>>,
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
        let begun = Instant::now();
        let inner = Inner {
            before: file.as_deref().map(Kept::load).unwrap_or_default(),
            computer,
            resources: Resources::new(root, home, begun),
            files,
            file,
            writing: Mutex::default(),
            begun,
            samples: Mutex::default(),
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
                self.inner.add(begun, used);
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

    /// Write it to its file, if it has one. Also for just before the program ends.
    pub fn write(&self) {
        let inner = &*self.inner;
        let Some(file) = &inner.file else {
            return;
        };
        let _writing = lock(&inner.writing);
        let mine = inner.since_begun();
        // Nothing new would only wear the memory card.
        if mine.is_empty() {
            return;
        }
        if let Err(error) = inner
            .before
            .keep_with(&mine, file, clock(), inner.begun.elapsed())
        {
            log::warn(format_args!(
                "How much of the computer was in use could not be kept: {error}"
            ));
        }
    }

    fn answer(&self) -> Answer {
        let inner = &*self.inner;
        let Some(computer) = inner.computer else {
            return Answer::default();
        };
        let mut samples = inner.before.until(clock(), inner.begun.elapsed());
        samples.extend(inner.since_begun());
        Answer {
            cores: computer.cores,
            memory: tenths(computer.memory),
            with_helpers: computer.with_helpers,
            samples: Some(samples),
        }
    }
}

impl Inner {
    fn add(&self, at: Instant, used: Used) {
        let mut samples = lock(&self.samples);
        if samples.len() == IN_A_DAY {
            samples.pop_front();
        }
        samples.push_back((at, used));
    }

    /// What was measured since the app was started, each after how many seconds ago that was. This does not need to
    /// know the time of day, which a Raspberry Pi has to ask the network for.
    fn since_begun(&self) -> Vec<(u64, Used)> {
        let samples = lock(&self.samples);
        let told = samples.iter();
        told.map(|(at, used)| (at.elapsed().as_secs(), *used))
            .collect()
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
        .route("/usage", get(told))
        .route("/resources", get(resources))
}

async fn told(usage: Option<Extension<Usage>>) -> Json<Answer> {
    Json(usage.map_or_else(Answer::default, |Extension(usage)| usage.answer()))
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
        assert!(usage.answer().samples.is_none());
        assert!(usage.inner.resources.look().is_none());
        usage.write();
        assert!(!nowhere.exists());
    }

    #[test]
    fn only_the_last_day_is_there() {
        let pretend = Pretend::new("day");
        let usage = Usage::new(&pretend.0, &pretend.0, false);
        for number in 0..IN_A_DAY + 5 {
            usage.inner.add(Instant::now(), used(number as f32));
        }
        let samples = usage.answer().samples.unwrap();
        assert_eq!(samples.len(), IN_A_DAY);
        assert_eq!(samples[0], (0, used(5.0)));
    }

    #[test]
    fn it_goes_on_after_a_restart() {
        let pretend = Pretend::new("restart");
        let first = Usage::new(&pretend.0, &pretend.0, true);
        first.write();
        assert!(!pretend.0.join(FILE).exists(), "there is nothing yet");
        let a_while_ago = Instant::now()
            .checked_sub(Duration::from_secs(100))
            .unwrap();
        first.inner.add(a_while_ago, used(1.0));
        first.write();
        let second = Usage::new(&pretend.0, &pretend.0, true);
        second.inner.add(Instant::now(), used(2.0));
        second.write();
        let third = Usage::new(&pretend.0, &pretend.0, true);
        let samples = third.answer().samples.unwrap();
        let busy: Vec<_> = samples.iter().map(|(_, used)| used.app_busy).collect();
        assert_eq!(busy, [1.0, 2.0]);
        assert!((100..105).contains(&samples[0].0), "{samples:?}");
        assert!(!pretend.0.join("usage.new").exists());
        // Only for as long as it runs.
        let other = Usage::new(&pretend.0, &pretend.0, false);
        assert_eq!(other.answer().samples.unwrap(), []);
    }

    #[test]
    fn a_sample_is_a_short_line() {
        let line = serde_json::to_string(&(60, used(1.0))).unwrap();
        assert_eq!(line, "[60,[1.0,4.0,12.3,200.0,51.5]]");
    }
}
