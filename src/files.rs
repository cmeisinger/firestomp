//! HX Edit's files for a preset (`.hlx`) and for a whole setlist (`.hls`).
//!
//! They describe a sound in words and numbers, which is not how the pedal keeps
//! it, and a pedal reads a preset put together from such a description as an
//! empty one. So the files made here also hold the pedal's own copy, which comes
//! back exactly. A file by HX Edit has none. What it says is read into a
//! [`Recipe`], for the pedal to follow one step at a time.

use std::collections::BTreeSet;
use std::io::{Read, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::Local;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::{Compression, Crc};
use hx_catalog::{Param, resolve, to_hlx_for_device};
use hx_proto::{HX_STOMP_XL, Preset};
use serde::Serialize;
use serde_json::{Map, Value as Json, json};

use crate::backup::Kept;
use crate::device::{MOST_BLOCKS, Paths, Result, arrange, tidy_name};
use crate::models::Models;

/// Where a file has the pedal's own copy of a preset. HX Edit has no use for it.
const OWN_COPY: &str = "firewalker";
/// The pedal's software these files are for, 3.80, as HX Edit writes it.
const PEDAL_VERSION: u32 = 0x0380_0000;
/// Far more than a full setlist unpacks to, in bytes. A small file can claim to
/// hold any amount.
const MOST_UNPACKED: u64 = 4 * 1024 * 1024;
/// More than the slots of any HX pedal.
const MOST_PRESETS: usize = 128;

const NOT_ONE: &str = "This is not a preset (.hlx) or setlist (.hls) file.";
const DAMAGED: &str = "This setlist file is damaged.";

/// What is in a file that somebody wants to import.
pub struct Opened {
    /// The setlist's name, or the preset's.
    pub name: String,
    pub is_setlist: bool,
    pub presets: Vec<Incoming>,
}

/// A preset from a file, and where it goes.
#[derive(Clone)]
pub struct Incoming {
    /// In the file, its place in the setlist. When it is imported, the slot.
    pub index: usize,
    pub name: String,
    pub sound: Sound,
    /// What cannot be brought in, in words.
    pub notes: Vec<String>,
}

/// How a file has a preset.
#[derive(Clone)]
pub enum Sound {
    /// A slot with nothing in it.
    Empty,
    /// As the pedal keeps it.
    Exact(Vec<u8>),
    Recipe(Recipe),
}

/// A preset as steps to take, from a file that only describes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recipe {
    pub tempo: Option<f32>,
    pub blocks: Vec<Placed>,
    /// The columns before which the paths part and meet again, if there are two.
    pub fork: Option<(usize, usize)>,
}

/// One block of a recipe.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    /// 0 for the main path, 1 for the one beside it.
    pub branch: usize,
    /// How far along that path.
    pub column: usize,
    pub enabled: bool,
    pub model: Chosen,
    /// The cab that shares the block.
    pub cab: Option<Chosen>,
}

/// A model by the pedal's own number, and its controls by theirs.
#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    pub number: u32,
    pub values: Vec<(usize, f32)>,
}

/// What the app shows of a preset in a file before it is imported.
#[derive(Serialize)]
pub struct Preview {
    pub name: String,
    pub is_empty: bool,
    /// Whether it comes in as it was, and not only its blocks.
    pub is_exact: bool,
    pub blocks: Vec<Named>,
    pub notes: Vec<String>,
}

/// A block's names, as the app knows them.
#[derive(Serialize)]
pub struct Named {
    pub name: String,
    pub based_on: Option<String>,
}

impl Incoming {
    /// What to show of it.
    pub fn preview(&self, models: &Models) -> Preview {
        let numbers: Vec<u32> = match &self.sound {
            Sound::Empty => vec![],
            Sound::Exact(bytes) => Preset::parse(bytes).map_or_else(Vec::new, |preset| {
                let blocks = crate::pedal::blocks_of(&preset, models);
                let slots = blocks.iter().filter(|b| b.part_of.is_none());
                slots
                    .filter_map(|b| preset.slots[b.id as usize].model)
                    .collect()
            }),
            Sound::Recipe(recipe) => recipe.blocks.iter().map(|b| b.model.number).collect(),
        };
        let named = |number| {
            let block = models.block(number, &[]);
            Named {
                name: block.name,
                based_on: block.based_on,
            }
        };
        Preview {
            name: self.name.clone(),
            is_empty: matches!(self.sound, Sound::Empty),
            is_exact: !matches!(self.sound, Sound::Recipe(_)),
            blocks: numbers.into_iter().map(named).collect(),
            notes: self.notes.clone(),
        }
    }
}

/// The file for one preset. An empty slot has none.
pub fn preset_file(kept: &Kept, models: &Models) -> Result<String> {
    let mut data = described(kept, models)?.ok_or("There is nothing in that slot to export.")?;
    data.insert("schema".into(), "L6Preset".into());
    let file = json!({ "data": data, "schema": "L6Preset", "version": 6 });
    serde_json::to_string_pretty(&file).map_err(|e| e.to_string())
}

/// The file for every slot, in order.
pub fn setlist_file(slots: &[Kept], models: &Models) -> Result<String> {
    let name = "firewalker";
    let presets = slots
        .iter()
        .map(|kept| Ok(Json::Object(described(kept, models)?.unwrap_or_default())))
        .collect::<Result<Vec<_>>>()?;
    let presets = json!({ "meta": { "name": name }, "presets": presets }).to_string();
    let mut packed = ZlibEncoder::new(vec![], Compression::default());
    let packed = packed
        .write_all(presets.as_bytes())
        .and_then(|()| packed.finish())
        .map_err(|e| e.to_string())?;
    let file = json!({
        "schema": "L6Setlist",
        "version": 2,
        "encoding": "Base64",
        "compression": {
            "type": "zlib",
            "decompressed_size": presets.len(),
            "crc32": checksum(presets.as_bytes()),
        },
        "meta": {
            "name": name,
            "application": "firewalker",
            "device": HX_STOMP_XL.device_id,
            "device_version": PEDAL_VERSION,
            "modifieddate": Local::now().timestamp(),
        },
        "encoded_data": BASE64.encode(packed),
    });
    Ok(file.to_string())
}

/// A preset as HX Edit describes one, with the pedal's own copy. `None` for an
/// empty slot.
fn described(kept: &Kept, models: &Models) -> Result<Option<Map<String, Json>>> {
    let Some(bytes) = &kept.bytes else {
        return Ok(None);
    };
    let tone = tone_of(bytes, models).ok_or("The app cannot read that preset.")?;
    let mut data = Map::new();
    data.insert("meta".into(), json!({ "name": kept.name }));
    data.insert("device".into(), HX_STOMP_XL.device_id.into());
    data.insert("device_version".into(), PEDAL_VERSION.into());
    data.insert("tone".into(), tone);
    data.insert(OWN_COPY.into(), BASE64.encode(bytes).into());
    Ok(Some(data))
}

/// The part of a file that describes the sound of a stored preset.
fn tone_of(bytes: &[u8], models: &Models) -> Option<Json> {
    let preset = Preset::parse(bytes)?;
    let mut written = to_hlx_for_device(&preset, models.catalog(), &HX_STOMP_XL, "");
    Some(written.document["data"]["tone"].take())
}

/// The usual CRC-32.
fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

/// Read a file that somebody picked. It can be anything at all.
pub fn open(bytes: &[u8], models: &Models) -> Result<Opened> {
    let file: Json = serde_json::from_slice(bytes).map_err(|_| NOT_ONE)?;
    if let Some(packed) = file["encoded_data"].as_str() {
        return open_setlist(&file, packed, models);
    }
    if !file["data"]["tone"].is_object() {
        return Err(NOT_ONE.into());
    }
    let preset = incoming(0, &file["data"], models);
    Ok(Opened {
        name: preset.name.clone(),
        is_setlist: false,
        presets: vec![preset],
    })
}

/// Unpack a setlist, and read each of its presets.
fn open_setlist(file: &Json, packed: &str, models: &Models) -> Result<Opened> {
    let packed = BASE64.decode(packed.trim()).map_err(|_| DAMAGED)?;
    let mut text = vec![];
    ZlibDecoder::new(packed.as_slice())
        .take(MOST_UNPACKED + 1)
        .read_to_end(&mut text)
        .map_err(|_| DAMAGED)?;
    if text.len() as u64 > MOST_UNPACKED {
        return Err("This setlist is larger than the app can take.".into());
    }
    let expected = &file["compression"]["crc32"];
    if !expected.is_null() && *expected != checksum(&text) {
        return Err(DAMAGED.into());
    }
    let setlist: Json = serde_json::from_slice(&text).map_err(|_| DAMAGED)?;
    let presets = setlist["presets"].as_array().ok_or(DAMAGED)?;
    if presets.is_empty() || presets.len() > MOST_PRESETS {
        return Err("This setlist has no presets, or more than the pedal holds.".into());
    }
    let name = &file["meta"]["name"];
    Ok(Opened {
        name: tidy_name(name.as_str().unwrap_or("Setlist")),
        is_setlist: true,
        presets: presets
            .iter()
            .enumerate()
            .map(|(index, data)| incoming(index, data, models))
            .collect(),
    })
}

/// One preset of a file, by the best that the file has of it.
fn incoming(index: usize, data: &Json, models: &Models) -> Incoming {
    let name = tidy_name(data["meta"]["name"].as_str().unwrap_or_default());
    let mut notes = vec![];
    let sound = if !data["tone"].is_object() {
        Sound::Empty
    } else if let Some(bytes) = own_copy(data, models) {
        Sound::Exact(bytes)
    } else {
        if !data[OWN_COPY].is_null() {
            notes.push("The exact copy in this file does not match the rest of it.".into());
        }
        let recipe = read_recipe(&data["tone"], models, &mut notes);
        // HX Edit describes slots that nobody has used too.
        if recipe.blocks.is_empty() && name == "New Preset" {
            Sound::Empty
        } else {
            Sound::Recipe(recipe)
        }
    };
    Incoming {
        index,
        name,
        sound,
        notes,
    }
}

/// The pedal's own copy in a file, if it still is what the file describes. Another
/// program may have changed only the description. A value no control goes to is
/// refused, because some pedals take one and then stay silent.
fn own_copy(data: &Json, models: &Models) -> Option<Vec<u8>> {
    let bytes = BASE64.decode(data[OWN_COPY].as_str()?).ok()?;
    if data["device"] != HX_STOMP_XL.device_id {
        return None;
    }
    // Written and read once more, as the file was, so that both are rounded alike.
    let tone = serde_json::from_str::<Json>(&tone_of(&bytes, models)?.to_string()).ok()?;
    (tone == data["tone"] && is_in_range(&Preset::parse(&bytes)?, models)).then_some(bytes)
}

/// A value where its control can go. The pedal itself stores some a hair past the
/// end, which count as the end. `None` for one that is further off.
fn in_range(param: &Param, value: f32) -> Option<f32> {
    let near = value.clamp(param.min, param.max);
    ((value - near).abs() <= (param.max - param.min) * 0.001).then_some(near)
}

/// Whether every control of a preset is somewhere it can go.
fn is_in_range(preset: &Preset, models: &Models) -> bool {
    let fits = |model: Option<u32>, values: &[f32]| {
        model.is_none_or(|number| {
            values.iter().enumerate().all(|(index, value)| {
                let param = models.catalog().param(number, index);
                param.map_or(value.is_finite(), |param| in_range(param, *value).is_some())
            })
        })
    };
    let mut slots = preset.slots.iter();
    slots.all(|slot| fits(slot.model, &slot.values) && fits(slot.paired, &slot.paired_values))
}

/// More columns than any pedal has. A block that far along is put after the others.
const FARTHEST: usize = 1000;

/// Turn a description into steps. `notes` gets what they leave out.
fn read_recipe(tone: &Json, models: &Models, notes: &mut Vec<String>) -> Recipe {
    let tempo = tone["global"]["@tempo"].as_f64().map(|bpm| bpm as f32);
    let mut recipe = Recipe {
        tempo: tempo.filter(|bpm| (40.0..=240.0).contains(bpm)),
        blocks: vec![],
        fork: None,
    };
    let blocks_in = |path: &str| -> Vec<(u32, &Json)> {
        let nodes = tone[path].as_object().into_iter().flatten();
        let mut blocks: Vec<_> = nodes
            .filter_map(|(key, node)| Some((key.strip_prefix("block")?.parse().ok()?, node)))
            .collect();
        blocks.sort_by_key(|(number, _)| *number);
        blocks
    };
    let mut taken = BTreeSet::new();
    for (number, node) in blocks_in("dsp0") {
        let whole = |key: &str, otherwise: u32| {
            let number = node[key].as_u64().unwrap_or(otherwise.into());
            usize::try_from(number).unwrap_or(usize::MAX)
        };
        let (branch, column) = (whole("@path", 0), whole("@position", number).min(FARTHEST));
        let Some(model) = choose(node, models, notes) else {
            continue;
        };
        let title = models.block(model.number, &[]).name;
        if recipe.blocks.len() == MOST_BLOCKS || !taken.insert((branch, column)) {
            notes.push(format!("{title} is left out, as there is no room for it."));
            continue;
        }
        let cab = match node["@cab"].as_str() {
            Some(key) => choose(&tone["dsp0"][key], models, notes),
            None => None,
        };
        recipe.blocks.push(Placed {
            branch,
            column,
            enabled: node["@enabled"].as_bool().unwrap_or(true),
            model,
            cab,
        });
    }
    let others = blocks_in("dsp1").len();
    if others > 0 {
        notes.push(format!(
            "It is for a larger pedal. Blocks on its second path are left out: {others}."
        ));
    }
    if recipe.blocks.iter().any(|b| b.branch > 0) {
        recipe.fork = fork_in(tone, &recipe.blocks);
        notes.push(if recipe.fork.is_some() {
            "It has two paths. How loud each one is stays as the pedal starts it.".into()
        } else {
            "It has two paths. Check where they split and join.".into()
        });
        spread(&mut recipe);
    }
    recipe
}

/// Give every block a column of its own, and the paths a place to part and meet if
/// the file has none that will do. Larger pedals can have two blocks in one column,
/// above each other. An XL shows only one of those.
fn spread(recipe: &mut Recipe) {
    let columns: BTreeSet<usize> = recipe.blocks.iter().map(|b| b.column).collect();
    if recipe.fork.is_some() && columns.len() == recipe.blocks.len() {
        return;
    }
    let mut blocks: Vec<&mut Placed> = recipe.blocks.iter_mut().collect();
    blocks.sort_by_key(|b| b.column);
    let (mut second, mut main): (Vec<_>, Vec<_>) = blocks.into_iter().partition(|b| b.branch > 0);
    let (Some(first), Some(last)) = (second.first(), second.last()) else {
        return;
    };
    let (split, join) = recipe.fork.unwrap_or((first.column, last.column + 1));
    let before = |column: usize| main.iter().filter(|b| b.column < column).count();
    let paths = Paths {
        second: vec![0; second.len()],
        split: before(split),
        join: before(join),
    };
    let Some(places) = arrange(MOST_BLOCKS, main.len(), &paths) else {
        return;
    };
    let columns = places.main.into_iter().chain(places.second);
    for (block, column) in main.iter_mut().chain(&mut second).zip(columns) {
        block.column = column;
    }
    recipe.fork = Some((places.split, places.join));
}

/// Where a file says the paths part and meet. `None` if the second one would not
/// fit in between, which the pedal cannot have.
fn fork_in(tone: &Json, blocks: &[Placed]) -> Option<(usize, usize)> {
    let column = |key: &str| usize::try_from(tone["dsp0"][key]["@position"].as_u64()?).ok();
    let (split, join) = (column("split")?, column("join")?);
    let mut second = blocks.iter().filter(|b| b.branch > 0);
    let fits = second.all(|b| (split..join).contains(&b.column));
    (fits && join <= MOST_BLOCKS).then_some((split, join))
}

/// The model a file names, and its settings. `None` if it cannot be added.
fn choose(node: &Json, models: &Models, notes: &mut Vec<String>) -> Option<Chosen> {
    let id = node["@model"].as_str().unwrap_or("A block");
    let found = resolve(models.catalog(), id, node).filter(|s| models.is_block(s.number));
    let Some(symbol) = found else {
        let name: String = models.name(id).unwrap_or(id).chars().take(40).collect();
        notes.push(format!(
            "{name} is left out, as the app cannot add that one."
        ));
        return None;
    };
    let mut values = vec![];
    for (index, id) in symbol.parameters.iter().enumerate() {
        let value = match &node[id] {
            Json::Bool(on) => f32::from(u8::from(*on)),
            Json::Number(number) => number.as_f64().unwrap_or(f64::NAN) as f32,
            _ => continue, // It keeps the setting it starts with.
        };
        let Some(param) = models.catalog().param(symbol.number, index) else {
            continue;
        };
        if let Some(value) = in_range(param, value) {
            values.push((index, value));
        } else {
            let block = models.block(symbol.number, &[]).name;
            notes.push(format!(
                "{block}: {} is out of range, and stays as it starts.",
                param.name
            ));
        }
    }
    Some(Chosen {
        number: symbol.number,
        values,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn models() -> Models {
        Models::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data")).unwrap()
    }

    fn kept(index: usize, name: &str, fixture: &str) -> Kept {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let bytes = std::fs::read(folder.join(format!("{fixture}.hxpreset"))).unwrap();
        Kept {
            index,
            name: name.into(),
            bytes: Some(bytes),
        }
    }

    fn read(file: &Json, models: &Models) -> Incoming {
        let opened = open(file.to_string().as_bytes(), models).unwrap();
        opened.presets.into_iter().next().unwrap()
    }

    #[test]
    fn an_exported_preset_comes_back_exactly() {
        let models = models();
        let rig = kept(3, "Full Rig", "full-rig");
        let opened = open(preset_file(&rig, &models).unwrap().as_bytes(), &models).unwrap();
        assert!(!opened.is_setlist && opened.name == "Full Rig");
        let [preset] = &opened.presets[..] else {
            panic!("one preset")
        };
        assert!(matches!(&preset.sound, Sound::Exact(b) if Some(b) == rig.bytes.as_ref()));
        let preview = preset.preview(&models);
        assert!(preview.is_exact && !preview.is_empty && preview.notes.is_empty());
        assert!(!preview.blocks.is_empty());

        let empty = Kept { bytes: None, ..rig };
        assert!(preset_file(&empty, &models).is_err());
        let damaged = Kept {
            bytes: Some(vec![1, 2, 3]),
            ..empty
        };
        assert!(preset_file(&damaged, &models).is_err());
    }

    #[test]
    fn an_exported_setlist_comes_back_exactly() {
        let models = models();
        let empty = Kept {
            index: 1,
            name: "New Preset".into(),
            bytes: None,
        };
        let slots = [
            kept(0, "Full Rig", "full-rig"),
            empty,
            kept(2, "New Preset", "empty"),
        ];
        let file = setlist_file(&slots, &models).unwrap();
        // As HX Edit reads them.
        let theirs = hx_catalog::read_setlist_file(file.as_bytes()).unwrap();
        assert_eq!(theirs.presets.len(), 3);
        let opened = open(file.as_bytes(), &models).unwrap();
        assert!(opened.is_setlist);
        for (slot, preset) in slots.iter().zip(&opened.presets) {
            match (&slot.bytes, &preset.sound) {
                (Some(bytes), Sound::Exact(got)) => assert_eq!(bytes, got),
                (None, Sound::Empty) => assert!(preset.preview(&models).is_empty),
                _ => panic!("{} did not come back", slot.index),
            }
        }
    }

    #[test]
    fn a_copy_that_no_longer_matches_is_not_used() {
        let models = models();
        let file = preset_file(&kept(0, "Full Rig", "full-rig"), &models).unwrap();
        let file: Json = serde_json::from_str(&file).unwrap();
        let mut edited = file.clone();
        edited["data"]["tone"]["global"]["@tempo"] = 99.into();
        let preset = read(&edited, &models);
        let Sound::Recipe(recipe) = &preset.sound else {
            panic!("the change would be lost")
        };
        assert_eq!(recipe.tempo, Some(99.0));
        assert!(preset.notes[0].contains("does not match"));
        for (key, value) in [(OWN_COPY, "%%%".into()), ("device", Json::from(1))] {
            let mut other = file.clone();
            other["data"][key] = value;
            assert!(
                matches!(read(&other, &models).sound, Sound::Recipe(_)),
                "{key}"
            );
        }
    }

    /// Written the way HX Edit does.
    fn by_hx_edit() -> Json {
        json!({ "schema": "L6Preset", "data": { "meta": { "name": "Überlong name of a preset" }, "tone": {
            "global": { "@tempo": 500 },
            "dsp0": {
                "inputA": { "@model": "HelixStomp_AppDSPFlowInput" },
                "split": { "@model": "HD2_AppDSPFlowSplitY", "@position": 0 },
                "block0": { "@model": "HD2_DistScream808", "@position": 1, "@path": 0, "@enabled": false,
                    "@stereo": false, "Gain": 0.25, "Tone": 7.5, "Level": 0.5 },
                "block1": { "@model": "HD2_AmpCaliRectifire", "@position": 2, "@cab": "cab0", "Drive": 0.68 },
                "cab0": { "@model": "HD2_Cab4x12UberT75", "@mic": 4, "Distance": 12, "LowCut": 19.899_999 },
                "block2": { "@model": "HD2_DistScream808", "@position": 2 },
                "block3": { "@model": "Nobody_Knows", "@position": 4 },
                "block4": { "@model": "HD2_CaliQ", "@position": 1, "@path": 1 },
                "block5": "nonsense"
            },
            "dsp1": { "block0": { "@model": "HD2_CaliQ" } }
        } } })
    }

    #[test]
    fn a_file_by_hx_edit_is_read_into_steps() {
        let models = models();
        let preset = read(&by_hx_edit(), &models);
        assert_eq!(preset.name, "berlong name of");
        let Sound::Recipe(recipe) = &preset.sound else {
            panic!("it has no copy")
        };
        assert_eq!(recipe.tempo, None, "the pedal does not go that fast");
        let places: Vec<_> = recipe.blocks.iter().map(|b| (b.branch, b.column)).collect();
        // The file has two in column 1.
        assert_eq!(places, [(0, 0), (0, 5), (1, 1)]);
        let [drive, amp, _] = &recipe.blocks[..] else {
            panic!("three blocks")
        };
        assert!(!drive.enabled && amp.enabled);
        assert_eq!(drive.model.values.len(), 2, "one is out of range");
        let cab = amp.cab.as_ref().unwrap();
        assert!(
            cab.values
                .iter()
                .any(|(_, value)| *value == 20.0 || *value == 19.9),
            "a hair past the end is the end"
        );
        for part in [
            "Tone is out of range",
            "no room",
            "Nobody_Knows",
            "larger pedal",
            "two paths",
        ] {
            assert!(
                preset.notes.iter().any(|n| n.contains(part)),
                "{part}: {:?}",
                preset.notes
            );
        }
        let preview = preset.preview(&models);
        assert!(!preview.is_exact && preview.blocks.len() == 3);
    }

    #[test]
    fn two_paths_come_with_where_they_part_and_meet() {
        let models = models();
        let laid_out = |split: Json, join: Json, column: u32| {
            let mut file = by_hx_edit();
            file["data"]["tone"]["dsp0"]["split"]["@position"] = split;
            file["data"]["tone"]["dsp0"]["join"] = json!({ "@position": join });
            file["data"]["tone"]["dsp0"]["block4"]["@position"] = column.into();
            let preset = read(&file, &models);
            let is_guess = preset.notes.iter().any(|n| n.contains("Check where they"));
            let Sound::Recipe(recipe) = preset.sound else {
                panic!("it has no copy")
            };
            let columns: Vec<_> = recipe.blocks.iter().map(|b| b.column).collect();
            (recipe.fork.unwrap(), columns, is_guess)
        };
        // Columns 1 and 2 have a block of the first path. If the one of the second
        // has its own, everything stays.
        let as_it_was = ((1, 5), vec![1, 2, 3], false);
        assert_eq!(laid_out(1.into(), 5.into(), 3), as_it_was);
        // A larger pedal can have it below another one. An XL cannot.
        let beside_both = ((0, 6), vec![0, 1, 2], false);
        assert_eq!(laid_out(1.into(), 4.into(), 1), beside_both);
        assert_eq!(laid_out(0.into(), 8.into(), 1), beside_both);
        let beside_one = ((0, 5), vec![0, 5, 1], false);
        assert_eq!(laid_out(1.into(), 2.into(), 1), beside_one);
        // These cannot be, so the paths part and meet around the second one.
        let ends = [(2, 4), (0, 1), (3, 1), (0, 9)];
        let ends = ends.map(|(split, join)| (Json::from(split), Json::from(join)));
        for (split, join) in ends.into_iter().chain([(Json::Null, "x".into())]) {
            let guess = (beside_one.0, beside_one.1.clone(), true);
            assert_eq!(laid_out(split, join, 1), guess);
        }
    }

    #[test]
    fn a_slot_nobody_used_is_empty() {
        let models = models();
        let mut file = by_hx_edit();
        file["data"]["tone"]["dsp0"] = json!({});
        file["data"]["meta"]["name"] = "New Preset".into();
        assert!(matches!(read(&file, &models).sound, Sound::Empty));
    }

    #[test]
    fn a_value_far_out_of_range_is_not_taken_from_a_copy() {
        let models = models();
        let bytes = kept(0, "", "full-rig").bytes.unwrap();
        let mut preset = Preset::parse(&bytes).unwrap();
        assert!(is_in_range(&preset, &models));
        let slot = preset
            .slots
            .iter_mut()
            .find(|s| s.model.is_some() && !s.values.is_empty());
        slot.unwrap().values[0] = 1e9;
        assert!(!is_in_range(&preset, &models));
    }

    #[test]
    fn anything_else_is_refused() {
        let models = models();
        let refused = |bytes: &[u8]| open(bytes, &models).err().unwrap();
        for bad in [
            "",
            "{",
            "[]",
            "{}",
            "null",
            r#"{"data":{}}"#,
            r#"{"data":{"tone":3}}"#,
        ] {
            assert_eq!(refused(bad.as_bytes()), NOT_ONE, "{bad}");
        }
        assert_eq!(refused(&[0xff, 0, 1]), NOT_ONE);
        let deep = "[".repeat(100_000);
        assert_eq!(refused(deep.as_bytes()), NOT_ONE);

        let pack = |text: &[u8]| {
            let mut packed = ZlibEncoder::new(vec![], Compression::best());
            packed.write_all(text).unwrap();
            BASE64.encode(packed.finish().unwrap())
        };
        for damaged in [
            json!({ "encoded_data": "%" }),
            json!({ "encoded_data": "AAAA" }),
            json!({ "encoded_data": pack(b"not json") }),
            json!({ "encoded_data": pack(b"{}") }),
            json!({ "encoded_data": pack(br#"{"presets":[{}]}"#), "compression": { "crc32": 1 } }),
        ] {
            assert_eq!(refused(damaged.to_string().as_bytes()), DAMAGED);
        }
        let none = json!({ "encoded_data": pack(br#"{"presets":[]}"#) });
        assert!(refused(none.to_string().as_bytes()).contains("no presets"));
        // A few kilobytes that unpack to far more than any setlist.
        let huge = json!({ "encoded_data": pack(&vec![b' '; MOST_UNPACKED as usize + 1]) });
        assert!(refused(huge.to_string().as_bytes()).contains("larger"));
    }
}
