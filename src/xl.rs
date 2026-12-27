//! What is so on an HX Stomp XL and may be otherwise on another HX pedal, gathered in one place.
//!
//! Three things are too long for here: the pedal's settings are in `settings`, where a preset keeps
//! everything is in `pedal::layout` and `pedal::assigning`, and what a new block is given is in `sim`.
//! `docs/pedal.md` says how all of it was found out.

use std::ops::Range;

use hx_proto::DeviceProfile;

/// What the pedal calls itself.
pub const NAME: &str = "HX Stomp XL";
/// What the USB library knows about it.
pub const PROFILE: DeviceProfile = hx_proto::HX_STOMP_XL;

/// How many preset slots it has.
pub const PRESETS: usize = 128;
/// Its screen calls them 01A to 32D: 32 banks of A to D.
pub const PER_BANK: usize = 4;
/// How many snapshots each preset has.
pub const SNAPSHOTS: usize = 4;
/// The most blocks a preset holds. An amp and cab sharing one count once.
pub const MOST_BLOCKS: usize = 8;
/// How many impulse responses it has room for.
pub const RESPONSES: u8 = 128;
/// How many footswitches can be given something to do.
pub const FOOTSWITCHES: u8 = 8;
/// How many expression pedals it takes.
pub const PEDALS: u8 = 2;

/// How much it can be sent before it has said it took it. Going over locks it up until its
/// power is pulled. A real one (firmware 3.80) gives this figure in every reply, but the USB
/// library only knows it for the HX Stomp.
pub const SEND_WINDOW: u32 = 0x200;

/// What it announces, as recorded from a real one while it was used.
pub mod announced {
    pub const LOADING: i64 = 8;
    pub const LOADED: i64 = 4;
    pub const SAVED: i64 = 5;
    pub const SNAPSHOT_CHANGING: i64 = 42;
    pub const SNAPSHOT_CHANGED: i64 = 46;
    pub const KNOB: i64 = 30;
    /// A block switched on or off, or given another model.
    pub const BLOCK: i64 = 49;
}

/// What it announces while its tuner is open, without the 8 bytes before it. The value at the end is
/// missing, which makes it unreadable. The number before that changes.
pub const TUNER_OPEN: [u8; 10] = [0x82, 0x69, 0x16, 0x6a, 0x84, 0x52, 0x00, 0x44, 0x0b, 0x79];
/// Opens or closes its tuner, as MIDI: controller 68 on channel 1.
pub const SWITCH_TUNER: &str = "B0 44 7F";

/// The number of the tempo among its settings.
pub const TEMPO: i64 = 16;
/// The numbers that can be settings. Firmware 3.80 knows 154 of them.
pub const SETTINGS: Range<i64> = 0..256;
/// Numbers for what the pedal is doing, not how it is set up: the tempo and
/// number of the preset that is playing, and where its volume knob stands.
pub const NOT_SETTINGS: [i64; 3] = [TEMPO, 28, 157];

/// As a sound card: the two channels with its own sound, counted from 0.
pub const SOUND: [usize; 2] = [0, 1];
/// The channel that has the guitar as it comes in. Line 6 calls it USB 5.
pub const DRY: usize = 4;

/// The software that files for HX Edit are written for, 3.80, as HX Edit writes it.
pub const FILE_VERSION: u32 = 0x0380_0000;
/// Line 6's public list of firmware for it.
pub const FIRMWARE_LIST: &str = "https://line6.com/software/index.html\
                                 ?hardware=HX%20Stomp%20XL&name=Flash%20Memory&os=All&submit_form=set";
/// How a release in that list says that it is for this pedal.
pub const FIRMWARE_FOR: &str = "<b>HX Stomp XL</b>";
