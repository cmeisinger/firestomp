//! What switches a preset's blocks and moves their controls: footswitches,
//! expression pedals, MIDI and snapshots.

use serde::{Deserialize, Serialize};

use crate::device::{Param, Result, checked_name};

/// How many footswitches an XL can give something to do.
pub const FOOTSWITCHES: u8 = 8;
/// How many expression pedals it takes.
const PEDALS: u8 = 2;
/// The highest number of a MIDI control. HX Edit has 0 stand for none.
const MOST_CC: u8 = 127;
/// The most letters in a footswitch's name.
const LONGEST_NAME: usize = 16;
/// How many colors a footswitch can have, with 0 for the color of its block. The
/// app has their names, in the order of HX Edit's list.
const COLORS: u8 = 12;

/// Why a cab is not switched by itself.
pub const WITH_ITS_AMP: &str = "A cab switches on and off with its amp.";
/// Why there is nothing to set up about a footswitch.
pub const NOTHING_ON_IT: &str = "That footswitch has nothing to do in this preset.";
/// Why a control has no ends to move.
pub const NO_TRAVEL: &str = "Nothing moves that control between two values.";

/// Something that switches a block, or moves a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "number", rename_all = "snake_case")]
pub enum Controller {
    /// An expression pedal, from 1.
    Pedal(u8),
    /// From 1.
    Footswitch(u8),
    /// The number of a MIDI control.
    Midi(u8),
    /// Each snapshot has a value of its own.
    Snapshots,
}

impl Controller {
    /// Refuse what an XL does not have.
    pub fn check(self) -> Result<()> {
        let is_there = match self {
            Self::Pedal(number) => (1..=PEDALS).contains(&number),
            Self::Footswitch(number) => (1..=FOOTSWITCHES).contains(&number),
            Self::Midi(cc) => (1..=MOST_CC).contains(&cc),
            Self::Snapshots => true,
        };
        is_there
            .then_some(())
            .ok_or_else(|| "The pedal has no such controller.".into())
    }
}

/// How far a control is moved, in its own units.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Travel {
    pub min: f32,
    pub max: f32,
    /// Both as the pedal would write them, if that is known.
    pub min_text: Option<String>,
    pub max_text: Option<String>,
}

impl Travel {
    /// All the way, as for a control that was just assigned.
    pub fn whole(param: &Param) -> Self {
        Self {
            min: param.min,
            max: param.max,
            min_text: None,
            max_text: None,
        }
    }
}

/// One of the two ends of a control's travel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Min,
    Max,
}

/// That something switches a block, or moves one of its controls.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Assignment {
    pub block: u32,
    /// `None` when it switches the block on and off.
    pub param: Option<u32>,
    pub controller: Controller,
    /// `None` for a switch, and for what snapshots change.
    pub travel: Option<Travel>,
}

/// How a footswitch behaves in this preset, whatever it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Footswitch {
    /// From 1.
    pub number: u8,
    /// `None` for the name of what it does.
    pub name: Option<String>,
    /// Only while it is held down.
    pub momentary: bool,
    /// Its place in HX Edit's list of colors.
    pub color: u8,
}

impl Footswitch {
    /// One that nobody has changed.
    pub fn new(number: u8) -> Self {
        Self {
            number,
            name: None,
            momentary: false,
            color: 0,
        }
    }

    /// The same as the pedal can keep it, or why not.
    pub fn checked(mut self) -> Result<Self> {
        Controller::Footswitch(self.number).check()?;
        if self.color >= COLORS {
            return Err("There is no such color.".into());
        }
        if let Some(name) = &self.name {
            self.name = Some(checked_name("A footswitch", name, LONGEST_NAME)?.into());
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_an_xl_has_can_be_assigned() {
        use Controller::{Footswitch, Midi, Pedal, Snapshots};
        for there in [
            Pedal(1),
            Pedal(2),
            Footswitch(8),
            Midi(1),
            Midi(127),
            Snapshots,
        ] {
            assert_eq!(there.check(), Ok(()), "{there:?}");
        }
        for not_there in [
            Pedal(0),
            Pedal(3),
            Footswitch(0),
            Footswitch(9),
            Midi(0),
            Midi(128),
        ] {
            assert!(not_there.check().is_err(), "{not_there:?}");
        }
    }

    #[test]
    fn a_footswitch_is_kept_as_the_pedal_can() {
        let named = |name: &str| Footswitch {
            name: Some(name.into()),
            ..Footswitch::new(1)
        };
        assert_eq!(named(" Solo ").checked(), Ok(named("Solo")));
        assert!(named("0123456789abcdefg").checked().is_err());
        assert!(Footswitch::new(9).checked().is_err());
        let color = |color| {
            Footswitch {
                color,
                ..Footswitch::new(1)
            }
            .checked()
        };
        assert!(color(11).is_ok() && color(12).is_err());
    }
}
