//! Which footswitch, pedal or MIDI control does what in a preset, and changing that.
//!
//! A preset has a list for each controller. The first is for none, then two expression
//! pedals, the footswitches, MIDI and snapshots: 13 on an XL, which has 8 footswitches.
//! What the USB library sends is for an HX Stomp, which has 5. On an XL its number for
//! MIDI is footswitch 6, so everything here counts the lists first.

use std::time::{Duration, Instant};

use hx_proto::Preset;
use hx_proto::msgpack::Value;
use hx_usb::Error;

use super::changes::{CHANGING, Pair, models_in};
use super::link::Link;
use super::values::{Knob, SECOND_HALF};
use crate::assignments::{Assignment, Controller, Footswitch, Travel};
use crate::device::Result;
use crate::models::Models;
use crate::xl::FOOTSWITCHES;

/// How long to wait for the pedal to show what it was asked for.
const TAKES: Duration = Duration::from_secs(2);

/// Why nothing seems to have happened.
const NOT_TAKEN: &str = "The pedal did not make that change.";

/// Where a preset keeps the lists of the controllers.
const CONTROLLERS: i64 = 4;
/// Lists that are not for a footswitch: none, two pedals, MIDI and snapshots.
const OTHERS: usize = 5;
/// In one of those: what it is about.
const WHAT: i64 = 1;
/// And in that: the MIDI control, both ends, the block, the control, and what is there
/// instead when the block is switched.
const CC: i64 = 1;
const MIN: i64 = 2;
const MAX: i64 = 3;
const BLOCK: i64 = 5;
const CONTROL: i64 = 6;
const BYPASS: i64 = 9;

/// Which control: whether it is on the cab that shares the slot, its number, and whether
/// that counts something else than the block's controls.
const SECOND: i64 = 28;
const INDEX: i64 = 29;
const IS_OTHER: i64 = 41;

/// Where a preset keeps the lists of the footswitches.
const SWITCHES: [i64; 2] = [3, 8];
/// In one of those: what it does, and how it behaves.
const DOES: i64 = 11;
const MOMENTARY: i64 = 12;
const IS_NAMED: i64 = 13;
const NAME: i64 = 14;
const HAS_COLOR: i64 = 15;
const COLOR: i64 = 16;
/// In what it does: of which kind that is, and the block.
const KIND: i64 = 0;
const SWITCHES_BLOCK: i64 = 1;
const SWITCHED: i64 = 8;

fn list(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn number(value: Option<&Value>) -> Option<u32> {
    value
        .and_then(Value::as_i64)
        .and_then(|n| n.try_into().ok())
}

/// What each footswitch does.
fn switch_lists(preset: &Preset) -> Option<&Value> {
    let [section, lists] = SWITCHES;
    preset.tone.get(section)?.get(lists)
}

/// A name as the pedal keeps it, with a zero at the end. The USB library takes that for bytes.
fn text(value: &Value) -> Option<String> {
    let bytes = value
        .as_raw()
        .or_else(|| value.as_str().map(str::as_bytes))?;
    let name = String::from_utf8_lossy(bytes);
    Some(name.trim_end_matches('\0').into())
}

/// Yes and no are ends too.
fn end(value: Option<&Value>) -> Option<f32> {
    match value? {
        Value::Bool(on) => Some(f32::from(u8::from(*on))),
        Value::Int(whole) => Some(*whole as f32),
        other => other.as_f32(),
    }
}

/// How many footswitches the preset has a list for.
fn switches_in(preset: &Preset) -> u8 {
    let lists = list(preset.tone.get(CONTROLLERS)).len();
    let switches = lists.checked_sub(OTHERS).and_then(|n| n.try_into().ok());
    switches.unwrap_or(FOOTSWITCHES)
}

/// The number of a controller's list, if there is one.
pub(super) fn place_of(preset: &Preset, controller: Controller) -> Option<i64> {
    let switches = switches_in(preset);
    let place = match controller {
        Controller::Pedal(number) => number,
        Controller::Footswitch(number) if number > switches => return None,
        Controller::Footswitch(number) => 2 + number,
        Controller::Midi(_) => 3 + switches,
        Controller::Snapshots => 4 + switches,
    };
    Some(place.into())
}

/// Whose list has this number.
fn controller_at(switches: u8, place: usize, cc: Option<u32>) -> Option<Controller> {
    let place = u8::try_from(place).ok()?;
    Some(match place.checked_sub(3) {
        None if place > 0 => Controller::Pedal(place),
        None => return None,
        Some(switch) if switch < switches => Controller::Footswitch(switch + 1),
        Some(after) if after == switches => Controller::Midi(cc?.try_into().ok()?),
        Some(after) if after == switches + 1 => Controller::Snapshots,
        Some(_) => return None,
    })
}

/// All that is assigned in a preset, block by block. What it is not clear about is left out.
pub fn assignments_of(preset: &Preset) -> Vec<Assignment> {
    let switches = switches_in(preset);
    let mut found = vec![];
    for (place, entries) in list(preset.tone.get(CONTROLLERS)).iter().enumerate() {
        for what in list(Some(entries)).iter().filter_map(|e| e.get(WHAT)) {
            let controller = controller_at(switches, place, number(what.get(CC)));
            let (Some(controller), Some(slot)) = (controller, number(what.get(BLOCK))) else {
                continue;
            };
            if what.get(BYPASS).is_some() {
                found.push(Assignment {
                    block: slot,
                    param: None,
                    controller,
                    travel: None,
                });
                continue;
            }
            let control = what.get(CONTROL);
            let of = |key| control.and_then(|c| c.get(key));
            let is_other = of(IS_OTHER).and_then(Value::as_bool) == Some(true);
            let Some(param) = number(of(INDEX)).filter(|_| !is_other) else {
                continue;
            };
            let travel = (end(what.get(MIN)), end(what.get(MAX)));
            found.push(Assignment {
                block: slot + number(of(SECOND)).unwrap_or(0) * SECOND_HALF,
                param: Some(param),
                controller,
                travel: match travel {
                    (Some(min), Some(max)) if controller != Controller::Snapshots => Some(Travel {
                        min,
                        max,
                        min_text: None,
                        max_text: None,
                    }),
                    _ => None,
                },
            });
        }
    }
    // A footswitch that switches a block is only in its own list.
    for (place, entries) in list(switch_lists(preset)).iter().enumerate() {
        for does in list(Some(entries)).iter().filter_map(|e| e.get(DOES)) {
            if does.get(KIND).and_then(Value::as_i64) == Some(SWITCHES_BLOCK)
                && let Some(block) = number(does.get(SWITCHED))
            {
                found.push(Assignment {
                    block,
                    param: None,
                    controller: Controller::Footswitch(place as u8 + 1),
                    travel: None,
                });
            }
        }
    }
    found.sort_by_key(|a| (a.block, a.param, a.controller));
    found
}

/// The footswitches that do something in a preset, and how they behave.
pub fn footswitches_of(preset: &Preset) -> Vec<Footswitch> {
    let lists = list(switch_lists(preset)).iter().enumerate();
    lists
        .filter_map(|(place, entries)| {
            let entry = list(Some(entries)).first()?;
            let is = |key| entry.get(key).and_then(Value::as_bool) == Some(true);
            Some(Footswitch {
                number: place as u8 + 1,
                name: entry.get(NAME).filter(|_| is(IS_NAMED)).and_then(text),
                momentary: is(MOMENTARY),
                // The last one that was chosen stays there after it is taken back.
                color: number(entry.get(COLOR).filter(|_| is(HAS_COLOR))).unwrap_or(0) as u8,
            })
        })
        .collect()
}

/// The same assignments, with their ends as the pedal would write them.
pub(super) fn in_words(preset: &Preset, models: &Models) -> Vec<Assignment> {
    let mut found = assignments_of(preset);
    for assignment in &mut found {
        let (Some(travel), Some(param)) = (&mut assignment.travel, assignment.param) else {
            continue;
        };
        let knob = Knob::new(assignment.block, param);
        let model = preset
            .slots
            .get(knob.slot)
            .and_then(|slot| if knob.second { slot.paired } else { slot.model });
        let text = |value| model.and_then(|model| models.text_for(model, knob.index, value));
        travel.min_text = text(travel.min);
        travel.max_text = text(travel.max);
    }
    found
}

/// What to do about one block, or one of its controls.
#[derive(Clone, Copy)]
pub(super) enum Wish {
    /// Have this footswitch switch a block, or none.
    Switch { slot: u32, number: Option<u8> },
    /// The same for a MIDI control.
    Midi { slot: u32, cc: Option<u8> },
    /// Have this move a control, or nothing.
    Control { knob: Knob, to: Option<Controller> },
}

impl Wish {
    /// Whether an assignment is what this is about.
    fn is_about(self, a: &Assignment) -> bool {
        match self {
            Self::Switch { slot, .. } => {
                (a.block, a.param) == (slot, None)
                    && matches!(a.controller, Controller::Footswitch(_))
            }
            Self::Midi { slot, .. } => {
                (a.block, a.param) == (slot, None) && matches!(a.controller, Controller::Midi(_))
            }
            Self::Control { knob, .. } => {
                (a.block, a.param) == (knob.block(), Some(knob.index as u32))
            }
        }
    }

    /// What is to be assigned afterwards.
    fn controller(self) -> Option<Controller> {
        match self {
            Self::Switch { number, .. } => number.map(Controller::Footswitch),
            Self::Midi { cc, .. } => cc.map(Controller::Midi),
            Self::Control { to, .. } => to,
        }
    }
}

/// Assign something, unless what is playing is not what was `shown`. The preset as it is
/// then, once the pedal shows that this happened and nothing else did.
pub(super) fn assign(
    link: &mut Link,
    shown: &[Pair],
    wish: Wish,
) -> hx_usb::Result<Result<Preset>> {
    let before = link.loaded_preset()?;
    if !before.slots.iter().map(models_in).eq(shown.iter().copied()) {
        return Ok(Err(CHANGING.into()));
    }
    let wanted = wish.controller();
    let place = match wanted {
        Some(controller) => match place_of(&before, controller) {
            Some(place) => Some(place),
            None => return Ok(Err("The pedal has no such controller.".into())),
        },
        None => None,
    };
    let assigned = assignments_of(&before);
    match wish {
        Wish::Switch { slot, number } => {
            for old in assigned.iter().filter(|a| wish.is_about(a)) {
                if let Controller::Footswitch(old) = old.controller
                    && Some(old) != number
                {
                    link.release_switch(slot, old)?;
                }
            }
            let is_on = |a: &Assignment| wish.is_about(a) && Some(a.controller) == wanted;
            if let Some(number) = number
                && !assigned.iter().any(is_on)
            {
                link.assign_switch(slot, number)?;
            }
        }
        Wish::Midi { slot, cc } => link.assign_midi(slot, cc)?,
        Wish::Control { knob, .. } => {
            link.assign_control(knob, place)?;
            if let Some(Controller::Midi(cc)) = wanted {
                link.set_cc(knob, cc)?;
            }
        }
    }
    let others = |list: &[Assignment]| -> Vec<Assignment> {
        list.iter().filter(|a| !wish.is_about(a)).cloned().collect()
    };
    until_shown(link, |now| {
        let found = assignments_of(now);
        let about = found.iter().filter(|a| wish.is_about(a));
        about.map(|a| a.controller).eq(wanted) && others(&found) == others(&assigned)
    })
}

/// Have a footswitch behave differently, and see that it does.
pub(super) fn set_footswitch(
    link: &mut Link,
    wanted: &Footswitch,
) -> hx_usb::Result<Result<Preset>> {
    let before = link.loaded_preset()?;
    let found = footswitches_of(&before);
    let Some(now) = found.iter().find(|f| f.number == wanted.number) else {
        return Ok(Err(crate::assignments::NOTHING_ON_IT.into()));
    };
    if now.momentary != wanted.momentary {
        link.set_switch_momentary(wanted.number, wanted.momentary)?;
    }
    if now.name != wanted.name {
        link.set_switch_name(wanted.number, wanted.name.as_deref())?;
    }
    if now.color != wanted.color {
        link.set_switch_color(wanted.number, wanted.color)?;
    }
    until_shown(link, |now| footswitches_of(now).contains(wanted))
}

/// Read what is playing until it is as wanted. The pedal can say yes to a request and do
/// nothing, and may need a moment.
fn until_shown(
    link: &mut Link,
    is_there: impl Fn(&Preset) -> bool,
) -> hx_usb::Result<Result<Preset>> {
    let give_up = Instant::now() + TAKES;
    loop {
        match link.loaded_preset() {
            Ok(now) if is_there(&now) => return Ok(Ok(now)),
            // It answers no while busy.
            Ok(_) | Err(Error::Device(_)) => {}
            Err(error) => return Err(error),
        }
        if Instant::now() > give_up {
            return Ok(Err(NOT_TAKEN.into()));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers in the presets of a real XL, and in those of an HX Stomp.
    #[test]
    fn controllers_are_counted_past_the_footswitches_there_are() {
        use Controller::{Footswitch, Midi, Pedal, Snapshots};
        let read = |switches, place| controller_at(switches, place, Some(20));
        assert_eq!(read(8, 0), None);
        assert_eq!(read(8, 2), Some(Pedal(2)));
        assert_eq!(read(8, 3), Some(Footswitch(1)));
        assert_eq!(read(8, 10), Some(Footswitch(8)));
        assert_eq!(read(8, 11), Some(Midi(20)));
        assert_eq!(read(8, 12), Some(Snapshots));
        assert_eq!(read(8, 13), None);
        assert_eq!(read(5, 8), Some(Midi(20)));
        assert_eq!(read(5, 9), Some(Snapshots));
        assert_eq!(controller_at(8, 11, None), None, "without its number");
    }
}
