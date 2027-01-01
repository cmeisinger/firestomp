//! The pedal as a sound card, which it also is over USB, and whose turn it is to use it.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::pitch::RATE;
use crate::xl::DRY;

/// Where Linux tells about its sound cards.
pub(crate) const CARDS: &str = "/proc/asound";
/// Line 6, as the first half of what a USB device says it is.
const LINE_6: &str = "0e41:";
/// Each sample of a channel is a whole number of this many bytes.
pub(crate) const SAMPLE: usize = 4;

/// Whose turn it is to send the pedal sound, as only one program can. The tuner goes first. A recording needs it too,
/// as the pedal is only heard while it is sent something.
#[derive(Clone, Default)]
pub struct Turn {
    /// How many tuners are open, or want to be.
    tuners: Arc<AtomicUsize>,
    taken: Arc<Mutex<()>>,
    /// Whether an idea is being recorded, or is about to be.
    is_recording: Arc<AtomicBool>,
}

impl Turn {
    /// Wait until a track that plays has let go, which it does when it hears of this.
    pub(crate) fn of_the_tuner(&self) -> TunersTurn<'_> {
        self.tuners.fetch_add(1, Ordering::SeqCst);
        TunersTurn {
            _taken: self.taken.lock().unwrap_or_else(PoisonError::into_inner),
            turn: self,
        }
    }

    /// Begin to play or to record, unless the tuner is open.
    pub(crate) fn of_a_track(&self) -> Option<MutexGuard<'_, ()>> {
        let taken = self.taken.try_lock().ok()?;
        (!self.is_tuner_waiting()).then_some(taken)
    }

    /// Whether the tuner is open, or waits for a track to let go.
    pub(crate) fn is_tuner_waiting(&self) -> bool {
        self.tuners.load(Ordering::SeqCst) > 0
    }

    /// Whether no track may begin, as an idea is being recorded.
    pub(crate) fn is_recording(&self) -> bool {
        self.is_recording.load(Ordering::SeqCst)
    }

    pub(crate) fn set_recording(&self, is_recording: bool) {
        self.is_recording.store(is_recording, Ordering::SeqCst);
    }
}

/// Lasts until the tuner is closed.
pub(crate) struct TunersTurn<'a> {
    _taken: MutexGuard<'a, ()>,
    turn: &'a Turn,
}

impl Drop for TunersTurn<'_> {
    fn drop(&mut self) {
        self.turn.tuners.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The pedal, as a sound card of this computer.
#[derive(Debug, PartialEq)]
pub(crate) struct Card {
    pub number: u32,
    /// How many channels come from it.
    pub channels: usize,
    /// How many go to it.
    pub outputs: usize,
}

/// Look for a Line 6 pedal that has the channel with the guitar.
pub(crate) fn find_card(cards: &Path) -> Option<Card> {
    let folders = std::fs::read_dir(cards).ok()?;
    let mut folders: Vec<PathBuf> = folders.flatten().map(|f| f.path()).collect();
    folders.sort();
    folders.iter().find_map(|folder| {
        let number = folder.file_name()?.to_str()?.strip_prefix("card")?;
        let number = number.parse().ok()?;
        let id = std::fs::read_to_string(folder.join("usbid")).ok()?;
        if !id.starts_with(LINE_6) {
            return None;
        }
        let about = std::fs::read_to_string(folder.join("stream0")).ok()?;
        let (playback, capture) = about.split_once("Capture:")?;
        let (channels, outputs) = (channels_in(capture)?, channels_in(playback)?);
        (channels > DRY).then_some(Card {
            number,
            channels,
            outputs,
        })
    })
}

fn channels_in(about: &str) -> Option<usize> {
    let (_, channels) = about.split_once("Channels:")?;
    channels.split_whitespace().next()?.parse().ok()
}

/// One of the two programs for sound, for so many channels of the pedal.
pub(crate) fn run(program: &str, card: &Card, channels: usize) -> Command {
    let mut command = Command::new(program);
    command
        .args(["--quiet", "--file-type=raw", "--format=S32_LE"])
        .arg(format!("--device=hw:{},0", card.number))
        .arg(format!("--rate={RATE}"))
        .arg(format!("--channels={channels}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// It may have stopped by itself. Either way, nothing of it stays behind.
pub(crate) fn stop(program: &mut Child) {
    let _ = program.kill();
    let _ = program.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_makes_way_for_the_tuner() {
        let turn = Turn::default();
        let track = turn.of_a_track().unwrap();
        assert!(turn.of_a_track().is_none(), "one at a time");
        std::thread::scope(|scope| {
            let tuner = scope.spawn(|| drop(turn.of_the_tuner()));
            while !turn.is_tuner_waiting() {
                std::thread::yield_now();
            }
            assert!(!tuner.is_finished(), "the track has not let go yet");
            drop(track);
        });
        let tuner = turn.of_the_tuner();
        assert!(turn.of_a_track().is_none());
        drop(tuner);
        assert!(turn.of_a_track().is_some());
    }

    const STREAM: &str = "LINE 6 HX Stomp XL : USB Audio\n\nPlayback:\n    Channels: 6\n\nCapture:\n    Channels: 8\n";

    /// A folder like the one Linux has, with these cards.
    fn cards(name: &str, all: &[(&str, &str, &str)]) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("firewalker-cards-{name}-{}", std::process::id()));
        for (card, id, stream) in all {
            let card = folder.join(card);
            std::fs::create_dir_all(&card).unwrap();
            std::fs::write(card.join("usbid"), id).unwrap();
            std::fs::write(card.join("stream0"), stream).unwrap();
        }
        folder
    }

    #[test]
    fn the_pedal_is_found_among_the_sound_cards() {
        let folder = cards(
            "found",
            &[
                ("card0", "1234:0001", STREAM),
                ("card2", "0e41:4253", STREAM),
            ],
        );
        let card = Card {
            number: 2,
            channels: 8,
            outputs: 6,
        };
        assert_eq!(find_card(&folder), Some(card));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_card_without_the_guitars_channel_is_no_use() {
        let few = STREAM.replace("Channels: 8", "Channels: 4");
        let folder = cards(
            "few",
            &[("card0", "1234:0001", STREAM), ("card1", "0e41:0001", &few)],
        );
        assert_eq!(find_card(&folder), None);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(find_card(Path::new("/no/such/folder")), None);
    }
}
