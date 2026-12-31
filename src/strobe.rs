//! Compares a string with the note it should be, as a strobe tuner does.
//!
//! A real one has rings of stripes that turn exactly as fast as the note sounds, and a lamp that the string itself
//! lights. If both are equally fast, the stripes seem to stand still. Otherwise they drift by one stripe for each
//! wave that the string is ahead or behind. This works out the same from the sound: how many waves the string has
//! gained on the note, for its own tone and for two tones above it.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use serde::Serialize;

/// The rings: the string's own tone, and those one and two octaves above it. A string always sounds all of them.
const RINGS: [f64; 3] = [1.0, 2.0, 4.0];
/// How many waves of the note are looked at together. With so many, no ring takes in the tone of another.
const WAVES: f64 = 4.0;
/// Compared with the loudest ring, a tone so quiet is not shown at all: a hundredth.
const FAINT: f64 = 0.01;
/// A sound so quiet lights nothing, and one ten times as loud lights the rings fully. A string that rings out fades.
const DARK: f64 = 0.000_02;

/// What the rings show at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Rings {
    /// The note it is compared with, as MIDI counts them: 69 is the A of 440 waves per second.
    pub note: i32,
    /// When this was, in thousandths of a second of sound.
    pub ms: u64,
    /// How many waves the string has gained on the note, for each ring. It becomes less if the string is too low.
    pub gained: [f32; RINGS.len()],
    /// How bright each ring is, from 0 to 1.
    pub bright: [f32; RINGS.len()],
}

/// Follows a string for as long as it is near the same note.
pub struct Strobe {
    /// Samples per second.
    rate: f64,
    /// How many samples there were.
    heard: u64,
    /// How many there are between two looks.
    step: u64,
    rings: Option<Rings>,
    /// Where in its wave each ring was at the last look. Nothing before the first one.
    was: Option<[f64; RINGS.len()]>,
}

impl Strobe {
    pub fn new(rate: f64, step: u64) -> Self {
        Self {
            rate,
            heard: 0,
            step,
            rings: None,
            was: None,
        }
    }

    pub fn rings(&self) -> Option<Rings> {
        self.rings
    }

    /// Compare with the note that is nearest to so many waves per second, or with none.
    pub fn follow(&mut self, hz: Option<f32>) {
        let note = hz.map(|hz| (69.0 + 12.0 * (f64::from(hz) / 440.0).log2()).round() as i32);
        if note == self.rings.map(|rings| rings.note) {
            return;
        }
        self.was = None;
        self.rings = note.map(|note| Rings {
            note,
            ..Rings::default()
        });
    }

    /// There is one more sample, the last one of these. Now and then the rings move on.
    pub fn hear(&mut self, samples: &VecDeque<f32>) {
        self.heard += 1;
        if !self.heard.is_multiple_of(self.step) {
            return;
        }
        let Some(rings) = &mut self.rings else {
            return;
        };
        let hz = 440.0 * 2_f64.powf(f64::from(rings.note - 69) / 12.0);
        let long = (WAVES * self.rate / hz) as usize;
        if samples.len() < long {
            return;
        }
        let first = self.heard - long as u64;
        let newest = || samples.range(samples.len() - long..).copied();
        let tones = RINGS.map(|ring| tone(newest(), long, first, ring * hz / self.rate));
        let loudest = tones.iter().map(|tone| tone.loud).fold(0.0, f64::max);
        for (i, tone) in tones.iter().enumerate() {
            // It went on by less than half a wave, one way or the other.
            let gained = self.was.map_or(0.0, |was| tone.at - was[i]);
            rings.gained[i] += (gained - gained.round()) as f32;
            rings.bright[i] = (within(tone.loud / loudest.max(f64::MIN_POSITIVE), FAINT)
                * within(loudest, DARK)) as f32;
        }
        rings.ms = (self.heard as f64 * 1000.0 / self.rate) as u64;
        self.was = Some(tones.map(|tone| tone.at));
    }
}

/// How far something is from `least` to ten times as much, as the ear counts: from 0 to 1.
fn within(value: f64, least: f64) -> f64 {
    (value / least).log10().clamp(0.0, 1.0)
}

struct Tone {
    /// Where in its wave it is compared with one that is exactly right, from -0.5 to 0.5.
    at: f64,
    loud: f64,
}

/// Look for one tone in these samples. `first` is how many there were before them, and `turn` how much of a wave
/// goes by from one to the next.
fn tone(samples: impl Iterator<Item = f32>, long: usize, first: u64, turn: f64) -> Tone {
    let (mut along, mut across) = (0.0, 0.0);
    let (mut sin, mut cos) = ((first as f64 * turn).fract() * TAU).sin_cos();
    let (step_sin, step_cos) = (turn * TAU).sin_cos();
    // What is in the middle counts most.
    let (mut edge_sin, mut edge_cos) = (0.0_f64, 1.0_f64);
    let (edge_step_sin, edge_step_cos) = (TAU / long as f64).sin_cos();
    for sample in samples {
        let sample = f64::from(sample) * (1.0 - edge_cos);
        along += sample * cos;
        across -= sample * sin;
        (sin, cos) = (
            sin * step_cos + cos * step_sin,
            cos * step_cos - sin * step_sin,
        );
        (edge_sin, edge_cos) = (
            edge_sin * edge_step_cos + edge_cos * edge_step_sin,
            edge_cos * edge_step_cos - edge_sin * edge_step_sin,
        );
    }
    Tone {
        at: across.atan2(along) / TAU,
        loud: along.hypot(across) * 2.0 / long as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 6000.0;
    const SECOND: u64 = RATE as u64;

    /// Two seconds of a string that is so many hundredths off this note, and how the rings moved in the last one.
    /// `above` says how loud its three tones are, and how many hundredths the highest is off by itself.
    fn moved(hz: f64, off: f64, loud: [f64; 3], stiff: f64) -> ([f64; 3], Rings) {
        let mut strobe = Strobe::new(RATE, 60);
        strobe.follow(Some(hz as f32));
        let mut samples = VecDeque::new();
        let mut before = Rings::default();
        for i in 0..2 * SECOND {
            let at = i as f64 / RATE;
            let wave = |ring: f64, off: f64| {
                (TAU * hz * 2_f64.powf(off / 1200.0) * ring * at + ring).sin()
            };
            let sum = loud[0] * wave(1.0, off)
                + loud[1] * wave(2.0, off)
                + loud[2] * wave(4.0, off + stiff);
            samples.push_back(sum as f32);
            if samples.len() > 2048 {
                samples.pop_front();
            }
            strobe.hear(&samples);
            if i + 1 == SECOND {
                before = strobe.rings().unwrap();
            }
        }
        let after = strobe.rings().unwrap();
        assert_eq!((before.ms, after.ms), (1000, 2000));
        let moved = [0, 1, 2].map(|i| f64::from(after.gained[i] - before.gained[i]));
        (moved, after)
    }

    #[test]
    fn it_drifts_by_as_many_waves_as_the_string_is_off() {
        // The B of a bass, the strings of a guitar, and half a note too low or too high.
        for note in [23, 40, 45, 50, 55, 59, 64] {
            let hz = 440.0 * 2_f64.powf(f64::from(note - 69) / 12.0);
            for off in [-49.0, -10.0, -1.0, 0.0, 0.2, 3.0, 49.0] {
                let (moved, rings) = moved(hz, off, [0.02, 0.01, 0.005], 0.0);
                assert_eq!(rings.note, note);
                for (moved, ring) in moved.into_iter().zip(RINGS) {
                    let right = ring * hz * (2_f64.powf(off / 1200.0) - 1.0);
                    let wrong = (moved - right).abs();
                    assert!(
                        wrong < 0.02 + right.abs() * 0.01,
                        "{note} {off}: {moved}, not {right}"
                    );
                }
            }
        }
    }

    #[test]
    fn each_ring_follows_its_own_tone() {
        let (moved, _) = moved(110.0, 0.0, [0.02, 0.01, 0.01], 5.0);
        assert!(moved[0].abs() < 0.01 && moved[1].abs() < 0.01, "{moved:?}");
        assert!((moved[2] - 440.0 * 0.002_892).abs() < 0.02, "{moved:?}");
    }

    #[test]
    fn a_tone_that_is_not_there_stays_dark_and_a_string_fades() {
        let bright = |loud| moved(110.0, 2.0, loud, 0.0).1.bright;
        assert_eq!(bright([0.02, 0.01, 0.0]), [1.0, 1.0, 0.0]);
        assert_eq!(bright([0.0, 0.0, 0.0]), [0.0; 3]);
        let quiet = bright([0.000_06, 0.0, 0.0])[0];
        assert!(quiet > 0.3 && quiet < 0.7, "{quiet}");
    }

    #[test]
    fn another_note_begins_anew() {
        let mut strobe = Strobe::new(RATE, 1);
        assert_eq!(strobe.rings(), None);
        strobe.follow(Some(82.0));
        let mut samples = VecDeque::new();
        for _ in 0..500 {
            samples.push_back(0.1);
            strobe.hear(&samples);
        }
        assert_eq!(strobe.rings().unwrap().ms, 83);
        strobe.follow(Some(82.6));
        assert_eq!(strobe.rings().unwrap().ms, 83, "still the same note");
        strobe.follow(Some(110.0));
        let begins = Rings {
            note: 45,
            ..Rings::default()
        };
        assert_eq!(strobe.rings(), Some(begins));
        strobe.follow(None);
        strobe.hear(&samples);
        assert_eq!(strobe.rings(), None);
    }
}
