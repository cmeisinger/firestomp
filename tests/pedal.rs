//! Reads every preset on a real pedal, without loading or changing any.
//!
//!     cargo test --test pedal -- --ignored --nocapture
//!
//! Stop the server and HX Edit first: only one program can use the pedal.

use std::path::Path;

use firewalker::{
    backup::Library,
    edits::Edits,
    models::Models,
    pedal::{blocks_of, can_turn, spots_of},
};

/// One connection for everything: the pedal can refuse a second one that comes
/// straight after the first.
#[test]
#[ignore = "needs a real pedal and a backup"]
fn the_real_pedal() {
    let found = hx_usb::list().unwrap();
    let mut pedal = found.first().expect("no pedal found").open().unwrap();
    every_stored_preset_makes_sense(&mut pedal);
    the_latest_backup_matches(&mut pedal);
}

fn every_stored_preset_makes_sense(pedal: &mut hx_usb::Session) {
    let models = Models::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("line6-data"))
        .expect("line6-data, from tools/get-line6-data.py");
    let names = pedal.presets(0).unwrap();
    let mut wrong = vec![];
    let (mut used, mut blocks, mut split, mut paired) = (0, 0, 0, 0);
    for (index, name) in names.iter().enumerate() {
        let preset = match pedal.read_preset_at(0, index as i64) {
            Ok(Some(preset)) => preset,
            Ok(None) => continue,
            Err(error @ hx_usb::Error::UnreadablePreset(_)) => {
                wrong.push(format!("{index} {name}: {error}"));
                continue;
            }
            Err(error) => panic!("{index} {name}: {error}"),
        };
        // Freshly stored, so nothing about it is edited.
        let mut edits = Edits::default();
        edits.start(&preset, Some(&preset));
        assert!(!edits.edited(), "{index} {name}");
        let shown = blocks_of(&preset, &models);
        for block in &shown {
            for p in &block.params {
                if !can_turn(&preset, block.id, p) {
                    wrong.push(format!(
                        "{index} {name}: {} {} is stuck",
                        block.name, p.name
                    ));
                }
            }
        }
        for spot in spots_of(&preset) {
            if preset.slots[spot.id as usize].model.is_some() {
                wrong.push(format!("{index} {name}: place {} is taken", spot.id));
            }
        }
        used += usize::from(!shown.is_empty());
        blocks += shown.len();
        split += usize::from(shown.iter().any(|b| b.lane > 0));
        paired += shown.iter().filter(|b| b.part_of.is_some()).count();
        let mut places: Vec<_> = shown.iter().map(|b| (b.lane, b.position)).collect();
        places.sort_unstable();
        places.dedup();
        if places.len() != shown.len() {
            wrong.push(format!("{index} {name}: blocks overlap"));
        }
        if shown.iter().filter(|b| b.part_of.is_none()).count() != preset.blocks().count() {
            wrong.push(format!("{index} {name}: blocks are missing"));
        }
        let whole = |id| shown.iter().any(|b| b.id == id && b.part_of.is_none());
        if !shown.iter().filter_map(|b| b.part_of).all(whole) {
            wrong.push(format!("{index} {name}: a cab has lost its amp"));
        }
        for block in shown {
            if block.model.is_none() {
                wrong.push(format!("{index} {name}: unknown model {}", block.name));
            }
            for p in block.params {
                // The pedal's own rounding strays a hair past the limits.
                let hair = (p.max - p.min) / 1000.0;
                let near = p.value.clamp(p.min, p.max);
                let value = if (p.value - near).abs() < hair {
                    near
                } else {
                    p.value
                };
                if let Err(error) = p.check(value) {
                    wrong.push(format!(
                        "{index} {name}: {}: {error}, is {}",
                        block.name, p.value
                    ));
                }
            }
        }
    }
    println!(
        "{used} presets in use, {blocks} blocks, {split} with parallel paths, {paired} amps with a cab"
    );
    assert!(
        wrong.is_empty(),
        "{} problems:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// Reads the pedal another way than the backup did, so the two check each other.
fn the_latest_backup_matches(pedal: &mut hx_usb::Session) {
    let library = Library::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("backups"));
    let (folder, contents) = library.latest().expect("no backup yet");
    let names = pedal.presets(0).unwrap();
    assert_eq!(contents.presets.len(), names.len());
    let (mut same, mut empty) = (0, 0);
    let mut wrong = vec![];
    for (entry, name) in contents.presets.iter().zip(&names) {
        let kept = entry
            .file
            .as_ref()
            .map(|file| std::fs::read(folder.join(file)).unwrap());
        let stored = pedal.read_preset_at(0, entry.index as i64).unwrap();
        match (kept, stored) {
            (Some(kept), Some(stored)) if kept == stored.encode() && entry.name == *name => {
                same += 1;
            }
            (None, None) => empty += 1,
            _ => wrong.push(format!("{} {name}", entry.label)),
        }
    }
    println!("{}: {same} the same, {empty} empty", folder.display());
    assert!(wrong.is_empty(), "different: {wrong:?}");
}
