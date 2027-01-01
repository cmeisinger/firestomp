//! Where the pedal keeps a control's value, and as what kind of number.

use hx_proto::Preset;
use hx_proto::msgpack::Value;

use crate::device::Param;

/// Added to a slot's number for the cab that shares it with an amp.
pub(super) const SECOND_HALF: u32 = 0x100;

/// Where the pedal keeps a control.
#[derive(Clone, Copy)]
pub(super) struct Knob {
    pub(super) slot: usize,
    /// On the cab that shares the slot, not the amp.
    pub(super) second: bool,
    pub(super) index: usize,
}

impl Knob {
    /// From the block and control as the app numbers them.
    pub(super) fn new(block: u32, param: u32) -> Self {
        Self {
            slot: (block % SECOND_HALF) as usize,
            second: block >= SECOND_HALF,
            index: param as usize,
        }
    }

    /// The block as the app numbers it.
    pub(super) fn block(self) -> u32 {
        self.slot as u32 + if self.second { SECOND_HALF } else { 0 }
    }
}

/// Whether a control's stored value is found where a change to it would go, and
/// is the one on show.
pub fn can_turn(preset: &Preset, block: u32, param: &Param) -> bool {
    stored_value(preset, Knob::new(block, param.id))
        .and_then(|stored| Some((stored, in_kind(stored, param.value)?)))
        .is_some_and(|(stored, sent)| match (stored, &sent) {
            (Value::F32(a), Value::F32(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (a, b) => a.as_i64() == b.as_i64(),
        })
}

const PATH: i64 = 0;
const SLOTS: i64 = 22;
const CONTENTS: i64 = 20;
const FIRST_MODEL: i64 = 11;
const SECOND_MODEL: i64 = 12;
const VALUES: i64 = 4;

/// Where a preset keeps what is in a slot, to change it there.
pub(super) fn slot_contents(tone: &mut Value, slot: usize) -> Option<&mut Value> {
    match tone.at_mut(&[PATH, SLOTS])? {
        Value::Array(slots) => slots.get_mut(slot)?.get_mut(CONTENTS),
        _ => None,
    }
}

/// Where it keeps the controls of the block that this one is on, to change them there.
pub(super) fn values_of(tone: &mut Value, knob: Knob) -> Option<&mut Vec<Value>> {
    let model = if knob.second {
        SECOND_MODEL
    } else {
        FIRST_MODEL
    };
    match slot_contents(tone, knob.slot)?.at_mut(&[model, VALUES])? {
        Value::Array(values) => Some(values),
        _ => None,
    }
}

/// A control's value exactly as the pedal keeps it.
pub(super) fn stored_value(preset: &Preset, knob: Knob) -> Option<&Value> {
    fn at(value: &Value, index: usize) -> Option<&Value> {
        match value {
            Value::Array(items) => items.get(index),
            _ => None,
        }
    }
    let slots = preset.tone.get(PATH)?.get(SLOTS)?;
    let model = if knob.second {
        SECOND_MODEL
    } else {
        FIRST_MODEL
    };
    let values = at(slots, knob.slot)?
        .get(CONTENTS)?
        .get(model)?
        .get(VALUES)?;
    at(values, knob.index)
}

/// A number as the same kind of value as one the pedal already holds. It
/// refuses, say, a fraction where it keeps a yes or no.
pub(super) fn in_kind(stored: &Value, value: f32) -> Option<Value> {
    match stored {
        Value::Bool(_) => Some(Value::Bool(value >= 0.5)),
        Value::F32(_) | Value::F64(_) => Some(Value::F32(value)),
        Value::Int(_) | Value::UInt(_) | Value::Wide(..) | Value::WideInt(..) => {
            Some(Value::Int(value.round() as i64))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_sent_as_the_kind_the_pedal_keeps() {
        assert_eq!(in_kind(&Value::Bool(false), 1.0), Some(Value::Bool(true)));
        assert_eq!(in_kind(&Value::Int(3), 4.0), Some(Value::Int(4)));
        assert_eq!(in_kind(&Value::F32(0.1), 0.5), Some(Value::F32(0.5)));
        assert_eq!(in_kind(&Value::Nil, 0.5), None);
    }
}
