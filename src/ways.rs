//! How HX Edit writes values, as rules that the page can follow while the server is away.
//!
//! `hx_catalog` can write a value, but does not say how it does that. These rules are read from the same file, and the
//! tests of the app compare what comes out with what the server writes.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An entry of `HelixControls.json`, or what it takes from another one.
#[derive(Debug, Clone, Deserialize)]
struct Entry {
    alias: Option<String>,
    #[serde(rename = "dspToDisplayScale")]
    factor: Option<f32>,
    #[serde(rename = "dspToDisplayIntegerOffset")]
    plus: Option<f32>,
    format: Option<Format>,
    #[serde(rename = "formatUnits")]
    with_unit: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Format {
    One(String),
    Names(Vec<String>),
    Ranges(Vec<Range>),
}

#[derive(Debug, Clone, Deserialize)]
struct Range {
    #[serde(rename = "lowerBound")]
    from: f32,
    #[serde(rename = "upperBound")]
    below: f32,
    format: Option<String>,
    #[serde(rename = "formatUnits")]
    with_unit: Option<String>,
    #[serde(rename = "unitsMultiplier")]
    factor: Option<f32>,
}

/// How the values of a knob are written.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Way {
    /// A word for each whole number, from `first` on.
    Words { first: f32, words: Vec<String> },
    /// The value times `factor`, and `plus`, in the first of the `pieces` that it is in.
    Number {
        factor: f32,
        plus: f32,
        pieces: Vec<Piece>,
    },
}

/// How numbers from `from` up to `below` are written, if there are such limits.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Piece {
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    below: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    factor: Option<f32>,
    /// Such as `%+.1f dB`. Without one it is a number with up to two decimals.
    #[serde(skip_serializing_if = "Option::is_none")]
    pattern: Option<String>,
}

impl Way {
    /// Every number in the same way.
    pub fn plain(pattern: Option<&str>) -> Self {
        let pattern = pattern.map(Into::into);
        Self::Number {
            factor: 1.0,
            plus: 0.0,
            pieces: vec![Piece {
                pattern,
                ..Piece::default()
            }],
        }
    }

    /// The same for a knob that is first multiplied and moved by something else.
    #[must_use]
    pub fn after(self, first: f32, moved: f32) -> Self {
        match self {
            Self::Number {
                factor,
                plus,
                pieces,
            } => Self::Number {
                factor: first * factor,
                plus: moved * factor + plus,
                pieces,
            },
            words @ Self::Words { .. } => words,
        }
    }
}

/// All ways in `HelixControls.json`, by their names.
#[derive(Debug, Default)]
pub struct Ways(HashMap<String, Entry>);

impl Ways {
    /// What makes no sense is left out. Then the page writes the mere number, as without this.
    pub fn of(controls: Value) -> Self {
        let Value::Object(all) = controls else {
            return Self::default();
        };
        let entries = all.into_iter();
        Self(
            entries
                .filter_map(|(name, entry)| Some((name, serde_json::from_value(entry).ok()?)))
                .collect(),
        )
    }

    /// The way with this name. `None` if it is not there, or a list of names.
    pub fn get(&self, name: &str) -> Option<Way> {
        let mut entry = self.0.get(name)?;
        let mut followed = HashSet::new();
        while let Some(next) = entry.alias.as_ref().filter(|next| followed.insert(*next)) {
            let Some(found) = self.0.get(next) else {
                break;
            };
            entry = found;
        }
        let one = |pattern: Option<&String>| Piece {
            pattern: pattern.cloned(),
            ..Piece::default()
        };
        let pieces = match &entry.format {
            Some(Format::Names(names)) if !names.is_empty() => return None,
            Some(Format::Names(_)) => vec![one(None)],
            Some(Format::One(pattern)) => vec![one(entry.with_unit.as_ref().or(Some(pattern)))],
            None => vec![one(entry.with_unit.as_ref())],
            Some(Format::Ranges(ranges)) => ranges
                .iter()
                .map(|range| Piece {
                    from: Some(range.from),
                    below: Some(range.below),
                    factor: range.factor,
                    pattern: range.with_unit.clone().or_else(|| range.format.clone()),
                })
                .collect(),
        };
        Some(Way::Number {
            factor: entry.factor.unwrap_or(1.0),
            plus: entry.plus.unwrap_or(0.0),
            pieces,
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn all() -> Ways {
        Ways::of(json!({
            "knob": { "dspToDisplayScale": 10, "format": "%.1f" },
            "volume": { "format": "%.1f", "formatUnits": "%+.1f dB" },
            "same": { "alias": "knob" },
            "lost": { "alias": "nowhere" },
            "round": { "alias": "and round" },
            "and round": { "alias": "round" },
            "menu": { "format": ["Left", "Right"] },
            "time": { "format": [
                { "lowerBound": 0, "upperBound": 1, "formatUnits": "%.0f ms", "unitsMultiplier": 1000 },
                { "lowerBound": 1, "upperBound": 9, "format": "%.1f s" },
            ] },
            "broken": { "format": 7 },
        }))
    }

    #[test]
    fn a_way_says_what_to_multiply_and_how_to_write_it() {
        let as_json = |name| serde_json::to_value(all().get(name)).unwrap();
        let knob = json!({ "factor": 10.0, "plus": 0.0, "pieces": [{ "pattern": "%.1f" }] });
        assert_eq!(as_json("knob"), knob);
        assert_eq!(as_json("same"), knob);
        assert_eq!(as_json("volume")["pieces"][0]["pattern"], "%+.1f dB");
        let time = &as_json("time")["pieces"];
        let short = json!({ "from": 0.0, "below": 1.0, "factor": 1000.0, "pattern": "%.0f ms" });
        assert_eq!(time[0], short);
        assert_eq!(time[1]["pattern"], "%.1f s");
    }

    #[test]
    fn what_makes_no_sense_ends_somewhere() {
        for name in ["menu", "broken", "not there"] {
            assert_eq!(all().get(name), None, "{name}");
        }
        for name in ["lost", "round"] {
            assert_eq!(all().get(name), Some(Way::plain(None)), "{name}");
        }
        assert_eq!(Ways::of(json!([])).get("knob"), None);
    }

    #[test]
    fn a_knob_can_go_from_one_side_to_the_other() {
        let moved = all().get("knob").unwrap().after(200.0, -100.0);
        let Way::Number { factor, plus, .. } = moved else {
            panic!("no number");
        };
        assert_eq!((factor, plus), (2000.0, -1000.0));
    }
}
