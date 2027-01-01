//! Fills what was lost of the sound on its way from the pedal. A Raspberry Pi 3 loses a thousandth of a second now and
//! then, whatever else it does, and each time that clicks.
//!
//! What was lost comes as silence on all channels, which a real pedal never is: even at rest it has some noise. The gap
//! gets what the sound before it would have gone on to, and turns into what the sound after it would have come from.

use std::f64::consts::PI;

use crate::card::SAMPLE;
use crate::pitch::RATE;
use crate::xl::{DRY, SOUND};

/// How many channels are kept: left, right and the guitar alone.
const KEPT: usize = 3;
/// One sample of each of them.
pub(super) type Moment = [i32; KEPT];

const SILENT: Moment = [0; KEPT];
/// A gap has at least so many silent moments in a row, as that many come at once over USB. Fewer can be a guitar at
/// rest, with the pedal's volume down.
const SHORTEST: usize = 6;
/// And at most so many, 6 ms. What is longer cannot be guessed.
const LONGEST: usize = 6 * RATE / 1000;
/// Two with no more than this between them, 2 ms, count as one. What is left between them is often out of order.
const NEAR: usize = 2 * RATE / 1000;
/// Then so much on either side is out of order as well.
const EDGE: usize = RATE / 4000;
/// How much of the sound on either side is looked at, in moments.
const AROUND: usize = RATE / 50;
/// From how many samples the next one is guessed.
const ORDER: usize = 32;
/// With less sound than this on one side, only the other one counts.
const ENOUGH: usize = 3 * ORDER;

/// The channels that are kept, out of all that the pedal sends.
pub(super) fn kept_of(all: &[u8], channels: usize) -> Vec<Moment> {
    let [left, right] = SOUND;
    all.chunks_exact(channels * SAMPLE)
        .map(|frame| {
            [left, right, DRY].map(|channel| {
                let sample = frame.get(channel * SAMPLE..).and_then(<[u8]>::first_chunk);
                sample.map_or(0, |bytes| i32::from_le_bytes(*bytes))
            })
        })
        .collect()
}

/// Gets the sound as it comes, and gives it back a little later without the gaps.
#[derive(Default)]
pub(super) struct Mender {
    /// Some of what was given back, and then what was not yet.
    moments: Vec<Moment>,
    /// How many of them were given back.
    given: usize,
}

impl Mender {
    /// Take in what comes next. Gives what is ready.
    pub fn add(&mut self, new: &[Moment]) -> Vec<Moment> {
        self.moments.extend(new);
        let ready = self.mend(false);
        self.give(ready)
    }

    /// Nothing more comes. Gives the rest.
    pub fn finish(mut self) -> Vec<Moment> {
        let ready = self.mend(true);
        self.give(ready)
    }

    fn give(&mut self, ready: usize) -> Vec<Moment> {
        let given = self.moments.get(self.given..ready).unwrap_or_default();
        let given = given.to_vec();
        let old = ready.saturating_sub(AROUND);
        self.moments.drain(..old);
        self.given = ready - old;
        given
    }

    /// Fill the gaps, and say up to where all is ready. The rest needs what comes after it, unless this is the end.
    fn mend(&mut self, is_end: bool) -> usize {
        let mut at = self.given;
        while let Some((begin, end)) = self.next_silence(at) {
            let (all, silent) = self.with_others_near(begin, end);
            let is_broken = all > end;
            let end = all;
            let left = self.moments.len() - end;
            let length = end - begin;
            let edge = if is_broken { EDGE } else { 0 };
            // It is silence, or goes on from some that was given back already.
            let is_longer = length > LONGEST || (begin > 0 && self.is_silent(begin - 1));
            if !is_longer && !is_end && left < AROUND {
                return begin.saturating_sub(EDGE).max(self.given);
            }
            if !is_longer && silent >= SHORTEST && left > edge {
                self.fill(begin.saturating_sub(edge).max(self.given), end + edge);
            }
            at = end;
        }
        // Another gap may begin right after this.
        let held = if is_end { 0 } else { EDGE };
        self.moments.len().saturating_sub(held).max(self.given)
    }

    fn is_silent(&self, at: usize) -> bool {
        self.moments.get(at) == Some(&SILENT)
    }

    /// Where it is next silent from here on, if only for a moment, and where that ends.
    fn next_silence(&self, from: usize) -> Option<(usize, usize)> {
        let rest = self.moments.get(from..)?;
        let begin = from + rest.iter().position(|moment| *moment == SILENT)?;
        let silent = self.moments.iter().skip(begin);
        let length = silent.take_while(|moment| **moment == SILENT).count();
        Some((begin, begin + length))
    }

    /// Where this one ends together with others that are near, and how long the longest silence in it is.
    fn with_others_near(&self, begin: usize, end: usize) -> (usize, usize) {
        let (mut all, mut longest) = (end, end - begin);
        while let Some((begin, end)) = self.next_silence(all)
            && begin - all <= NEAR
        {
            all = end;
            longest = longest.max(end - begin);
        }
        (all, longest)
    }

    fn fill(&mut self, begin: usize, end: usize) {
        let until = self.next_silence(end).map(|(begin, _)| begin);
        let until = until.unwrap_or(self.moments.len()).min(end + AROUND);
        for channel in 0..KEPT {
            let of = |part: &[Moment]| -> Vec<f64> {
                let samples = part.iter().filter_map(|moment| moment.get(channel));
                samples.map(|&sample| f64::from(sample)).collect()
            };
            let part = |from: usize, to: usize| of(self.moments.get(from..to).unwrap_or_default());
            let before = part(begin.saturating_sub(AROUND), begin);
            let mut after = part(end, until);
            after.reverse();
            let filling = filling(&before, &after, end - begin);
            let gap = self.moments.get_mut(begin..end).unwrap_or_default();
            for (moment, sample) in gap.iter_mut().zip(filling) {
                if let Some(place) = moment.get_mut(channel) {
                    *place = sample as i32;
                }
            }
        }
    }
}

/// What belongs between these two, of which the second one is the wrong way round.
fn filling(before: &[f64], after: &[f64], length: usize) -> Vec<f64> {
    let loudest = |side: &[f64]| side.iter().fold(0.0, |most: f64, v| most.max(v.abs()));
    let most = loudest(before).max(loudest(after));
    let from_before = go_on(before, length);
    let mut from_after = go_on(after, length);
    from_after.reverse();
    let both = from_before.iter().zip(&from_after).enumerate();
    both.map(|(at, (one, other))| {
        let share = match (before.len() >= ENOUGH, after.len() >= ENOUGH) {
            (true, false) => 0.0,
            (false, true) => 1.0,
            _ => 0.5 - 0.5 * (PI * (at + 1) as f64 / (length + 1) as f64).cos(),
        };
        (one * (1.0 - share) + other * share).clamp(-most, most)
    })
    .collect()
}

/// How this sound would go on: each sample is guessed from the ones before it, in the way that fits this sound best.
/// That is linear prediction, with the recursion of Levinson and Durbin.
fn go_on(sound: &[f64], length: usize) -> Vec<f64> {
    if sound.len() < ENOUGH {
        return vec![0.0; length];
    }
    let weights = weights(sound);
    let mut all = sound.to_vec();
    for _ in 0..length {
        let latest = all.iter().rev().zip(&weights);
        all.push(latest.map(|(sample, weight)| sample * weight).sum());
    }
    all.split_off(sound.len())
}

/// How much each of the samples before counts for the next one, the latest first.
fn weights(sound: &[f64]) -> Vec<f64> {
    let step = 2.0 * PI / sound.len() as f64;
    let window = (0..sound.len()).map(|at| 0.5 - 0.5 * ((at as f64 + 0.5) * step).cos());
    let sound: Vec<f64> = sound.iter().zip(window).map(|(s, w)| s * w).collect();
    // How alike the sound is to itself, so many samples later.
    let alike: Vec<f64> = (0..=ORDER)
        .map(|later| sound.iter().zip(sound.iter().skip(later)))
        .map(|pairs| pairs.map(|(one, other)| one * other).sum())
        .collect();
    let mut weights: Vec<f64> = vec![];
    // A little more than there is, so that it cannot grow without end.
    let mut error = alike.first().unwrap_or(&0.0) * (1.0 + 1e-9);
    for next in alike.iter().skip(1) {
        if error <= 0.0 {
            break;
        }
        let known = alike.iter().skip(1).take(weights.len()).rev();
        let guessed: f64 = weights.iter().zip(known).map(|(w, a)| w * a).sum();
        let new = (next - guessed) / error;
        let turned: Vec<f64> = weights.iter().rev().map(|weight| weight * new).collect();
        for (weight, less) in weights.iter_mut().zip(turned) {
            *weight -= less;
        }
        weights.push(new);
        error *= 1.0 - new * new;
    }
    weights
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something like a string that rings out, a little different on each channel.
    fn string(moments: usize) -> Vec<Moment> {
        let sample = |at: usize, loud: f64| {
            let time = at as f64 / RATE as f64;
            let tones =
                (1..6).map(|n| (time * 2.0 * PI * 110.3 * f64::from(n)).sin() / f64::from(n));
            (tones.sum::<f64>() * (-time).exp() * loud * 1e8) as i32 + 1
        };
        (0..moments)
            .map(|at| [sample(at, 1.0), sample(at, 0.8), sample(at, 0.3)])
            .collect()
    }

    /// Put it through in pieces as they come from the pedal.
    fn mended(sound: &[Moment]) -> Vec<Moment> {
        let mut mender = Mender::default();
        let mut all = vec![];
        for piece in sound.chunks(AROUND) {
            all.extend(mender.add(piece));
        }
        all.extend(mender.finish());
        all
    }

    /// The largest difference on any channel, as a part of the loudest sample.
    fn worst(one: &[Moment], other: &[Moment]) -> f64 {
        assert_eq!(one.len(), other.len());
        let pairs = one.iter().flatten().zip(other.iter().flatten());
        let most = other.iter().flatten().map(|s| s.abs()).max().unwrap();
        let differences = pairs.map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs());
        differences.fold(0.0, f64::max) / f64::from(most)
    }

    #[test]
    fn what_was_lost_is_guessed_wherever_it_is() {
        let whole = string(RATE);
        // In the middle of a piece, across two, at the seam, close together, and a little broken.
        let gaps: [&[(usize, usize)]; 5] = [
            &[(5_000, 5_048)],
            &[(9_580, 9_628)],
            &[(9_600, 9_648)],
            &[(20_000, 20_048), (20_500, 20_548)],
            &[(30_000, 30_030), (30_035, 30_052)],
        ];
        for gaps in gaps {
            let mut sound = whole.clone();
            for &(begin, end) in gaps {
                sound[begin..end].fill(SILENT);
            }
            assert!(worst(&sound, &whole) > 0.1, "{gaps:?} is no test");
            let off = worst(&mended(&sound), &whole);
            assert!(off < 0.05, "{gaps:?}: {off}");
        }
    }

    /// As when a Raspberry Pi 3 talks with the pedal while it records.
    #[test]
    fn what_is_out_of_order_between_gaps_goes_as_well() {
        let whole = string(RATE);
        let mut sound = whole.clone();
        sound[20_000..20_120].fill(SILENT);
        for wrong in [19_995..20_000, 20_050..20_060, 20_120..20_125] {
            sound[wrong].fill([-150_000_000; KEPT]);
        }
        assert!(worst(&sound, &whole) > 0.5, "it is no test");
        // So much cannot be guessed exactly, but nothing of the noise is left.
        let off = worst(&mended(&sound), &whole);
        assert!(off < 0.2, "{off}");
    }

    #[test]
    fn a_whole_sound_stays_as_it_is() {
        let whole = string(10_000);
        assert_eq!(mended(&whole), whole);
        let mut one = Mender::default();
        let ready = one.add(&whole[..100]);
        assert_eq!(ready, whole[..100 - EDGE], "little waits");
        assert_eq!(mended(&[]), Vec::<Moment>::new());
    }

    /// With the pedal's volume down, only the guitar at rest is left, which is silent for a moment by chance.
    #[test]
    fn a_guitar_at_rest_stays_as_it_is() {
        let mut number = 1_u32;
        let mut noise = || {
            number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            [0, 0, ((number >> 24) as i32 % 21 - 10) << 8]
        };
        let sound: Vec<Moment> = (0..RATE).map(|_| noise()).collect();
        assert!(sound.contains(&SILENT), "it is no test");
        assert_eq!(mended(&sound), sound);
    }

    #[test]
    fn silence_stays_silence() {
        assert_eq!(mended(&vec![SILENT; 5_000]), vec![SILENT; 5_000]);
        // However it lies between the pieces, and at both ends.
        for (begin, end) in [(4_000, 6_000), (4_700, 5_000), (0, 3_000), (9_000, 10_000)] {
            let mut sound = string(10_000);
            sound[begin..end].fill(SILENT);
            assert_eq!(mended(&sound), sound, "{begin} to {end}");
        }
    }

    #[test]
    fn the_right_channels_are_kept() {
        let all: Vec<u8> = (0..16_i32).flat_map(i32::to_le_bytes).collect();
        assert_eq!(kept_of(&all, 8), [[0, 1, 4], [8, 9, 12]]);
    }
}
