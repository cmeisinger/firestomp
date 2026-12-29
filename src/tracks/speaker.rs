//! Where the sound goes: to the pedal over USB, from which it comes out with the guitar. Or nowhere.

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::calm::{Calm, Kept};
use crate::card::{CARDS, SAMPLE, find_card, run, stop};

use super::deck::{DELAY, PIECE};
use super::sound::RATE;

const NO_PEDAL: &str =
    "The server cannot play through the pedal. Is it switched on, and plugged into a Raspberry Pi?";
const NO_PROGRAM: &str =
    "The server needs alsa-utils to play tracks. Install Firewalker again to add it.";
const NO_SOUND: &str = "The pedal took no more sound, so the track stopped. Try again.";

/// Somewhere to send sound to, a piece at a time.
pub(super) trait Speaker {
    /// Send some, as soon as there is room for it.
    fn send(&mut self, piece: &[[f32; 2]]) -> Result<(), &'static str>;
    /// Let what was sent come out, and be done.
    fn finish(self: Box<Self>);
}

/// The first two of the channels that go to the pedal. Line 6 adds them to its own sound.
pub(super) struct ThePedal {
    program: Child,
    /// `None` when it is done.
    input: Option<ChildStdin>,
    channels: usize,
    _kept: Kept,
}

impl ThePedal {
    pub fn open(calm: &Calm) -> Result<Box<dyn Speaker>, &'static str> {
        let card = find_card(Path::new(CARDS)).ok_or(NO_PEDAL)?;
        let kept = calm.keep();
        let mut program = run("aplay", &card, card.outputs)
            .arg(format!("--buffer-time={}", DELAY * 1_000 / (RATE / 1_000)))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|error| match error.kind() {
                ErrorKind::NotFound => NO_PROGRAM,
                _ => NO_PEDAL,
            })?;
        Ok(Box::new(Self {
            input: program.stdin.take(),
            program,
            channels: card.outputs,
            _kept: kept,
        }))
    }
}

/// The same sound for the pedal: whole numbers, with silence on the channels that are not for listening.
fn as_bytes(piece: &[[f32; 2]], channels: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(piece.len() * channels * SAMPLE);
    for frame in piece {
        for channel in 0..channels {
            let sample = frame.get(channel).copied().unwrap_or(0.0);
            let whole = (f64::from(sample) * f64::from(i32::MAX)) as i32;
            bytes.extend(whole.to_le_bytes());
        }
    }
    bytes
}

impl Speaker for ThePedal {
    fn send(&mut self, piece: &[[f32; 2]]) -> Result<(), &'static str> {
        let input = self.input.as_mut().ok_or(NO_SOUND)?;
        let sent = input.write_all(&as_bytes(piece, self.channels));
        sent.map_err(|_| NO_SOUND)
    }

    fn finish(mut self: Box<Self>) {
        drop(self.input.take());
        for _ in 0..100 {
            if !matches!(self.program.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for ThePedal {
    fn drop(&mut self) {
        stop(&mut self.program);
    }
}

/// Takes as long as the real one, but nobody hears it.
pub(super) struct Nowhere {
    begin: Instant,
    pieces: u32,
}

impl Nowhere {
    pub fn open() -> Box<dyn Speaker> {
        Box::new(Self {
            begin: Instant::now(),
            pieces: 0,
        })
    }
}

impl Speaker for Nowhere {
    fn send(&mut self, _: &[[f32; 2]]) -> Result<(), &'static str> {
        self.pieces += 1;
        let lasts = Duration::from_secs_f64(PIECE as f64 / RATE as f64);
        let due = self.begin + lasts * self.pieces;
        thread::sleep(due.saturating_duration_since(Instant::now()));
        Ok(())
    }

    fn finish(self: Box<Self>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pedal_gets_the_sound_on_its_first_two_channels() {
        let bytes = as_bytes(&[[0.5, -1.0], [2.0, 0.0]], 4);
        let samples: Vec<_> = bytes
            .as_chunks::<SAMPLE>()
            .0
            .iter()
            .map(|b| i32::from_le_bytes(*b))
            .collect();
        let half = i32::MAX / 2;
        assert_eq!(samples, [half, -i32::MAX, 0, 0, i32::MAX, 0, 0, 0]);
    }

    #[test]
    fn without_a_pedal_it_says_so() {
        if !Path::new(CARDS).exists() {
            assert_eq!(ThePedal::open(&Calm::default()).err(), Some(NO_PEDAL));
        }
    }
}
