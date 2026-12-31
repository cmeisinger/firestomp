//! Finds how high a single string sounds, for the tuner.

use std::collections::VecDeque;

use crate::strobe::{Rings, Strobe};

/// Samples per second that come in, as the pedal sends them.
pub const RATE: usize = 48_000;
/// Only every so many samples count. The highest string of a guitar still has 18 of those left per wave.
const STEP: usize = 8;
const SLOW: f32 = (RATE / STEP) as f32;
/// How much is looked at each time: a third of a second, with 10 waves of the low B of a bass.
const WINDOW: usize = 2048;
/// How many new samples there are between two looks, so there are about 12 a second.
const HOP: usize = 512;
/// How many new samples there are between two looks of the strobe, so a hundred a second.
const LOOK: u64 = 60;
/// After so many looks without a string, the strobe lets go of its note: a second.
const GONE: usize = 12;
/// The lowest and highest pitch it knows, in waves per second: below the A of a bass tuned down, and
/// the 12th fret of a guitar's highest string.
const RANGE: (f32, f32) = (25.0, 700.0);
/// Quieter than this, compared with the loudest possible, is no string. A real guitar straight into a real pedal
/// is hit at 0.01 to 0.03, and rings down to this for 4 to 6 seconds. At a third of it, noise became notes.
const QUIET: f32 = 0.0001;
/// How much one wave has to be like the next. A string is well over 0.9, and noise far below.
const ALIKE: f32 = 0.85;
/// How far the best place may be from the first good one. Twice the wave fits as well as one does.
const FIRST: f32 = 0.93;
/// How long the filter is. Without it, high notes would come back as low ones.
const TAPS: usize = 96;

/// Listens to one string. Give it samples, and it says now and then what it hears.
pub struct Listener {
    filter: Vec<f32>,
    /// The newest samples as they came in.
    raw: VecDeque<f32>,
    until_next: usize,
    /// Those that count.
    slow: VecDeque<f32>,
    new: usize,
    /// What the last looks found, for leaving out one that is wrong.
    last: VecDeque<Option<f32>>,
    strobe: Strobe,
    /// How many looks there were since a string was heard.
    quiet: usize,
}

impl Default for Listener {
    fn default() -> Self {
        Self {
            filter: low_pass(),
            raw: VecDeque::from(vec![0.0; TAPS]),
            until_next: STEP,
            slow: VecDeque::with_capacity(WINDOW),
            new: 0,
            last: VecDeque::new(),
            strobe: Strobe::new(f64::from(SLOW), LOOK),
            quiet: 0,
        }
    }
}

impl Listener {
    /// Take in one sample, from -1 to 1. Every so often there is news: the waves per second,
    /// or `None` if no string is heard.
    pub fn hear(&mut self, sample: f32) -> Option<Option<f32>> {
        self.raw.pop_front();
        self.raw.push_back(sample);
        self.until_next -= 1;
        if self.until_next > 0 {
            return None;
        }
        self.until_next = STEP;
        let filtered = self.raw.iter().zip(&self.filter).map(|(s, f)| s * f).sum();
        if self.slow.len() == WINDOW {
            self.slow.pop_front();
        }
        self.slow.push_back(filtered);
        self.strobe.hear(&self.slow);
        self.new += 1;
        if self.new < HOP || self.slow.len() < WINDOW {
            return None;
        }
        self.new = 0;
        let found = pitch(self.slow.make_contiguous());
        if self.last.len() == 3 {
            self.last.pop_front();
        }
        self.last.push_back(found);
        let agreed = self.agreed();
        self.quiet = if agreed.is_some() { 0 } else { self.quiet + 1 };
        if agreed.is_some() || self.quiet > GONE {
            self.strobe.follow(agreed);
        }
        Some(agreed)
    }

    /// The string compared with the note it is nearest to, for the strobe.
    pub fn rings(&self) -> Option<Rings> {
        self.strobe.rings()
    }

    /// The middle one of the last three looks. A single one can be wrong, above all when a string is hit.
    fn agreed(&self) -> Option<f32> {
        let mut heard: Vec<f32> = self.last.iter().copied().flatten().collect();
        self.last.back()?.as_ref()?;
        if heard.len() < 2 {
            return None;
        }
        heard.sort_by(f32::total_cmp);
        // Of two, the newer one, unless they are not the same note at all.
        if heard.len() == 2 {
            return (heard[1] / heard[0] < 1.03).then(|| self.last.back().copied().flatten())?;
        }
        Some(heard[1])
    }
}

/// A filter that lets through what is well below half the slower rate.
fn low_pass() -> Vec<f32> {
    use std::f32::consts::PI;
    let edge = 1800.0 / RATE as f32;
    let middle = (TAPS - 1) as f32 / 2.0;
    let taps: Vec<f32> = (0..TAPS)
        .map(|i| {
            let from = i as f32 - middle;
            let window = 0.5 - 0.5 * (2.0 * PI * (i as f32 + 0.5) / TAPS as f32).cos();
            // `from` is never 0, as the number of taps is even.
            (2.0 * PI * edge * from).sin() / (PI * from) * window
        })
        .collect();
    let sum: f32 = taps.iter().sum();
    taps.iter().map(|tap| tap / sum).collect()
}

/// How often the wave in these samples repeats per second, if it does.
///
/// They are compared with themselves, moved by more and more. Where that fits best is one wave. This also
/// works for bass strings, whose own pitch can be much quieter than what is above it.
fn pitch(samples: &[f32]) -> Option<f32> {
    let mean = samples.iter().sum::<f32>() / samples.len() as f32;
    let samples: Vec<f32> = samples.iter().map(|s| s - mean).collect();
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
    if power.sqrt() < QUIET {
        return None;
    }
    let shortest = (SLOW / RANGE.1) as usize;
    let longest = (SLOW / RANGE.0) as usize;
    let fits: Vec<f32> = (0..=longest + 1).map(|by| fit(&samples, by)).collect();

    // Without any move it fits perfectly, which says nothing. So begin after the first valley.
    let begin = fits.iter().position(|&f| f < 0.0)?.max(shortest);
    let tops: Vec<usize> = (begin.max(1)..=longest)
        .filter(|&i| fits[i] > 0.0 && fits[i] >= fits[i - 1] && fits[i] > fits[i + 1])
        .collect();
    let best = tops.iter().map(|&i| fits[i]).fold(0.0, f32::max);
    if best < ALIKE {
        return None;
    }
    let first = *tops.iter().find(|&&i| fits[i] >= best * FIRST)?;
    let mut wave = top_near(first, |by| fits[by]);

    // Several waves at once say more exactly how long one is.
    for waves in [2.0, 4.0, 8.0] {
        let place = (wave * waves).round() as usize;
        if place + 2 >= samples.len() / 2 {
            break;
        }
        let near = |by: usize| fit(&samples, by);
        let top = (place - 1..=place + 1).max_by(|&a, &b| near(a).total_cmp(&near(b)))?;
        if near(top) < ALIKE * 0.9 {
            break;
        }
        wave = top_near(top, near) / waves;
    }
    Some(SLOW / wave)
}

/// How well the samples fit onto themselves when moved `by` so many: 1 is exactly, 0 not at all.
fn fit(samples: &[f32], by: usize) -> f32 {
    let (mut same, mut all) = (0.0, 0.0);
    for (a, b) in samples.iter().zip(&samples[by..]) {
        same += a * b;
        all += a * a + b * b;
    }
    if all > 0.0 { 2.0 * same / all } else { 0.0 }
}

/// Where the top really is, between the samples around `at`.
fn top_near(at: usize, fit: impl Fn(usize) -> f32) -> f32 {
    let (before, top, after) = (fit(at - 1), fit(at), fit(at + 1));
    let bend = before - 2.0 * top + after;
    let off = if bend < 0.0 {
        0.5 * (before - after) / bend
    } else {
        0.0
    };
    at as f32 + off.clamp(-0.5, 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second and a half of a plucked string: what is above the pitch can be louder than the pitch itself.
    fn string(pitch: f32, own: f32) -> impl Iterator<Item = f32> {
        (0..RATE * 3 / 2).map(move |i| {
            let at = f64::from(i as u32) / RATE as f64;
            let wave = |n: f64, loud: f64| {
                (std::f64::consts::TAU * f64::from(pitch) * n * at + n).sin()
                    * loud
                    * (-at * n).exp()
            };
            (wave(1.0, f64::from(own)) + wave(2.0, 0.3) + wave(3.0, 0.2) + wave(4.0, 0.1)) as f32
                * 0.2
        })
    }

    fn heard(samples: impl Iterator<Item = f32>) -> Vec<Option<f32>> {
        let mut listener = Listener::default();
        samples.filter_map(|s| listener.hear(s)).collect()
    }

    fn cents(heard: f32, right: f32) -> f32 {
        1200.0 * (heard / right).log2()
    }

    #[test]
    fn every_string_is_heard_to_a_cent() {
        // A bass tuned to A, its B, D and E, then the strings of a guitar, and one in between two notes.
        for right in [
            27.5, 30.87, 36.71, 41.2, 55.0, 73.42, 82.41, 98.0, 110.0, 146.83, 196.0, 246.94,
            329.63, 337.0, 659.26,
        ] {
            for own in [0.05, 0.4] {
                let news = heard(string(right, own));
                let found: Vec<f32> = news.iter().copied().flatten().collect();
                assert!(found.len() > 10, "{right} with {own}: {news:?}");
                for hz in found {
                    let off = cents(hz, right);
                    assert!(
                        off.abs() < 1.0,
                        "{right} with {own} was heard as {hz}, {off} cents off"
                    );
                }
            }
        }
    }

    #[test]
    fn a_small_difference_shows() {
        let news = heard(string(82.41 * 2_f32.powf(-7.0 / 1200.0), 0.3));
        let hz = news.last().copied().flatten().unwrap();
        assert!((cents(hz, 82.41) + 7.0).abs() < 1.0);
    }

    #[test]
    fn silence_and_noise_are_no_string() {
        assert!(
            heard(std::iter::repeat_n(0.0, RATE))
                .iter()
                .all(Option::is_none)
        );
        assert!(
            heard(string(82.41, 0.3).map(|s| s * 0.0002))
                .iter()
                .all(Option::is_none)
        );
        let mut seed = 1_u32;
        let noise = std::iter::repeat_with(|| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65_536.0 - 0.5
        });
        assert!(heard(noise.take(RATE * 2)).iter().all(Option::is_none));
    }

    #[test]
    fn a_new_string_is_heard_within_half_a_second() {
        let news = heard(string(110.0, 0.3).take(RATE).chain(string(146.83, 0.3)));
        let until = news.len() * 2 / 5 + 7; // a second of the first one, then half a second at most
        for hz in &news[until..] {
            assert!(cents(hz.unwrap(), 146.83).abs() < 1.0, "{news:?}");
        }
    }
}
