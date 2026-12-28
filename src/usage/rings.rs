//! What was used in the last day, week and month, in a file that never grows. Each of the three is a ring: what is new
//! takes the place of what is oldest. Only those few places are written, so the memory card has little to do.

use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, Seek, SeekFrom, Write};
use std::path::Path;

use serde::Deserialize;
use serde::ser::{Serialize, SerializeSeq, Serializer};

use super::{Used, tenths};

/// How the file begins. The last digit goes up when what follows means something else.
const MARK: &[u8; 8] = b"FWUSAGE1";
const VALUES: usize = 5;
/// In bytes: when it was, the average of each value, and the highest of each.
const ROW: usize = 4 + 2 * 4 * VALUES;
const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;

/// How far back somebody wants to look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Span {
    Day,
    Week,
    Month,
}

impl Span {
    /// How much time is in one place of its ring, in seconds.
    const fn step(self) -> u64 {
        match self {
            Self::Day => 60,
            Self::Week => 10 * 60,
            Self::Month => HOUR,
        }
    }

    const fn length(self) -> u64 {
        match self {
            Self::Day => DAY,
            Self::Week => 7 * DAY,
            Self::Month => 30 * DAY,
        }
    }

    const fn places(self) -> usize {
        (self.length() / self.step()) as usize
    }

    /// Where its ring begins. They come one after the other.
    const fn first(self) -> usize {
        match self {
            Self::Day => 0,
            Self::Week => Self::Day.places(),
            Self::Month => Self::Week.first() + Self::Week.places(),
        }
    }

    /// Where something from this time belongs. The same place comes up again after the whole length.
    const fn place(self, time: u64) -> usize {
        self.first() + (time / self.step()) as usize % self.places()
    }
}

const PLACES: usize = Span::Month.first() + Span::Month.places();
const SIZE: usize = MARK.len() + PLACES * ROW;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    /// When the last of what is in it was measured, in seconds since 1970.
    time: u64,
    average: Used,
    highest: Used,
}

/// One point of a line, as the page gets it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sample {
    /// In seconds.
    pub(super) ago: u64,
    pub(super) average: Used,
    /// Only where there is more than one minute in it.
    pub(super) highest: Option<Used>,
}

impl Serialize for Sample {
    /// All in one row. With names it would be three times as long.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut row = serializer.serialize_seq(None)?;
        row.serialize_element(&self.ago)?;
        for used in [Some(self.average), self.highest].into_iter().flatten() {
            for value in values(used) {
                row.serialize_element(&value.map(tenths))?;
            }
        }
        row.end()
    }
}

#[derive(Clone)]
pub(super) struct Rings(Vec<Option<Row>>);

impl Default for Rings {
    fn default() -> Self {
        Self(vec![None; PLACES])
    }
}

impl Rings {
    /// `None` if there is no file yet.
    pub(super) fn load(file: &Path) -> Result<Option<Self>, String> {
        let wrong = |problem: &str| format!("{}: {problem}", file.display());
        match std::fs::metadata(file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(wrong(&error.to_string())),
            Ok(about) if about.len() != SIZE as u64 => return Err(wrong("it has another length")),
            Ok(_) => {}
        }
        let bytes = std::fs::read(file).map_err(|error| wrong(&error.to_string()))?;
        let rows = bytes
            .strip_prefix(MARK)
            .ok_or_else(|| wrong("it is from another version"))?;
        let mut rows: Vec<_> = rows.as_chunks().0.iter().map(Row::from_bytes).collect();
        rows.resize(PLACES, None);
        Ok(Some(Self(rows)))
    }

    /// Put in what was measured, each with its time in seconds since 1970. Gives the places that have changed.
    pub(super) fn add(&mut self, samples: &[(u64, Used)]) -> BTreeSet<usize> {
        let mut changed = BTreeSet::new();
        for &(time, used) in samples {
            let place = Span::Day.place(time);
            self.0[place] = Some(Row {
                time,
                average: used,
                highest: used,
            });
            changed.insert(place);
        }
        for span in [Span::Week, Span::Month] {
            for &(time, _) in samples {
                let place = span.place(time);
                if changed.insert(place) {
                    self.0[place] = self.sum_up(time / span.step(), span.step());
                }
            }
        }
        changed
    }

    /// All the minutes in one step together. They are always all there: the ring of the day has far more of them.
    fn sum_up(&self, number: u64, step: u64) -> Option<Row> {
        let minutes = self.0[..Span::Day.places()].iter().flatten();
        let minutes: Vec<_> = minutes.filter(|row| row.time / step == number).collect();
        let time = minutes.iter().map(|row| row.time).max()?;
        let of_all = |sum_up: fn(&[f32]) -> f32| {
            used(std::array::from_fn(|i| {
                let known: Vec<f32> = minutes
                    .iter()
                    .filter_map(|row| values(row.average)[i])
                    .collect();
                (!known.is_empty()).then(|| sum_up(&known))
            }))
        };
        Some(Row {
            time,
            average: of_all(|known| known.iter().sum::<f32>() / known.len() as f32)?,
            highest: of_all(|known| known.iter().copied().fold(f32::MIN, f32::max))?,
        })
    }

    /// The oldest first. What seems to be from after `clock` is left out: a Raspberry Pi has no clock that goes on
    /// while it is off, so it begins with an old time, until the network tells it.
    pub(super) fn told(&self, span: Span, clock: u64) -> Vec<Sample> {
        let rows = &self.0[span.first()..span.first() + span.places()];
        let mut samples: Vec<_> = rows
            .iter()
            .flatten()
            .filter(|row| row.time <= clock && clock - row.time < span.length())
            .map(|row| Sample {
                ago: clock - row.time,
                average: row.average,
                highest: (span != Span::Day).then_some(row.highest),
            })
            .collect();
        samples.sort_by_key(|sample| std::cmp::Reverse(sample.ago));
        samples
    }

    /// Write all of it. It is swapped in whole, so that losing power cannot leave half of it.
    pub(super) fn keep_all(&self, file: &Path) -> std::io::Result<()> {
        let new = file.with_extension("new");
        let mut bytes = Vec::with_capacity(SIZE);
        bytes.extend(MARK);
        for row in &self.0 {
            bytes.extend(Row::to_bytes(row.as_ref()));
        }
        std::fs::write(&new, bytes).and_then(|()| std::fs::rename(&new, file))
    }

    /// Write only these places. Losing power can spoil them, but not the others.
    pub(super) fn keep_these(&self, places: &BTreeSet<usize>, file: &Path) -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).open(file)?;
        if file.metadata()?.len() != SIZE as u64 {
            return Err(Error::from(ErrorKind::InvalidData));
        }
        for &place in places {
            file.seek(SeekFrom::Start((MARK.len() + place * ROW) as u64))?;
            file.write_all(&Row::to_bytes(self.0[place].as_ref()))?;
        }
        Ok(())
    }
}

impl Row {
    /// An empty place is all zeros. A value that is not known is not a number.
    fn to_bytes(row: Option<&Self>) -> [u8; ROW] {
        let mut bytes = [0; ROW];
        if let Some(row) = row {
            let time = u32::try_from(row.time).unwrap_or_default();
            bytes[..4].copy_from_slice(&time.to_le_bytes());
            let all = values(row.average).into_iter().chain(values(row.highest));
            for (place, value) in bytes[4..].as_chunks_mut().0.iter_mut().zip(all) {
                *place = value.unwrap_or(f32::NAN).to_le_bytes();
            }
        }
        bytes
    }

    /// `None` if it is empty, or cannot be: something may have gone wrong with the file.
    fn from_bytes(bytes: &[u8; ROW]) -> Option<Self> {
        let four = |i: usize| bytes[i * 4..].first_chunk::<4>().copied();
        let time = u32::from_le_bytes(four(0)?).into();
        let value = |i| four(i).map(f32::from_le_bytes).filter(|v| !v.is_nan());
        let row = Self {
            time,
            average: used(std::array::from_fn(|i| value(1 + i)))?,
            highest: used(std::array::from_fn(|i| value(1 + VALUES + i)))?,
        };
        (time > 0 && row.average.is_possible() && row.highest.is_possible()).then_some(row)
    }
}

/// In this order the file and the page have them.
fn values(used: Used) -> [Option<f32>; VALUES] {
    [
        Some(used.app_busy),
        Some(used.all_busy),
        Some(used.app_memory),
        Some(used.all_memory),
        used.temperature,
    ]
}

/// The other way round. Only the temperature may be missing.
fn used(values: [Option<f32>; VALUES]) -> Option<Used> {
    let [app_busy, all_busy, app_memory, all_memory, temperature] = values;
    Some(Used {
        app_busy: app_busy?,
        all_busy: all_busy?,
        app_memory: app_memory?,
        all_memory: all_memory?,
        temperature,
    })
}

impl Used {
    /// Whether it can be drawn.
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

    /// The beginning of an hour.
    const NOON: u64 = 1_800_000_000;

    /// A file of its own that goes away in the end.
    struct File(std::path::PathBuf);

    impl File {
        fn new(name: &str) -> Self {
            let name = format!("firewalker-rings-{name}-{}.dat", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for File {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// How long ago, what the app used on average, and at most.
    fn seen(rings: &Rings, span: Span, clock: u64) -> Vec<(u64, f32, Option<f32>)> {
        let samples = rings.told(span, clock).into_iter();
        samples
            .map(|s| (s.ago, s.average.app_busy, s.highest.map(|h| h.app_busy)))
            .collect()
    }

    #[test]
    fn longer_ago_there_are_averages_and_the_highest() {
        let mut rings = Rings::default();
        let changed = rings.add(&[
            (NOON - 60, used(8.0)),
            (NOON, used(1.0)),
            (NOON + 60, used(3.0)),
            (NOON + 600, used(5.0)),
        ]);
        assert_eq!(changed.len(), 4 + 3 + 2);
        let clock = NOON + 600;
        assert_eq!(
            seen(&rings, Span::Day, clock),
            [
                (660, 8.0, None),
                (600, 1.0, None),
                (540, 3.0, None),
                (0, 5.0, None)
            ]
        );
        assert_eq!(
            seen(&rings, Span::Week, clock),
            [
                (660, 8.0, Some(8.0)),
                (540, 2.0, Some(3.0)),
                (0, 5.0, Some(5.0))
            ]
        );
        assert_eq!(
            seen(&rings, Span::Month, clock),
            [(660, 8.0, Some(8.0)), (0, 3.0, Some(5.0))]
        );
        // The hour goes on with the next one.
        rings.add(&[(NOON + 660, used(11.0))]);
        assert_eq!(
            seen(&rings, Span::Month, NOON + 660)[1],
            (0, 5.0, Some(11.0))
        );
    }

    #[test]
    fn what_is_new_takes_the_place_of_what_is_oldest() {
        let mut rings = Rings::default();
        let minutes = 40 * 24 * 60;
        for minute in 1..=minutes {
            rings.add(&[(NOON + minute * 60, used(1.0))]);
        }
        let clock = NOON + minutes * 60;
        for (span, places) in [(Span::Day, 1440), (Span::Week, 1008), (Span::Month, 720)] {
            let told = rings.told(span, clock);
            // The one that has just begun, and the oldest one, may share a place.
            assert!((places - 1..=places).contains(&told.len()), "{span:?}");
            assert!(told.iter().all(|sample| sample.ago < span.length()));
        }
        // After a long time off, nothing old is taken for new.
        let later = clock + 6 * DAY;
        assert_eq!(rings.told(Span::Day, later), []);
        assert!((143..=145).contains(&rings.told(Span::Week, later).len()));
    }

    #[test]
    fn the_file_never_grows_and_only_a_little_of_it_is_written() {
        let file = File::new("size");
        assert!(Rings::load(&file.0).unwrap().is_none(), "it is not there");
        let mut rings = Rings::default();
        assert!(rings.keep_these(&BTreeSet::new(), &file.0).is_err());
        rings.keep_all(&file.0).unwrap();
        for quarter in 0..200 {
            let samples: Vec<_> = (0..15)
                .map(|minute| (NOON + (quarter * 15 + minute) * 60, used(minute as f32)))
                .collect();
            let before = rings.0.clone();
            let changed = rings.add(&samples);
            assert!(changed.len() <= 15 + 2 + 1, "{changed:?}");
            let differ = |i: &usize| rings.0[*i] != before[*i];
            assert!((0..PLACES).filter(differ).all(|i| changed.contains(&i)));
            rings.keep_these(&changed, &file.0).unwrap();
        }
        assert_eq!(std::fs::metadata(&file.0).unwrap().len(), SIZE as u64);
        assert_eq!(Rings::load(&file.0).unwrap().unwrap().0, rings.0);
        assert!(!file.0.with_extension("new").exists());
    }

    #[test]
    fn a_file_that_cannot_be_used_only_means_to_begin_anew() {
        let file = File::new("broken");
        let mut other = vec![0; SIZE];
        other[..8].copy_from_slice(b"FWUSAGE2");
        for broken in [b"".as_slice(), b"{}", &other] {
            std::fs::write(&file.0, broken).unwrap();
            assert!(Rings::load(&file.0).is_err());
        }
        std::fs::write(&file.0, "short").unwrap();
        assert!(
            Rings::default()
                .keep_these(&BTreeSet::new(), &file.0)
                .is_err()
        );
        // Single places that cannot be are empty.
        let mut rings = Rings::default();
        let cold = Used {
            temperature: None,
            ..used(1.0)
        };
        rings.add(&[(NOON, used(101.0)), (NOON + 60, cold)]);
        rings.keep_all(&file.0).unwrap();
        let rings = Rings::load(&file.0).unwrap().unwrap();
        assert_eq!(rings.0.iter().flatten().count(), 1);
        assert_eq!(rings.told(Span::Day, NOON + 60)[0].average, cold);
    }

    #[test]
    fn a_clock_that_is_behind_hides_what_seems_to_be_later() {
        let mut rings = Rings::default();
        rings.add(&[(NOON, used(1.0)), (NOON + 3600, used(2.0))]);
        assert_eq!(seen(&rings, Span::Day, NOON + 60), [(60, 1.0, None)]);
        assert_eq!(rings.told(Span::Day, NOON + 3600).len(), 2);
    }
}
