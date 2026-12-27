//! Impulse responses: the sound of a cabinet and its microphone, recorded in a
//! sound file. The pedal keeps them in slots, and an IR block plays one of those.

use serde::{Deserialize, Serialize};

use crate::device::Result;

/// How many the pedal has room for.
pub const SLOTS: u8 = 128;
/// How many samples the pedal keeps of one. HX Edit always sends this many, with
/// silence after a shorter one. More would lock the pedal up.
const LENGTH: usize = hx_usb::ir::MAX_SAMPLES;
/// The most letters in a name: as many as the longest seen on a real pedal.
const LONGEST_NAME: usize = 35;

/// What is wrong when a slot has another one than the phone showed.
pub const NOT_THAT_RESPONSE: &str = "Another IR is in that slot now. Nothing was changed.";

const NOT_ONE: &str = "This is not a sound file (.wav) that can be read.";

/// One on the pedal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Response {
    /// Counted from 0. The pedal's screen counts from 1.
    pub slot: u8,
    pub name: String,
}

/// One to put on the pedal.
#[derive(Debug, Clone, PartialEq)]
pub struct NewResponse {
    pub slot: u8,
    pub name: String,
    pub samples: Vec<f32>,
}

/// What to use of a file with a left and a right side, as the pedal keeps only one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
    Mix,
}

/// A sound file, made ready for the pedal.
#[derive(Debug)]
pub struct Recording {
    pub samples: Vec<f32>,
    pub is_stereo: bool,
}

/// A name as the pedal can keep and show it.
pub fn response_name(name: &str) -> Result<&str> {
    crate::device::checked_name("An IR", name, LONGEST_NAME)
}

/// See that these can go on the pedal, each in a slot of its own.
pub fn check_new(responses: &[NewResponse]) -> Result<()> {
    let mut taken = [false; SLOTS as usize];
    for response in responses {
        response_name(&response.name)?;
        let place = taken.get_mut(usize::from(response.slot));
        let place = place.ok_or("The pedal has no such slot for an IR.")?;
        if std::mem::replace(place, true) {
            return Err("Two IRs cannot go in the same slot.".into());
        }
    }
    if responses.is_empty() {
        return Err("Choose a file first.".into());
    }
    Ok(())
}

/// What the start of a sound file says about the rest.
struct Format {
    /// 1 for whole numbers, 3 for fractions.
    kind: u16,
    channels: usize,
    rate: u32,
    /// Bytes in one number.
    width: usize,
}

impl Format {
    /// Read the `fmt ` part.
    fn read(part: &[u8]) -> Option<Self> {
        /// The kind that says that the real one comes further on.
        const EXTENSIBLE: u16 = 0xfffe;
        let half = |at: usize| Some(u16::from_le_bytes(part.get(at..at + 2)?.try_into().ok()?));
        let kind = match half(0)? {
            EXTENSIBLE => half(24)?,
            kind => kind,
        };
        Some(Self {
            kind,
            channels: half(2)?.into(),
            rate: u32::from_le_bytes(part.get(4..8)?.try_into().ok()?),
            width: usize::from(half(14)?) / 8,
        })
    }

    /// One number of the recording, between -1 and 1.
    fn number(&self, bytes: &[u8]) -> Option<f32> {
        Some(match (self.kind, bytes) {
            (1, [a]) => (f32::from(*a) - 128.0) / 128.0,
            (1, [a, b]) => f32::from(i16::from_le_bytes([*a, *b])) / 32768.0,
            (1, [a, b, c]) => i32::from_le_bytes([0, *a, *b, *c]) as f32 / 2_147_483_648.0,
            (1, [a, b, c, d]) => i32::from_le_bytes([*a, *b, *c, *d]) as f32 / 2_147_483_648.0,
            (3, [a, b, c, d]) => f32::from_le_bytes([*a, *b, *c, *d]),
            (3, bytes) => f64::from_le_bytes(bytes.try_into().ok()?) as f32,
            _ => return None,
        })
    }
}

/// The parts of a sound file that matter: how it is written, and the sound.
fn parts(file: &[u8]) -> Option<(Format, &[u8])> {
    let (start, mut rest) = file.split_at_checked(12)?;
    if &start[..4] != b"RIFF" || &start[8..] != b"WAVE" {
        return None;
    }
    let mut format = None;
    loop {
        let (head, after) = rest.split_at_checked(8)?;
        let size = u32::from_le_bytes(head[4..].try_into().ok()?) as usize;
        // Some programs write a wrong size for the last part.
        let part = &after[..size.min(after.len())];
        match &head[..4] {
            b"fmt " => format = Some(Format::read(part)?),
            b"data" => return Some((format?, part)),
            _ => {}
        }
        rest = after.get(size + size % 2..)?;
    }
}

/// Read a sound file, and make of it what the pedal keeps: one side, 48,000
/// samples a second, and no longer than fits.
pub fn read_wav(file: &[u8], side: Side) -> Result<Recording> {
    let (format, sound) = parts(file).ok_or(NOT_ONE)?;
    if !(1..=2).contains(&format.channels) {
        return Err("An IR has one side or two. This file has more.".into());
    }
    if !(8_000..=384_000).contains(&format.rate) || format.width == 0 {
        return Err(NOT_ONE.into());
    }
    // A little more than fits, as the last ones count when the rate changes.
    let needed = LENGTH * format.rate as usize / hx_usb::ir::SAMPLE_RATE as usize + 64;
    let is_stereo = format.channels == 2;
    let mut samples = vec![];
    for moment in sound
        .chunks_exact(format.width * format.channels)
        .take(needed)
    {
        let sides = moment
            .chunks_exact(format.width)
            .map(|bytes| format.number(bytes).filter(|number| number.is_finite()));
        let sides: Vec<f32> = sides.collect::<Option<_>>().ok_or(NOT_ONE)?;
        samples.push(match (side, &sides[..]) {
            (Side::Right, [_, right]) => *right,
            (Side::Mix, [left, right]) => f32::midpoint(*left, *right),
            (_, sides) => sides[0],
        });
    }
    if samples.iter().all(|sample| *sample == 0.0) {
        return Err("There is only silence in what would be used of this file.".into());
    }
    let mut samples =
        hx_usb::ir::prepare(&samples, format.rate).map_err(|error| error.to_string())?;
    samples.resize(LENGTH, 0.0);
    Ok(Recording { samples, is_stereo })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sound file, with a part in it that nobody asked for.
    fn wav(kind: u16, channels: u16, rate: u32, bits: u16, sound: &[u8]) -> Vec<u8> {
        let mut file = b"RIFF\0\0\0\0WAVEjunk\x03\0\0\0abc\0fmt \x10\0\0\0".to_vec();
        file.extend(kind.to_le_bytes());
        file.extend(channels.to_le_bytes());
        file.extend(rate.to_le_bytes());
        file.extend([0; 6]);
        file.extend(bits.to_le_bytes());
        file.extend(b"data");
        file.extend((sound.len() as u32).to_le_bytes());
        file.extend(sound);
        file
    }

    /// The first samples of a file, by the side that is used.
    fn starts(file: &[u8], side: Side) -> Vec<f32> {
        let samples = read_wav(file, side).unwrap().samples;
        assert_eq!(samples.len(), 2048, "what is missing is silence");
        samples[..3].to_vec()
    }

    #[test]
    fn every_way_of_writing_numbers_is_read() {
        let half = [0.5, -0.5, 0.0];
        let whole = |bits, sound: &[u8]| starts(&wav(1, 1, 48_000, bits, sound), Side::Left);
        assert_eq!(whole(8, &[192, 64]), half);
        assert_eq!(whole(16, &[0, 0x40, 0, 0xc0]), half);
        assert_eq!(whole(24, &[0, 0, 0x40, 0, 0, 0xc0]), half);
        assert_eq!(whole(32, &[0, 0, 0, 0x40, 0, 0, 0, 0xc0]), half);
        let short: Vec<u8> = [0.5f32, -0.5]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        assert_eq!(starts(&wav(3, 1, 48_000, 32, &short), Side::Left), half);
        let long: Vec<u8> = [0.5f64, -0.5]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        assert_eq!(starts(&wav(3, 1, 48_000, 64, &long), Side::Left), half);
        // The kind can be told further on, as other programs do for 24 bits.
        let mut file = wav(0xfffe, 1, 48_000, 16, &[]);
        let at = file.len() - 8;
        file.splice(
            at..,
            [
                &[0; 8][..],
                &[1, 0],
                &[0; 14],
                b"data\x04\0\0\0\0\x40\0\xc0",
            ]
            .concat(),
        );
        let size = at - 16;
        file[size - 4] = 40;
        assert_eq!(starts(&file, Side::Left), half);
    }

    #[test]
    fn the_chosen_side_is_used() {
        let sound: Vec<u8> = [0.5f32, 0.25, -0.5, 0.0]
            .iter()
            .flat_map(|n| n.to_le_bytes())
            .collect();
        let file = wav(3, 2, 48_000, 32, &sound);
        assert!(read_wav(&file, Side::Mix).unwrap().is_stereo);
        assert_eq!(starts(&file, Side::Left), [0.5, -0.5, 0.0]);
        assert_eq!(starts(&file, Side::Right), [0.25, 0.0, 0.0]);
        assert_eq!(starts(&file, Side::Mix), [0.375, -0.25, 0.0]);
        let mono = wav(1, 1, 48_000, 16, &[0, 0x40]);
        assert!(!read_wav(&mono, Side::Right).unwrap().is_stereo);
        assert_eq!(starts(&mono, Side::Right), [0.5, 0.0, 0.0]);
    }

    #[test]
    fn other_rates_and_lengths_are_made_to_fit() {
        let long: Vec<u8> = (0..9000).flat_map(|_| [0, 0x40]).collect();
        for rate in [44_100, 48_000, 96_000, 192_000] {
            let samples = read_wav(&wav(1, 1, rate, 16, &long), Side::Left).unwrap();
            assert_eq!(samples.samples.len(), 2048);
            assert!((samples.samples[1000] - 0.5).abs() < 0.01, "{rate}");
        }
    }

    #[test]
    fn what_is_no_recording_is_refused() {
        let sound = [0, 0x40];
        let good = wav(1, 1, 48_000, 16, &sound);
        for bad in [
            b"a cat".to_vec(),
            b"RIFF\0\0\0\0AVI and more".to_vec(),
            good[..30].to_vec(),
            wav(1, 1, 48_000, 16, &[]),
            wav(1, 1, 48_000, 16, &[0, 0]),
            wav(1, 1, 48_000, 0, &sound),
            wav(1, 1, 48_000, 40, &[1; 5]),
            wav(2, 1, 48_000, 16, &sound),
            wav(1, 0, 48_000, 16, &sound),
            wav(1, 6, 48_000, 16, &[1; 12]),
            wav(1, 1, 0, 16, &sound),
            wav(1, 1, u32::MAX, 16, &sound),
            wav(3, 1, 48_000, 32, &f32::NAN.to_le_bytes()),
        ] {
            assert!(read_wav(&bad, Side::Left).is_err());
        }
        // Cut short anywhere, it is refused or read, and does no harm.
        for length in 0..good.len() {
            let _ = read_wav(&good[..length], Side::Mix);
        }
    }

    #[test]
    fn each_goes_in_a_slot_of_its_own() {
        let one = |slot, name: &str| NewResponse {
            slot,
            name: name.into(),
            samples: vec![1.0],
        };
        assert_eq!(check_new(&[one(0, "Mesa"), one(127, "Mesa")]), Ok(()));
        for bad in [
            vec![],
            vec![one(128, "Mesa")],
            vec![one(0, " ")],
            vec![one(3, "Mesa"), one(3, "Marshall")],
        ] {
            assert!(check_new(&bad).is_err());
        }
    }
}
