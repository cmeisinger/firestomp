//! Makes a song slower or faster, and leaves its notes as high as they are.
//!
//! The sound goes through as it is. Now and then it jumps back a little, so that it takes longer, or ahead. It
//! goes to a place that sounds the same as where it is, and fades from one to the other, so nobody hears that.

use super::sound::RATE;

const MS: usize = RATE / 1000;
/// How far it may get from where the song should be before it jumps. The beat has to stay steady.
const LOOSE: f64 = (6 * MS) as f64;
/// How far it may get while there is a hit in the way.
const LAST: f64 = (25 * MS) as f64;
/// How far from the right place it looks for a better one.
const REACH: usize = 20 * MS;
/// The shortest jump. Closer places always sound the same.
const NEAR: usize = 3 * MS;
/// How much sound is compared.
const MATCH: usize = 25 * MS;
const FADE: usize = 8 * MS;
/// How long it goes on after a jump, and after it found no good place.
const REST: usize = 10 * MS;
const AGAIN: usize = 2 * MS;
/// To find hits, the sound is cut in pieces of this size. In a hit, it is so many times as strong as before.
const PART: usize = 4 * MS;
const HIT: f32 = 8.0;
/// How much it matters to get close to the right place, where nothing sounds the same. Notes need the place
/// that does, or they wobble. Drums are only noise, and have to be in time.
const PULL: f32 = 2.0;
/// How long it takes until the next jump, more or less. It aims for being right half way until then.
const USUAL: f64 = (30 * MS) as f64;
/// The first look is at every so many samples only, as there are many places.
const COARSE: usize = 4;

const FARTHEST: usize = 25 * MS + REACH + MS;
/// How much of the song has to be there after the place where it is.
pub(super) const AHEAD: usize = FARTHEST + MATCH + FADE;

#[derive(Default)]
pub(super) struct Stretch {
    /// The song from a little before the place where it is.
    song: Vec<[f32; 2]>,
    at: usize,
    /// How much farther the song should be by now, in samples.
    behind: f64,
    /// How long to go on before it jumps again.
    rest: usize,
    /// Where it was before the last jump, and how much is left of the fade.
    before: usize,
    fade: usize,
}

impl Stretch {
    /// How much of the song it has that did not go out yet.
    pub fn ahead(&self) -> usize {
        self.song.len() - self.at
    }

    pub fn push(&mut self, frame: [f32; 2]) {
        self.song.push(frame);
    }

    /// The next sample. `None` if it needs more of the song first.
    pub fn next(&mut self, tempo: f64) -> Option<[f32; 2]> {
        if self.ahead() <= AHEAD {
            return None;
        }
        if self.rest == 0 && self.behind.abs() > LOOSE {
            self.jump(tempo);
        }
        self.rest = self.rest.saturating_sub(1);
        let mut frame = self.song[self.at];
        if self.fade > 0 {
            let old = self.fade as f32 / FADE as f32;
            for (new, before) in frame.iter_mut().zip(self.song[self.before]) {
                *new += (before - *new) * old;
            }
            self.before += 1;
            self.fade -= 1;
        }
        self.at += 1;
        self.behind += tempo - 1.0;
        if self.at > RATE {
            let gone = self.at - FARTHEST - FADE;
            self.song.drain(..gone);
            self.at -= gone;
            self.before = self.before.saturating_sub(gone);
        }
        Some(frame)
    }

    /// Go to the place nearby that sounds most like this one.
    fn jump(&mut self, tempo: f64) {
        // Everything here counts from the farthest place back.
        let here = self.at.min(FARTHEST);
        let mono: Vec<f32> = self.song[self.at - here..self.at + FARTHEST + MATCH + COARSE]
            .iter()
            .map(|[left, right]| left + right)
            .collect();
        let rough: Vec<f32> = mono
            .as_chunks::<COARSE>()
            .0
            .iter()
            .map(|some| some.iter().sum())
            .collect();
        let hits = hits(&mono);
        // Going back over a hit, or skipping one, would be heard. So would a fade in one.
        let is_clear = |to: usize| {
            let (from, end) = (here.min(to), here.max(to) + FADE);
            !hits.iter().any(|hit| hit + PART > from && *hit < end)
        };
        let is_late = self.behind.abs() >= LAST;
        let right = here as f64 + self.behind + (tempo - 1.0) * USUAL / 2.0;
        let worth = |sound: &[f32], step: usize, to: usize| {
            let away = ((to * step) as f64 - right) as f32 / REACH as f32;
            let same = alike(sound, here / step, to, MATCH / step);
            same - PULL * away * away * (1.0 - same)
        };
        let first = (right - REACH as f64).max(0.0) as usize;
        let last = ((right + REACH as f64) as usize).min(here + FARTHEST);
        let is_far = |to: &usize| to.abs_diff(here) >= NEAR;
        let best = |places: &mut dyn Iterator<Item = usize>, sound: &[f32], step| {
            places
                .map(|to| (worth(sound, step, to), to))
                .max_by(|a, b| a.0.total_cmp(&b.0))
        };
        let mut places = (first / COARSE + 1..last / COARSE)
            .filter(|to| is_far(&(to * COARSE)) && (is_late || is_clear(to * COARSE)));
        let Some((_, close)) = best(&mut places, &rough, COARSE) else {
            self.rest = AGAIN;
            return;
        };
        let around = (close * COARSE).saturating_sub(COARSE)..=close * COARSE + COARSE;
        let Some((_, to)) = best(&mut around.into_iter(), &mono, 1) else {
            return;
        };
        self.before = self.at;
        self.at = self.at + to - here;
        self.behind -= to as f64 - here as f64;
        self.fade = FADE;
        self.rest = REST;
    }
}

/// Where drums are hit, or strings: the sound changes far more than just before.
fn hits(sound: &[f32]) -> Vec<usize> {
    let strong: Vec<f32> = sound
        .as_chunks::<PART>()
        .0
        .iter()
        .map(|part| part.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum())
        .collect();
    let is_hit = |at: &usize| {
        let before = strong[at.saturating_sub(3)..*at].iter();
        strong[*at] > HIT * before.fold(1e-3, |most: f32, one| most.max(*one))
    };
    (1..strong.len())
        .filter(is_hit)
        .map(|at| at * PART)
        .collect()
}

/// How much the sound is the same at two places: 1 if it is, 0 or less if it has nothing in common.
fn alike(sound: &[f32], one: usize, other: usize, count: usize) -> f32 {
    let (mut both, mut all) = (0.0, 1e-6);
    for (a, b) in sound[one..][..count].iter().zip(&sound[other..][..count]) {
        both += a * b;
        all += a * a + b * b;
    }
    if all < 1e-3 { 1.0 } else { 2.0 * both / all } // silence is like silence
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A song at another tempo, on one side.
    fn at(tempo: f64, song: &[f32]) -> Vec<f32> {
        let mut stretch = Stretch::default();
        let mut out = vec![];
        for &sample in song {
            stretch.push([sample; 2]);
            while let Some([sample, _]) = stretch.next(tempo) {
                out.push(sample);
            }
        }
        out
    }

    fn chord(at: usize) -> f32 {
        let wave = |hertz: f64| (std::f64::consts::TAU * hertz * at as f64 / RATE as f64).sin();
        ([110.0, 164.8, 277.2].map(wave).iter().sum::<f64>() / 5.0) as f32
    }

    /// How much there is of a tone.
    fn tone(sound: &[f32], hertz: f64) -> f64 {
        let (mut x, mut y) = (0.0, 0.0);
        for (at, sample) in sound.iter().enumerate() {
            let (sin, cos) = (std::f64::consts::TAU * hertz * at as f64 / RATE as f64).sin_cos();
            x += f64::from(*sample) * cos;
            y += f64::from(*sample) * sin;
        }
        x.hypot(y) / sound.len() as f64
    }

    #[test]
    fn notes_stay_as_high_as_they_are() {
        let song: Vec<f32> = (0..4 * RATE).map(chord).collect();
        for tempo in [0.5, 0.75, 0.95, 1.05, 1.2] {
            let sound = at(tempo, &song);
            let long = (song.len() - AHEAD) as f64 / tempo;
            assert!((sound.len() as f64 - long).abs() < RATE as f64 / 20.0);
            // A window of 0.2 s, as jumps move the phase of a tone a little.
            let (parts, _) = sound.as_chunks::<{ RATE / 5 }>();
            for hertz in [110.0, 164.8, 277.2] {
                let there: Vec<f64> = parts.iter().map(|part| tone(part, hertz)).collect();
                let middle = there.iter().sum::<f64>() / there.len() as f64;
                let least = there.iter().copied().fold(1.0, f64::min);
                println!("{hertz} Hz at {tempo}: {middle:.3}, {least:.3} at least, of 0.1");
                assert!(middle > 0.085 && least > 0.05, "{hertz} Hz at {tempo}");
            }
            let step = |sound: &[f32]| {
                let steps = sound.windows(2).map(|w| (w[1] - w[0]).abs());
                steps.fold(0.0, f32::max)
            };
            assert!(step(&sound) < 1.5 * step(&song), "it clicks at {tempo}");
        }
    }

    #[test]
    fn at_its_own_tempo_nothing_changes() {
        let song: Vec<f32> = (0..3 * RATE).map(chord).collect();
        assert_eq!(at(1.0, &song), song[..song.len() - AHEAD]);
    }

    #[test]
    fn each_hit_is_heard_once_and_in_time() {
        // A drum computer: a hit of noise every 0.2 s, on top of a tone.
        let every = RATE / 5;
        let mut noise = 1_u32;
        let song: Vec<f32> = (0..8 * RATE)
            .map(|at| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hit = (-((at % every) as f32) / (RATE as f32 / 25.0)).exp();
                (noise as f32 / u32::MAX as f32 - 0.5) * hit + chord(at) / 10.0
            })
            .collect();
        for tempo in [0.5, 0.7, 0.9, 1.1, 1.2] {
            let sound = at(tempo, &song);
            let strong: Vec<f32> = sound
                .as_chunks::<PART>()
                .0
                .iter()
                .map(|part| part.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum())
                .collect();
            let mut heard = vec![];
            for at in 3..strong.len() {
                let before = strong[at - 3..at].iter().copied().fold(0.0, f32::max);
                if strong[at] > HIT * before && heard.last().is_none_or(|last| at - last > 3) {
                    heard.push(at);
                }
            }
            let count = (sound.len() as f64 * tempo / every as f64) as usize;
            assert!(
                heard.len().abs_diff(count) <= 1,
                "{} at {tempo}",
                heard.len()
            );
            for (number, at) in heard.iter().enumerate() {
                let right = (number + 1) as f64 * 200.0 / tempo;
                let off = (at * PART / MS) as f64 - right;
                assert!(off.abs() < 30.0, "hit {number} at {tempo} is {off} ms off");
            }
        }
    }
}
