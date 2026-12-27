//! Reads songs of all common kinds, and makes them what the pedal takes: 48,000 samples a second, left and right.

use std::collections::VecDeque;
use std::f64::consts::PI;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{TryRecvError, sync_channel};
use std::sync::{PoisonError, RwLock};
use std::thread;
use std::time::Duration;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::common::Limit;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

pub use crate::pitch::RATE;

/// The longest song, in samples: a quarter of an hour. All of it is in memory while it plays, in 173 MB.
pub const LONGEST: usize = 15 * 60 * RATE;
/// How many samples are kept in one piece.
const PIECE: usize = RATE;
/// How many samples of the song each new one is made of, for every step down in rate.
const AROUND: usize = 32;
/// The most numbers to work out beforehand to change the rate. Only odd rates need more.
const LARGEST_TABLE: usize = 2_000_000;

/// The option with which this program only reads a song. It is not for people, so the help does not have it.
pub const READ: &str = "--read-song";
/// How that ends when the song cannot be played, and it says why.
pub const CANNOT: u8 = 3;
/// How long it may take over the next part of a song.
const STUCK: Duration = Duration::from_secs(20);
/// How much of it is passed on at once, in bytes.
const PORTION: usize = 64 * 1024;
/// The largest picture or text to read in a song, in bytes, as nobody sees those.
const LARGEST_EXTRA: usize = 1024 * 1024;

/// The most samples a second, all channels together. A small file could claim far more, and keep the server
/// busy for minutes.
const MOST_SAMPLES: usize = 2 * 192_000;

const NOT_A_SONG: &str =
    "That file is not a song that can be played. MP3, M4A, FLAC, WAV, AIFF and Ogg work.";
const TOO_LONG: &str = "That song is longer than 15 minutes.";

/// Left and right at one moment.
pub type Frame = [i16; 2];

/// A song in memory. It can be played while the rest of it is still being read.
#[derive(Default)]
pub struct Sound {
    pieces: RwLock<Vec<Vec<Frame>>>,
    is_whole: AtomicBool,
    is_unwanted: AtomicBool,
}

impl Sound {
    /// Read all of a file into it. It ends early if nobody wants it any more.
    pub fn fill(&self, reader: Option<&Path>, file: &Path) -> Result<(), String> {
        let mut piece = Vec::with_capacity(PIECE);
        let mut count = 0;
        let result = read_safely(reader, file, |frame| {
            piece.push(frame);
            if piece.len() == PIECE {
                self.add(std::mem::replace(&mut piece, Vec::with_capacity(PIECE)));
            }
            count += 1; // nobody has checked how long one from S3 is
            count < LONGEST && !self.is_unwanted.load(Ordering::Relaxed)
        });
        self.add(piece);
        self.is_whole.store(true, Ordering::Release);
        result.map(|_| ())
    }

    fn add(&self, piece: Vec<Frame>) {
        let mut pieces = self.pieces.write().unwrap_or_else(PoisonError::into_inner);
        pieces.push(piece);
    }

    /// Nobody will play it, so the rest does not have to be read.
    pub fn give_up(&self) {
        self.is_unwanted.store(true, Ordering::Relaxed);
    }

    /// The samples from here on, no more than so many. Fewer if the rest is not there, or not yet.
    pub fn part(&self, from: usize, count: usize) -> Vec<Frame> {
        let pieces = self.pieces.read().unwrap_or_else(PoisonError::into_inner);
        let some = pieces.iter().skip(from / PIECE).flatten();
        some.skip(from % PIECE).take(count).copied().collect()
    }

    /// Whether there is nothing at this place, and there never will be.
    pub fn is_over(&self, at: usize) -> bool {
        self.is_whole.load(Ordering::Acquire) && self.part(at, 1).is_empty()
    }
}

/// How many samples a song has. An error says why it cannot be played. It ends early once `is_stopping`.
pub fn length(
    reader: Option<&Path>,
    file: &Path,
    is_stopping: &AtomicBool,
) -> Result<usize, String> {
    let mut count = 0;
    let read = read_safely(reader, file, |_| {
        count += 1;
        count <= LONGEST && !is_stopping.load(Ordering::Relaxed)
    })?;
    if is_stopping.load(Ordering::Relaxed) {
        Err("The server stopped. Add the track again.".into()) // only a part of it was read
    } else if read > LONGEST {
        Err(TOO_LONG.into())
    } else if read < RATE / 2 {
        Err(NOT_A_SONG.into())
    } else {
        Ok(read)
    }
}

/// The same as `read`, in a process of its own, for which `reader` is started: this very program. A file can
/// be made to trip up whatever reads it, also in ways that end the whole process. Tests can do without one.
fn read_safely(
    reader: Option<&Path>,
    file: &Path,
    mut take: impl FnMut(Frame) -> bool,
) -> Result<usize, String> {
    let Some(reader) = reader else {
        return read(file, take);
    };
    let mut child = Command::new(reader)
        .arg(READ)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("The server could not read the song: {e}"))?;
    let mut sound = child.stdout.take().expect("it was asked for");
    let (send, portions) = sync_channel::<Vec<u8>>(4);
    thread::spawn(move || {
        let mut portion = vec![0; PORTION];
        while let Ok(count @ 1..) = sound.read(&mut portion) {
            if send.send(portion[..count].to_vec()).is_err() {
                break;
            }
        }
    });
    let (mut count, mut rest, mut goes_on) = (0, vec![], true);
    // It ends when the other process does, or when that one is stuck.
    while goes_on && let Ok(portion) = portions.recv_timeout(STUCK) {
        rest.extend(portion);
        let (frames, odd) = rest.as_chunks::<4>();
        for &[a, b, c, d] in frames {
            count += 1;
            goes_on = take([i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]);
            if !goes_on {
                break;
            }
        }
        rest = odd.to_vec();
    }
    if !goes_on {
        let _ = child.kill();
        let _ = child.wait();
        return Ok(count);
    }
    // It has nothing more to say, so it is over or stuck.
    if !matches!(portions.try_recv(), Err(TryRecvError::Disconnected)) {
        let _ = child.kill();
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(count)
    } else if output.status.code() == Some(CANNOT.into()) {
        Err(String::from_utf8_lossy(&output.stderr).trim().into())
    } else {
        Err(NOT_A_SONG.into())
    }
}

/// What the other process does: write the samples of a song to its output, as the pedal takes them.
pub fn read_out(file: &Path) -> Result<(), String> {
    // If memory runs out, this has to end and not the server. Only Linux has it.
    let _ = std::fs::write("/proc/self/oom_score_adj", "1000");
    let mut out = BufWriter::with_capacity(PORTION, std::io::stdout().lock());
    read(file, |[left, right]| {
        let [a, b] = left.to_le_bytes();
        let [c, d] = right.to_le_bytes();
        out.write_all(&[a, b, c, d]).is_ok() // or nobody listens any more
    })?;
    let _ = out.flush();
    Ok(())
}

/// Read a song from the start, and pass on every sample until `take` says no. Gives how many there were.
fn read(file: &Path, mut take: impl FnMut(Frame) -> bool) -> Result<usize, String> {
    let file = File::open(file).map_err(|_| "That song is no longer on the server.")?;
    let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let format = FormatOptions::default();
    let about = MetadataOptions::default()
        .limit_tag_bytes(Limit::Maximum(LARGEST_EXTRA))
        .limit_visual_bytes(Limit::Maximum(LARGEST_EXTRA));
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), stream, format, about)
        .map_err(|_| NOT_A_SONG)?;
    let track = format.default_track(TrackType::Audio).ok_or(NOT_A_SONG)?;
    let id = track.id;
    let codec = track.codec_params.as_ref().and_then(|codec| codec.audio());
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(codec.ok_or(NOT_A_SONG)?, &AudioDecoderOptions::default())
        .map_err(|_| NOT_A_SONG)?;
    let mut change: Option<(usize, Resampler)> = None;
    let mut samples: Vec<f32> = vec![];
    let mut count = 0;
    // The rest of a damaged song is missing, but what was before can be played.
    while let Ok(Some(packet)) = format.next_packet() {
        if packet.track_id != id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(_) => break,
        };
        let (rate, channels) = (
            decoded.spec().rate() as usize,
            decoded.spec().channels().count(),
        );
        if channels == 0 || decoded.frames() == 0 {
            continue;
        }
        if rate * channels > MOST_SAMPLES {
            return Err(NOT_A_SONG.into());
        }
        if change.as_ref().is_none_or(|(before, _)| *before != rate) {
            change = Some((rate, Resampler::new(rate).ok_or(NOT_A_SONG)?));
        }
        let Some((_, resampler)) = &mut change else {
            continue;
        };
        decoded.copy_to_vec_interleaved(&mut samples);
        for all in samples.chunks_exact(channels) {
            // With more than two, the first ones are front left and front right.
            let frame = [all[0], all[usize::from(channels > 1)]];
            let mut goes_on = true;
            resampler.push(frame, |[left, right]| {
                if goes_on {
                    count += 1;
                    goes_on = take([whole(left), whole(right)]);
                }
            });
            if !goes_on {
                return Ok(count);
            }
        }
    }
    Ok(count)
}

/// A sample from -1 to 1 as a whole number.
fn whole(sample: f32) -> i16 {
    (sample * 32767.0) as i16 // a number that is too large becomes the largest
}

/// Makes a song of any rate one of 48,000 samples a second.
struct Resampler {
    /// So many new samples for every `down` old ones.
    up: usize,
    down: usize,
    /// How much each of the last samples counts, for each place between two of them.
    table: Vec<f32>,
    recent: VecDeque<[f32; 2]>,
    /// Where the next new sample is, after the last old one.
    place: usize,
}

impl Resampler {
    /// `None` for a rate that no song has.
    fn new(rate: usize) -> Option<Self> {
        if !(4_000..=400_000).contains(&rate) {
            return None;
        }
        let common = greatest_common(rate, RATE);
        let (up, down) = (RATE / common, rate / common);
        // Going down, whatever is too high for the new rate has to go, which takes more of them.
        let count = AROUND * rate.div_ceil(RATE);
        if up * count > LARGEST_TABLE {
            return None;
        }
        let keep = (RATE as f64 / rate as f64).min(1.0) * 0.95;
        let middle = (count / 2 - 1) as f64;
        let mut table = Vec::with_capacity(up * count);
        for place in 0..up {
            let center = middle + place as f64 / up as f64;
            let weights: Vec<f64> = (0..count)
                .map(|at| {
                    let away = at as f64 - center;
                    let turn = PI * away * keep;
                    let wave = if turn.abs() < 1e-9 {
                        1.0
                    } else {
                        turn.sin() / turn
                    };
                    wave * (PI * away / count as f64).cos().max(0.0).powi(2)
                })
                .collect();
            let all: f64 = weights.iter().sum();
            table.extend(weights.iter().map(|weight| (weight / all) as f32));
        }
        Some(Self {
            up,
            down,
            table,
            recent: std::iter::repeat_n([0.0; 2], count).collect(),
            place: 0,
        })
    }

    /// Take one more sample, and give out the new ones that are ready.
    fn push(&mut self, frame: [f32; 2], mut give: impl FnMut([f32; 2])) {
        if self.up == self.down {
            give(frame);
            return;
        }
        self.recent.pop_front();
        self.recent.push_back(frame);
        let count = self.recent.len();
        while self.place < self.up {
            let weights = &self.table[self.place * count..][..count];
            let mut sum = [0.0; 2];
            for ([left, right], weight) in self.recent.iter().zip(weights) {
                sum[0] += left * weight;
                sum[1] += right * weight;
            }
            give(sum);
            self.place += self.down;
        }
        self.place -= self.up;
    }
}

fn greatest_common(a: usize, b: usize) -> usize {
    if b == 0 { a } else { greatest_common(b, a % b) }
}

/// Songs for the tests, here and of the rest.
#[cfg(test)]
pub(super) mod tests {
    use super::*;

    static GOES_ON: AtomicBool = AtomicBool::new(false);

    /// A WAV file with one tone on the left, and nothing on the right.
    pub fn tone(rate: u32, seconds: f64, hz: f64) -> Vec<u8> {
        let count = (f64::from(rate) * seconds) as u32;
        let mut file = b"RIFF".to_vec();
        file.extend((36 + count * 4).to_le_bytes());
        file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        file.extend(rate.to_le_bytes());
        file.extend((rate * 4).to_le_bytes());
        file.extend(b"\x04\0\x10\0data");
        file.extend((count * 4).to_le_bytes());
        for at in 0..count {
            let wave = (f64::from(at) * hz * 2.0 * PI / f64::from(rate)).sin();
            file.extend(((wave * 16000.0) as i16).to_le_bytes());
            file.extend([0, 0]);
        }
        file
    }

    fn kept(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let name = format!("firewalker-song-{name}-{}", std::process::id());
        let file = std::env::temp_dir().join(name);
        std::fs::write(&file, bytes).unwrap();
        file
    }

    #[test]
    fn songs_of_any_rate_keep_their_length_and_pitch() {
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let file = kept(&rate.to_string(), &tone(rate, 2.0, 1000.0));
            let frames = length(None, &file, &GOES_ON).unwrap();
            assert!(frames.abs_diff(2 * RATE) < 100, "{rate}: {frames}");
            let sound = Sound::default();
            sound.fill(None, &file).unwrap();
            let second = sound.part(RATE / 2, RATE);
            assert_eq!(second.len(), RATE);
            let rises = second.windows(2).filter(|w| w[0][0] < 0 && w[1][0] >= 0);
            let rises = rises.count();
            assert!((999..=1001).contains(&rises), "{rate}: {rises} Hz");
            let loudest = second.iter().map(|f| f[0]).max().unwrap();
            assert!((15_500..16_500).contains(&loudest), "{rate}: {loudest}");
            assert!(second.iter().all(|f| f[1] == 0), "the right is silent");
            assert!(sound.is_over(frames + 100) && !sound.is_over(RATE));
            std::fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn songs_of_the_usual_kinds_can_be_played() {
        for kind in ["mp3", "m4a", "flac"] {
            let file = format!("{}/tests/fixtures/tone.{kind}", env!("CARGO_MANIFEST_DIR"));
            let file = Path::new(&file);
            let frames = length(None, file, &GOES_ON).unwrap();
            // An encoder may add a little silence.
            assert!(
                frames.abs_diff(RATE * 3 / 2) < RATE / 10,
                "{kind}: {frames}"
            );
            let sound = Sound::default();
            sound.fill(None, file).unwrap();
            let some = sound.part(RATE / 4, RATE);
            let rises = some.windows(2).filter(|w| w[0][0] < 0 && w[1][0] >= 0);
            let rises = rises.count();
            assert!((995..=1005).contains(&rises), "{kind}: {rises} Hz");
        }
    }

    #[test]
    fn what_is_too_high_for_the_new_rate_goes() {
        let file = kept("high", &tone(96_000, 1.0, 30_000.0));
        let sound = Sound::default();
        sound.fill(None, &file).unwrap();
        let loudest = sound.part(1000, RATE / 2).iter().map(|f| f[0]).max();
        assert!(loudest < Some(200), "{loudest:?}");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn what_is_not_a_song_says_so() {
        for (name, bytes) in [
            ("empty", vec![]),
            ("text", b"Just some words. ".repeat(500)),
            ("short", tone(48_000, 0.1, 440.0)),
            ("cut", tone(48_000, 1.0, 440.0)[..60].to_vec()),
            ("odd", tone(383_999, 1.0, 440.0)),
            ("too much", tone(384_000, 1.0, 440.0)),
        ] {
            let file = kept(name, &bytes);
            assert_eq!(
                length(None, &file, &GOES_ON).unwrap_err(),
                NOT_A_SONG,
                "{name}"
            );
            std::fs::remove_file(file).unwrap();
        }
        assert!(length(None, Path::new("no such song"), &GOES_ON).is_err());
    }

    #[test]
    fn a_check_that_is_cut_short_says_no_length() {
        let file = kept("stopping", &tone(48_000, 5.0, 440.0));
        let stopped = length(None, &file, &AtomicBool::new(true));
        assert!(stopped.unwrap_err().contains("server stopped"));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_song_nobody_wants_is_not_read_to_its_end() {
        let file = kept("unwanted", &tone(48_000, 5.0, 440.0));
        let sound = Sound::default();
        sound.give_up();
        sound.fill(None, &file).unwrap();
        assert!(sound.part(0, RATE).len() < 10);
        std::fs::remove_file(file).unwrap();
    }
}
