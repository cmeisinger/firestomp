//! Control a Line 6 HX pedal from a phone.
//!
//! `device` says what a pedal can do, `sim` is a pretend one, `engine` owns the
//! pedal on a thread of its own, and `web` serves the phone app.

pub mod assignments;
pub mod backup;
pub mod calm;
pub mod card;
pub mod connections;
pub mod device;
pub mod edits;
pub mod engine;
pub mod exchange;
pub mod favorites;
pub mod files;
pub mod fingerprint;
pub mod firmware;
pub mod ideas;
pub mod keeping;
pub mod kept_blocks;
pub mod line6;
pub mod log;
pub mod models;
pub mod mute;
pub mod my_gear;
pub mod new_blocks;
pub mod notes;
pub mod offline_edits;
pub mod passcode;
pub mod pedal;
pub mod pitch;
pub mod ready;
pub mod releases;
pub mod remote;
pub mod responses;
pub mod s3;
pub mod setlists;
pub mod settings;
pub mod sim;
pub mod strobe;
pub mod tracks;
pub mod tuner;
pub mod undo;
pub mod unsaved;
pub mod usage;
pub mod ways;
pub mod web;
pub mod wifi;
pub mod xl;
