//! The pedal's global settings, which it knows by number.

use std::ops::Range;

use hx_proto::msgpack::Value;
use serde_json::Value as Json;

use super::link::Link;
use crate::settings::{SHOWN, Settings, has_choice};

/// The tempo's number.
pub(super) const TEMPO: i64 = 16;
/// The numbers that can be settings. An XL (firmware 3.80) knows 154 of them.
pub(super) const SETTINGS: Range<i64> = 0..256;
/// Numbers for what the pedal is doing, not how it is set up: the tempo and
/// number of the preset that is playing, and where its volume knob stands.
pub(super) const NOT_SETTINGS: [i64; 3] = [TEMPO, 28, 157];

/// Put one setting back. False if the pedal would not have it, as for one that
/// only says what is plugged in.
pub(super) fn write_setting(link: &mut Link, id: i64, value: &Json) -> hx_usb::Result<bool> {
    let Some(sent) = link.setting(id)?.and_then(|now| setting_value(&now, value)) else {
        return Ok(false);
    };
    if !link.set(id, sent)? {
        return Ok(false);
    }
    let now = link.setting(id)?;
    Ok(now.and_then(|now| setting_json(&now)).as_ref() == Some(value))
}

/// Where the settings the app shows stand. Those a pedal does not have are left out.
pub(super) fn read_shown(link: &mut Link) -> hx_usb::Result<Settings> {
    let mut settings = Settings::new();
    for setting in SHOWN {
        let value = match link.setting(setting.id.into())? {
            Some(Value::Bool(on)) => Some(u8::from(on)),
            Some(other) => other.as_i64().and_then(|n| u8::try_from(n).ok()),
            None => None,
        };
        if let Some(value) = value.filter(|value| has_choice(setting.id, *value)) {
            settings.insert(setting.id, value);
        }
    }
    Ok(settings)
}

/// Give a setting another of its choices. False if the pedal would not have it.
pub(super) fn choose(link: &mut Link, id: u32, value: u8) -> hx_usb::Result<bool> {
    let id = id.into();
    let kept = match link.setting(id)? {
        Some(Value::Bool(_)) => Json::from(value == 1),
        _ => Json::from(value),
    };
    write_setting(link, id, &kept)
}

/// A setting as it is kept in a file. `None` for a kind that no setting has.
pub(super) fn setting_json(value: &Value) -> Option<Json> {
    match value {
        Value::Bool(on) => Some((*on).into()),
        Value::F32(number) => Some(f64::from(*number).into()),
        Value::F64(number) => Some((*number).into()),
        Value::Str(text) => Some(text.as_str().into()),
        other => other.as_i64().map(Into::into),
    }
}

/// The way back, as the same kind of value as the pedal has there now. It
/// refuses any other. `None` if the file has something else.
pub(super) fn setting_value(now: &Value, kept: &Json) -> Option<Value> {
    match now {
        Value::Bool(_) => kept.as_bool().map(Value::Bool),
        Value::F32(_) if kept.is_f64() => kept.as_f64().map(|number| Value::F32(number as f32)),
        Value::F64(_) if kept.is_f64() => kept.as_f64().map(Value::F64),
        Value::Str(_) => kept.as_str().map(|text| Value::Str(text.into())),
        Value::F32(_) | Value::F64(_) => None,
        other => other.as_i64().and(kept.as_i64()).map(Value::Int),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_setting_comes_back_from_its_file_as_it_was() {
        for value in [
            Value::Bool(true),
            Value::F32(-0.1),
            Value::F32(120.0),
            Value::F64(0.1),
            Value::Int(-7),
            Value::Str("PRESETS".into()),
        ] {
            let text = serde_json::to_string(&setting_json(&value).unwrap()).unwrap();
            let kept = serde_json::from_str(&text).unwrap();
            assert_eq!(setting_value(&value, &kept), Some(value));
        }
        assert_eq!(setting_json(&Value::Nil), None);
        for (now, kept) in [
            (Value::Bool(true), Json::from(1)),
            (Value::F32(0.0), Json::from(1)),
            (Value::F64(0.0), Json::from("1")),
            (Value::Int(0), Json::from(1.5)),
            (Value::Nil, Json::from(1)),
        ] {
            assert_eq!(setting_value(&now, &kept), None, "{now:?} {kept}");
        }
    }
}
