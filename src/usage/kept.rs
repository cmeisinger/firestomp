//! The last day in a file, so that it goes on after the app or the computer was started again.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Used;
use crate::log;
use crate::notes::{keep, read_kept};

/// What the numbers in the file mean. One with another number is not read.
const VERSION: u32 = 1;
/// In seconds.
const DAY: u64 = 24 * 60 * 60;
/// Far more than a day needs, in bytes, so this is not one of ours.
const MOST: u64 = 1024 * 1024;
/// How long the clock may take to be right. A Raspberry Pi has none that goes on while it is off, so it begins with an
/// old time, until the network tells it.
const UNTIL_CLOCK_IS_RIGHT: Duration = Duration::from_hours(1);

#[derive(Serialize, Deserialize)]
struct Contents {
    version: u32,
    /// Each with when it was, in seconds since 1970.
    samples: Vec<(u64, Used)>,
}

/// What was in the file when the app was started, the oldest first.
#[derive(Default)]
pub(super) struct Kept(Vec<(u64, Used)>);

impl Kept {
    /// If the file is missing or broken, nothing is lost that matters. Then it only begins anew.
    pub(super) fn load(file: &Path) -> Self {
        let mut samples = Self::read(file).unwrap_or_else(|problem| {
            log::warn(format_args!(
                "How much of the computer was in use before is not known: {problem}"
            ));
            vec![]
        });
        samples.retain(|(_, used)| used.is_possible());
        samples.sort_by_key(|(time, _)| *time);
        Self(samples)
    }

    fn read(file: &Path) -> Result<Vec<(u64, Used)>, String> {
        if std::fs::metadata(file).is_ok_and(|about| about.len() > MOST) {
            return Err(format!("{} is too long", file.display()));
        }
        match read_kept::<Contents>(file)? {
            None => Ok(vec![]),
            Some(contents) if contents.version == VERSION => Ok(contents.samples),
            Some(_) => Err(format!("{} is from another version", file.display())),
        }
    }

    /// The last day of them, each with how many seconds ago it was. `clock` is the time of day, and `running` how long
    /// the app has been. If one seems to be from after the app was started, the clock is wrong, or was wrong then.
    pub(super) fn until(&self, clock: u64, running: Duration) -> Vec<(u64, Used)> {
        let begun = clock.saturating_sub(running.as_secs());
        let past = self.0.iter().filter(|(time, _)| *time <= begun);
        past.map(|(time, used)| (clock - time, *used))
            .filter(|(ago, _)| *ago <= DAY)
            .collect()
    }

    /// Write them to the file, together with `mine`, those since. Some that seem to be from the future stay for as long
    /// as the clock may still be wrong.
    pub(super) fn keep_with(
        &self,
        mine: &[(u64, Used)],
        file: &Path,
        clock: u64,
        running: Duration,
    ) -> std::io::Result<()> {
        let begun = clock.saturating_sub(running.as_secs());
        let may_be_wrong = running < UNTIL_CLOCK_IS_RIGHT;
        let before = self.0.iter().copied().filter(|(time, _)| {
            time.saturating_add(DAY) >= clock && (*time <= begun || may_be_wrong)
        });
        let since = mine
            .iter()
            .map(|(ago, used)| (clock.saturating_sub(*ago), *used));
        let samples = before.chain(since).collect();
        let version = VERSION;
        keep(file, &Contents { version, samples })
    }
}

impl Used {
    /// Whether it can be drawn. Somebody may have changed the file.
    fn is_possible(&self) -> bool {
        let memory = 0.0..1e9;
        (0.0..=100.0).contains(&self.app_busy)
            && (0.0..=100.0).contains(&self.all_busy)
            && memory.contains(&self.app_memory)
            && memory.contains(&self.all_memory)
            && self.temperature.is_none_or(|degrees| degrees.abs() < 200.0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::used;
    use super::*;

    const NOON: u64 = 1_800_000_000;
    const MINUTE: Duration = Duration::from_mins(1);

    /// A file of its own that goes away in the end.
    struct File(std::path::PathBuf);

    impl File {
        fn new(name: &str) -> Self {
            let name = format!("firewalker-kept-{name}-{}.json", std::process::id());
            Self(std::env::temp_dir().join(name))
        }

        fn times(&self) -> Vec<u64> {
            let kept = Kept::load(&self.0);
            kept.0.iter().map(|(time, _)| *time).collect()
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn ago(kept: &Kept, clock: u64, running: Duration) -> Vec<u64> {
        let samples = kept.until(clock, running);
        samples.iter().map(|(ago, _)| *ago).collect()
    }

    #[test]
    fn a_file_that_cannot_be_used_only_means_to_begin_anew() {
        let file = File::new("broken");
        assert_eq!(Kept::read(&file.0), Ok(vec![]), "it is not there");
        let long = " ".repeat(MOST as usize + 1);
        let other = r#"{"version":2,"samples":[]}"#;
        for broken in ["", "{", "[]", other, &long] {
            std::fs::write(&file.0, broken).unwrap();
            assert!(Kept::read(&file.0).is_err());
            assert_eq!(file.times(), [0; 0]);
        }
        // Single ones that cannot be.
        let odd = r#"{"version":1,"samples":[
            [5,[1,2,3,4,null]],[4,[-1,2,3,4,5]],[3,[1,200,3,4,5]],[2,[1,2,3,1e39,5]]]}"#;
        std::fs::write(&file.0, odd).unwrap();
        assert_eq!(file.times(), [5]);
    }

    #[test]
    fn it_is_about_the_last_day() {
        let kept = Kept(vec![
            (NOON - DAY - 1, used(1.0)),
            (NOON - 7200, used(2.0)),
            (NOON - 60, used(3.0)),
        ]);
        assert_eq!(ago(&kept, NOON, Duration::ZERO), [7200, 60]);
        let file = File::new("day");
        kept.keep_with(&[(0, used(4.0))], &file.0, NOON, Duration::ZERO)
            .unwrap();
        assert_eq!(file.times(), [NOON - 7200, NOON - 60, NOON]);
    }

    #[test]
    fn a_clock_that_is_behind_at_first_loses_nothing() {
        let kept = Kept(vec![(NOON - 7200, used(1.0)), (NOON - 3600, used(2.0))]);
        // The Pi thinks that it is some time between the two, and has measured for a minute.
        let wrong = NOON - 5000;
        assert_eq!(ago(&kept, wrong, MINUTE), [2200]);
        let file = File::new("behind");
        kept.keep_with(&[(0, used(3.0))], &file.0, wrong, MINUTE)
            .unwrap();
        assert_eq!(file.times(), [NOON - 7200, wrong, NOON - 3600]);
        // Then the network tells the time, and what was measured before that gets its right place, too.
        assert_eq!(ago(&kept, NOON, MINUTE * 2), [7200, 3600]);
        kept.keep_with(&[(60, used(3.0))], &file.0, NOON, MINUTE * 2)
            .unwrap();
        assert_eq!(file.times(), [NOON - 7200, NOON - 3600, NOON - 60]);
    }

    #[test]
    fn what_seems_to_be_from_the_future_does_not_stay_forever() {
        let kept = Kept(vec![(NOON - 7200, used(1.0)), (u64::MAX, used(2.0))]);
        assert_eq!(ago(&kept, NOON, MINUTE), [7200]);
        let file = File::new("future");
        kept.keep_with(&[], &file.0, NOON, MINUTE * 61).unwrap();
        assert_eq!(file.times(), [NOON - 7200]);
    }
}
