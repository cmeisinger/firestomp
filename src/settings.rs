//! The settings of the pedal itself that the app shows: those HX Edit has for an
//! XL under Preferences, on its pages Device Settings and Preset/IR.
//!
//! The pedal knows them by number. The numbers, names and choices are from HX Edit.

use std::collections::BTreeMap;

use serde::Serialize;

/// Where each setting stands: its number, and which of its choices it has.
pub type Settings = BTreeMap<u32, u8>;

/// Which page of the app a setting is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Page {
    /// Device settings.
    Settings,
    /// Presets and IRs.
    Preferences,
}

/// One setting, and what it can be.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Setting {
    pub id: u32,
    pub page: Page,
    pub name: &'static str,
    /// What it does, for people.
    pub note: &'static str,
    /// In the order the pedal numbers them.
    pub choices: &'static [&'static str],
}

/// All of them, in HX Edit's order.
pub const SHOWN: [Setting; 6] = [
    Setting {
        id: 27,
        page: Page::Preferences,
        name: "Preset numbering",
        note: "How the pedal and this app number the presets.",
        choices: &["01A to 32D", "000 to 127"],
    },
    Setting {
        id: 95,
        page: Page::Settings,
        name: "EXP/FS Tip",
        note: "What is on the tip of the EXP/FS jack: an expression pedal or a footswitch.",
        choices: &["EXP 1", "FS4"],
    },
    Setting {
        id: 96,
        page: Page::Settings,
        name: "EXP/FS Ring",
        note: "The same for its ring.",
        choices: &["EXP 2", "FS5"],
    },
    Setting {
        id: 129,
        page: Page::Settings,
        name: "Tap Function",
        note: "What the TAP footswitch does.",
        choices: &["Tap/Tuner", "All Bypass"],
    },
    Setting {
        id: 130,
        page: Page::Settings,
        name: "FS7 Function",
        note: "What footswitch 7 does.",
        choices: &[
            "Tap/Tuner",
            "Stomp 7",
            "Bank Up",
            "Bank Down",
            "Preset Up",
            "Preset Down",
            "Snapshot Up",
            "Snapshot Down",
            "All Bypass",
            "Toggle EXP",
        ],
    },
    Setting {
        id: 131,
        page: Page::Settings,
        name: "FS8 Function",
        note: "What footswitch 8 does.",
        choices: &[
            "Tap/Tuner",
            "Stomp 8",
            "Bank Up",
            "Bank Down",
            "Preset Up",
            "Preset Down",
            "Snapshot Up",
            "Snapshot Down",
            "All Bypass",
            "Toggle EXP",
        ],
    },
];

/// Why a setting is not changed to something it cannot be.
pub const NOT_A_CHOICE: &str = "The pedal has no such setting.";

/// How a new XL is set up, for the pretend one.
pub fn new_pedal() -> Settings {
    Settings::from([(27, 0), (95, 0), (96, 1), (129, 0), (130, 8), (131, 9)])
}

/// Whether a setting has this choice.
pub fn has_choice(id: u32, value: u8) -> bool {
    let found = SHOWN.iter().find(|setting| setting.id == id);
    found.is_some_and(|setting| usize::from(value) < setting.choices.len())
}
