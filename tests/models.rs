//! Checks the names, controls and pictures, on the practice set in `sample-data/`.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use firewalker::{
    device::{Category, Device},
    models::Models,
    sim::SimulatedPedal,
};

fn models() -> Models {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    Models::load(&dir).unwrap()
}

/// The practice set, and with `GEAR_FOLDER` everything in that `line6-data` as well.
fn every_set() -> Vec<Models> {
    let own = std::env::var_os("GEAR_FOLDER").map(|dir| Models::load(Path::new(&dir)).unwrap());
    std::iter::once(models()).chain(own).collect()
}

#[test]
fn models_carry_the_name_of_the_real_thing() {
    let models = models();
    for (id, name, gear) in [
        ("HD2_DistMinotaur", "Minotaur", Some("Klon Centaur")),
        (
            "HD2_AmpBritPlexiNrm",
            "Brit Plexi Nrm",
            Some("Marshall Super Lead 100"),
        ),
        ("HD2_MM4PitchVibrato", "Pitch Vibrato", Some("BOSS VB-2")),
        // Only its amp twin is on the list.
        (
            "HD2_PreampPVVitriolLead",
            "PV Vitriol Lead",
            Some("Peavey Invective"),
        ),
        // Line 6's own design, so there is no real one.
        ("HD2_ReverbHall", "Hall", None),
    ] {
        assert_eq!(models.name(id), Some(name));
        assert_eq!(models.based_on(id), gear, "{id}");
    }
}

#[test]
fn every_real_block_in_the_simulator_works() {
    let models = models();
    let mut pedal = SimulatedPedal::with_models(Arc::new(models));
    for preset in 0..4 {
        pedal.select_preset(preset).unwrap();
        for block in pedal.state().blocks {
            assert!(block.model.is_some(), "{} is still invented", block.name);
            assert!(!block.params.is_empty(), "{} has no controls", block.name);
            for p in block.params {
                p.check(p.value).unwrap();
                pedal.set_param(block.id, p.id, p.max).unwrap();
                pedal.set_param(block.id, p.id, p.min).unwrap();
            }
        }
    }
}

/// A microphone is part of a cab, so Line 6 has no drawing of it.
fn is_block(listed: &firewalker::models::Listed) -> bool {
    listed.category != "Microphone"
}

#[test]
fn every_model_has_a_picture_and_nothing_else_is_served() {
    let models = models();
    for listed in models.list().iter().filter(|m| is_block(m)) {
        let name = listed
            .picture
            .clone()
            .unwrap_or_else(|| panic!("{}", listed.name));
        assert!(models.picture_path(&name).unwrap().is_file(), "{name}");
    }
    for bad in [
        "../real-names.json",
        "..\\real-names.json",
        "",
        "C:\\Windows\\win.ini",
    ] {
        assert!(models.picture_path(bad).is_none(), "{bad}");
    }
}

#[test]
fn values_read_as_they_do_in_hx_edit() {
    let models = models();
    let mut pedal = SimulatedPedal::with_models(Arc::new(models));
    let amp = pedal.state().blocks[2].clone();
    assert_eq!(amp.params[0].name, "Drive");
    pedal.set_param(amp.id, amp.params[0].id, 0.75).unwrap();
    let text = pedal.state().blocks[2].params[0].text.clone();
    assert_eq!(text.as_deref(), Some("7.5"));
}

/// A block takes its number along when it moves, and the place it left can get another one.
#[test]
fn every_block_and_free_place_has_a_number_of_its_own() {
    let models = models();
    let amp = models.list().iter().find(|m| m.name == "Brit Plexi Nrm");
    let amp = amp.unwrap().choices[0].clone();
    assert!(amp.cab.is_some());
    let mut pedal = SimulatedPedal::with_models(Arc::new(models));
    pedal.select_preset(9).unwrap();
    for many in 1..=8 {
        let state = pedal.state();
        pedal
            .add_block(state.spots[0].id, amp.model, amp.cab)
            .unwrap();
        // Every one moves out of the way of the next, to where nothing is.
        let state = pedal.state();
        let new = state.blocks[state.blocks.len() - 2].clone();
        if let Some(end) = state.spots.last() {
            pedal.move_block(new.id, end.id).unwrap();
            let state = pedal.state();
            let moved = state.blocks.iter().find(|b| b.id == new.id).unwrap();
            assert_eq!((moved.lane, moved.position), (end.lane, end.position));
        }
        let state = pedal.state();
        let numbers = state.blocks.iter().map(|b| b.id);
        let numbers: Vec<u32> = numbers.chain(state.spots.iter().map(|s| s.id)).collect();
        let different: HashSet<_> = numbers.iter().collect();
        assert_eq!(different.len(), numbers.len(), "{numbers:?}");
        assert_eq!(state.blocks.len(), 2 * many);
    }
    // Each goes with its own cab, and with nothing else.
    for left in (0..8).rev() {
        let first = pedal.state().blocks[0].id;
        pedal.remove_block(first).unwrap();
        assert_eq!(pedal.state().blocks.len(), 2 * left);
    }
}

#[test]
fn everything_offered_can_be_added_and_removed() {
    let models = models();
    let list = models.list().to_vec();
    let named = |name: &str| {
        let listed = list.iter().find(|m| m.name == name).unwrap();
        let labels: Vec<_> = listed.choices.iter().map(|c| c.label.as_str()).collect();
        (listed.choices.clone(), labels.join(", "))
    };
    assert_eq!(named("Minotaur").1, "Mono, Stereo");
    assert_eq!(named("Brit Plexi Nrm").1, "With cab, Amp only");
    assert_eq!(named("Send 1/2").0.len(), 1);
    let mut pedal = SimulatedPedal::with_models(Arc::new(models));
    pedal.select_preset(9).unwrap();
    let empty = pedal.state();
    assert_eq!(empty.blocks, [] as [firewalker::device::Block; 0]);
    let spot = empty.spots[0].id;
    for listed in &list {
        for choice in &listed.choices {
            pedal.add_block(spot, choice.model, choice.cab).unwrap();
            let blocks = pedal.state().blocks;
            assert_eq!(blocks[0].id, spot);
            assert_eq!(blocks[0].name, listed.name);
            assert_eq!(blocks.len(), 1 + usize::from(choice.cab.is_some()));
            pedal.remove_block(spot).unwrap();
            assert_eq!(pedal.state().blocks, [] as [firewalker::device::Block; 0]);
        }
    }
    assert!(
        pedal.add_block(spot, 99999, None).is_err(),
        "not on the list"
    );
    let (drive, _) = named("Minotaur");
    for _ in 0..8 {
        let spot = pedal.state().spots[0].id;
        pedal.add_block(spot, drive[0].model, None).unwrap();
    }
    assert!(pedal.state().spots.is_empty(), "eight is the most");
}

#[test]
fn amps_preamps_and_cabs_are_told_apart() {
    let models = models();
    for listed in models.list() {
        let expected = match listed.category.as_str() {
            "Amp" => Category::Amp,
            "Preamp" => Category::Preamp,
            "Cab" => Category::Cab,
            _ => continue,
        };
        let name = &listed.name;
        if let Some(choice) = listed.choices.first() {
            assert_eq!(models.new_block(choice.model).category, expected, "{name}");
        }
        // The cab named is the one that gets added.
        let added = listed.choices.iter().find_map(|c| c.cab).map(|cab| {
            let cab = models.new_block(cab);
            assert_eq!(cab.category, Category::Cab, "{name}");
            cab.based_on.unwrap_or(cab.name)
        });
        assert_eq!(listed.cab, added, "{name}");
        assert_eq!(listed.cab.is_some(), expected == Category::Amp, "{name}");
    }
}

#[test]
fn amps_come_with_the_cab_hx_edit_gives_them() {
    let models = models();
    let cab = |amp: &str| {
        let listed = models.list().iter().find(|m| m.name == amp).unwrap();
        models.new_block(listed.choices[0].cab.unwrap()).name
    };
    // This one had a 1x12 before the new cabs, and the next kept its own.
    assert_eq!(cab("German Mahadeva"), "4x12 Uber V30");
    assert_eq!(cab("EV Panama Red"), "4x12 XXL V30");
    for listed in models.list().iter().filter(|m| m.category == "Amp") {
        let id = models.new_block(listed.choices[0].cab.unwrap()).model;
        assert!(id.unwrap().starts_with("HD2_CabMicIr_"), "{}", listed.name);
    }
}

/// So that `real-names.json` can be edited by hand without anything going missing.
#[test]
fn the_names_file_covers_everything() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("real-names.json");
    let names: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let mut ids = HashSet::new();
    for named in &names {
        for id in named["ids"].as_array().unwrap() {
            assert!(ids.insert(id.as_str().unwrap()), "{id} is there twice");
        }
    }
    let sets = every_set();
    for listed in sets.iter().flat_map(Models::list) {
        assert!(ids.contains(listed.id.as_str()), "{}", listed.name);
    }
}

#[test]
fn values_are_worded_as_in_hx_edit() {
    let models = models();
    let text = |id: &str, name: &str, value: Option<f32>| {
        let params = models.params(id);
        let param = params.iter().find(|p| p.name == name).unwrap();
        let value = value.unwrap_or(param.value);
        models.text(id, param.id, value).unwrap()
    };
    // Counted from one.
    let delay = "HD2_DelaySimpleDelay";
    assert_eq!(text(delay, "Note Sync", None), "1/4");
    assert_eq!(text(delay, "Note Sync", Some(1.0)), "1/1");
    assert_eq!(text(delay, "Note Sync", Some(19.0)), "1/64 Triplet");
    // Shown from one side to the other.
    let cab = "HD2_CabMicIr_4x12UberV30WithPan";
    assert_eq!(text(cab, "Pan", None), "Center");
    assert_eq!(text(cab, "Pan", Some(0.0)), "Left 100");
    assert_eq!(text(cab, "Pan", Some(0.75)), "Right 50");
    // Neither.
    assert_eq!(text("HD2_AmpWhoWatt100", "Drive", Some(0.5)), "5.0");
}

#[test]
fn the_options_of_every_model_can_be_shown() {
    let models = models();
    let amp = models.controls("HD2_AmpWhoWatt100").unwrap();
    let names: Vec<_> = amp.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names.join(", "),
        "Drive, Bass, Mid, Treble, Presence, Ch Vol, Master, Sag, Hum, Ripple, Bias, Bias X"
    );
    assert_eq!(amp[0].range, Some(("0.0".into(), "10.0".into())));
    let sets = every_set();
    let all = sets
        .iter()
        .flat_map(|set| set.list().iter().map(move |listed| (set, listed)));
    for (set, listed) in all.filter(|(_, listed)| is_block(listed)) {
        for control in set.controls(&listed.id).unwrap() {
            let name = format!("{}: {}", listed.name, control.name);
            assert!(control.note.is_some(), "{name} is not described");
            assert!(!control.default.is_empty(), "{name}");
            match control.range {
                Some((low, high)) => assert!(!low.is_empty() && !high.is_empty(), "{name}"),
                None => assert!(control.choices.contains(&control.default), "{name}"),
            }
        }
    }
    assert!(models.controls("no such model").is_none());
    // The same word for different things.
    let speed = |id: &str| {
        let controls = models.controls(id).unwrap();
        controls
            .into_iter()
            .find(|c| c.name == "Speed")
            .unwrap()
            .note
    };
    assert_ne!(
        speed("HD2_RotaryVibeRotary"),
        speed("HD2_TremoloOpticalTrem")
    );
}

#[test]
fn what_is_written_about_gear_can_be_shown() {
    let models = models();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("gear-notes.json");
    let notes: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("real-names.json");
    let names: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let known = names.iter().flat_map(|n| n["ids"].as_array().unwrap());
    let known: HashSet<_> = known.map(|id| id.as_str().unwrap()).collect();
    let mut seen = HashSet::new();
    let mut shown = 0;
    for id in notes.iter().flat_map(|n| n["ids"].as_array().unwrap()) {
        let id = id.as_str().unwrap();
        assert!(seen.insert(id), "{id} is there twice");
        assert!(known.contains(id), "{id} has no name");
        // The practice set has only some of them.
        let Some(details) = models.details(id) else {
            continue;
        };
        shown += 1;
        let about = details.about.unwrap();
        assert!(about.about.ends_with('.'), "{id}: {}", about.about);
    }
    assert!(shown > 20, "{shown}");
    assert!(models.details("no such model").is_none());
}

#[test]
fn notes_may_say_who_plays_it_and_where_to_hear_it() {
    let read = |text| serde_json::from_str::<firewalker::models::About>(text).unwrap();
    let both = r#"{"about":"Loud.","users":["Somebody"],"videos":["abcdefghijk"]}"#;
    let about = read(both);
    assert_eq!((about.users.len(), about.videos.len()), (1, 1));
    assert_eq!(serde_json::to_string(&about).unwrap(), both);
    // Without them, nothing is said.
    let plain = r#"{"about":"Loud."}"#;
    assert_eq!(serde_json::to_string(&read(plain)).unwrap(), plain);
}

#[test]
fn microphones_are_listed_with_their_real_names() {
    let models = models();
    let all = models.list().iter().filter(|m| m.category == "Microphone");
    let all: std::collections::HashMap<_, _> = all.map(|m| (m.name.as_str(), m)).collect();
    // Each cab offers twelve, and those from before firmware 3.50 sixteen.
    let on = |cabs: &str| {
        let has = |m: &&&firewalker::models::Listed| m.subtypes.iter().any(|s| s == cabs);
        all.values().filter(has).count()
    };
    assert_eq!(
        (on("Guitar cabs"), on("Bass cabs"), on("Legacy cabs")),
        (12, 12, 16)
    );
    assert_eq!(all.len(), 23);
    for listed in all.values() {
        assert!(listed.based_on.is_some(), "{}", listed.name);
        let details = models.details(&listed.id).unwrap();
        assert!(details.about.is_some(), "{} is not described", listed.name);
        // It is chosen on a cab, and never added by itself.
        assert!(details.options.is_empty() && listed.choices.is_empty());
    }
    assert_eq!(all["57 Dynamic"].based_on.as_deref(), Some("Shure SM57"));
    assert_eq!(all["906 Dynamic"].subtypes, ["Guitar cabs"]);
}

#[test]
fn a_model_nobody_knows_is_still_shown() {
    let block = models().block(99999, &[0.5]);
    assert_eq!(block.name, "Model 99999");
    assert_eq!((block.category, block.model), (Category::Other, None));
    assert_eq!(block.params, [] as [firewalker::device::Param; 0]);
}

#[test]
fn missing_or_broken_files_are_named() {
    let real = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = std::env::temp_dir().join(format!("firewalker-data-{}", std::process::id()));
    let data = folder.join("sample-data");
    std::fs::create_dir_all(&data).unwrap();
    assert!(Models::load(&data).is_err(), "nothing there");
    for file in std::fs::read_dir(real.join("sample-data")).unwrap() {
        let file = file.unwrap().path();
        if file.is_file() {
            std::fs::copy(&file, data.join(file.file_name().unwrap())).unwrap();
        }
    }
    for name in ["real-names.json", "option-notes.json", "gear-notes.json"] {
        std::fs::copy(real.join(name), folder.join(name)).unwrap();
    }
    let whole = Models::load(&data);
    std::fs::write(folder.join("real-names.json"), "[{").unwrap();
    let broken = Models::load(&data);
    std::fs::remove_dir_all(&folder).unwrap();
    // The photos are a bonus, so doing without them is fine.
    assert!(whole.unwrap().photos().is_empty());
    let error = broken.err().unwrap();
    assert!(error.to_string().contains("real-names.json"), "{error}");
    // Copying Line 6's files again would not help.
    let words = error.in_words();
    assert!(words.contains("does not help"), "{words}");
}

#[test]
fn somebodys_own_names_notes_and_photos_come_first() {
    let real = Path::new(env!("CARGO_MANIFEST_DIR"));
    let folder = std::env::temp_dir().join(format!("firewalker-my-gear-{}", std::process::id()));
    copy_all(&real.join("sample-data"), &folder.join("sample-data"));
    copy_all(&real.join("photos"), &folder.join("photos"));
    for name in ["real-names.json", "option-notes.json", "gear-notes.json"] {
        std::fs::copy(real.join(name), folder.join(name)).unwrap();
    }
    let load = || Models::load(&folder.join("sample-data")).unwrap();
    let theirs = load();
    let with_photo = |m: &Models| {
        m.list()
            .iter()
            .filter(|l| l.picture != l.drawing)
            .cloned()
            .collect::<Vec<_>>()
    };
    let [one, other] = &with_photo(&theirs)[..2] else {
        panic!("there are two")
    };
    let gear = one.based_on.clone().unwrap();

    let mine = folder.join("my-gear");
    std::fs::create_dir_all(mine.join("photos")).unwrap();
    std::fs::write(mine.join("photos/mine.jpg"), "mine").unwrap();
    std::fs::write(folder.join("secret.jpg"), "secret").unwrap();
    let photo = |file: &str, gear: &str| {
        let mut photo =
            serde_json::json!({ "title": "", "author": "Me", "license": "", "source": "" });
        photo["file"] = file.into();
        photo["gear"] = serde_json::json!([gear]);
        photo
    };
    let photos = [
        photo("mine.jpg", &gear),
        photo("gone.jpg", &gear),
        photo("../../secret.jpg", "My own"),
    ];
    std::fs::write(
        mine.join("photos/photos.json"),
        serde_json::to_vec(&photos).unwrap(),
    )
    .unwrap();
    let names = serde_json::json!([{ "real": "My own", "ids": [other.id] }]);
    std::fs::write(mine.join("real-names.json"), names.to_string()).unwrap();
    let notes = serde_json::json!([{ "ids": [one.id], "users": ["Me"] }]);
    std::fs::write(mine.join("gear-notes.json"), notes.to_string()).unwrap();
    std::fs::write(mine.join("stripes.svg"), "<svg/>").unwrap();

    let models = load();
    assert_eq!(models.picture(&one.id), Some("mine.jpg"));
    assert_eq!(
        std::fs::read(models.picture_path("mine.jpg").unwrap()).unwrap(),
        b"mine"
    );
    for name in ["gone.jpg", "../../secret.jpg", "secret.jpg"] {
        assert_eq!(models.picture_path(name), None, "{name}");
    }
    assert!(
        models
            .photos()
            .iter()
            .filter(|p| p.gear.contains(&gear))
            .count()
            == 1,
        "only mine is credited"
    );
    assert_eq!(models.based_on(&other.id), Some("My own"));
    let (before, after) = (
        theirs.details(&one.id).unwrap(),
        models.details(&one.id).unwrap(),
    );
    let (before, after) = (before.about.unwrap(), after.about.unwrap());
    assert_eq!(
        (after.about, after.videos),
        (before.about, before.videos),
        "what I left out stays"
    );
    assert_eq!(after.users, ["Me"]);
    assert_eq!(models.art("stripes.svg").unwrap(), b"<svg/>");
    assert_eq!(
        (
            models.art("stripes-white.svg"),
            models.art("gear-notes.json")
        ),
        (None, None)
    );

    // A mistake there keeps nobody from playing.
    for file in ["photos/photos.json", "real-names.json", "gear-notes.json"] {
        std::fs::write(mine.join(file), "[{").unwrap();
    }
    std::fs::write(mine.join("stripes.svg"), vec![b' '; 300_000]).unwrap();
    let models = load();
    assert_eq!(models.picture(&one.id), theirs.picture(&one.id));
    assert_eq!(models.based_on(&other.id), theirs.based_on(&other.id));
    assert_eq!(models.art("stripes.svg"), None);
    std::fs::remove_dir_all(&folder).unwrap();
}

fn copy_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let to = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_all(&path, &to);
        } else {
            std::fs::copy(path, to).unwrap();
        }
    }
}

#[test]
fn every_photo_is_credited() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("photos");
    let list = std::fs::read(folder.join("photos.json")).unwrap();
    let photos: Vec<serde_json::Value> = serde_json::from_slice(&list).unwrap();
    for photo in &photos {
        let text = |key: &str| photo[key].as_str().unwrap_or_default();
        assert!(folder.join(text("file")).is_file(), "{photo}");
        assert!(!text("author").is_empty() && !text("license").is_empty());
        assert!(text("source").starts_with("https://"), "{photo}");
        // What this repository may pass on. Anything else does not belong in it.
        let license = text("license");
        let free = ["CC BY ", "CC BY-SA ", "CC0", "Public domain"];
        assert!(free.iter().any(|f| license.starts_with(f)), "{photo}");
        assert!(!text("changes").is_empty() && !text("checked").is_empty());
    }
    let files = std::fs::read_dir(folder).unwrap().count();
    assert_eq!(files, photos.len() + 2, "photos, their list and a README");
}

#[test]
fn every_photo_is_used() {
    let models = models();
    let mut shown = HashSet::new();
    for gear in models.photos().iter().flat_map(|p| &p.gear) {
        assert!(shown.insert(gear), "two photos of {gear}");
    }
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("real-names.json");
    let names: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    for photo in models.photos() {
        assert!(models.picture_path(&photo.file).unwrap().is_file());
        let is_known = |gear: &String| names.iter().any(|named| named["real"] == gear.as_str());
        assert!(photo.gear.iter().all(is_known), "{}", photo.file);
    }
}

#[test]
fn all_real_gear_has_a_photo_or_a_drawing() {
    let top = Path::new(env!("CARGO_MANIFEST_DIR"));
    let gear_in = |list: &str| -> Vec<String> {
        let list = std::fs::read(top.join(list)).unwrap();
        let list: Vec<serde_json::Value> = serde_json::from_slice(&list).unwrap();
        let gear = list.iter().flat_map(|one| one["gear"].as_array().unwrap());
        gear.map(|name| name.as_str().unwrap().to_owned()).collect()
    };
    let mut shown = gear_in("photos/photos.json");
    shown.extend(gear_in("drawings/drawings.json"));
    let names: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(top.join("real-names.json")).unwrap()).unwrap();
    let is_real = |name: &&str| {
        // Nobody here knows well enough what the ones by Ben Adrian look like.
        let own = ["Line 6 Original", "Benadrian ", "Ben Adrian "];
        !name.is_empty() && !own.iter().any(|maker| name.starts_with(maker))
    };
    let real: HashSet<_> = names
        .iter()
        .filter_map(|named| named["real"].as_str())
        .filter(is_real)
        .collect();
    let once: HashSet<_> = shown.iter().map(String::as_str).collect();
    assert_eq!(once.len(), shown.len(), "one picture for each");
    let without: Vec<_> = real.difference(&once).collect();
    assert!(without.is_empty(), "no picture: {without:?}");
    let models = models();
    let drawn = models.list().iter().filter_map(|m| m.picture.as_deref());
    let mut drawn = drawn.filter(|file| file.to_ascii_lowercase().ends_with(".svg"));
    let path = models.picture_path(drawn.next().unwrap()).unwrap();
    assert!(path.is_file() && path.parent().unwrap().ends_with("drawings"));
}

/// The app can show everything as Line 6 does, so its name and picture have to be
/// here for every model, also where a photo is normally shown.
#[test]
fn line_6s_own_name_and_picture_are_here_for_everything() {
    let models = models();
    for listed in models.list().iter().filter(|m| is_block(m)) {
        let name = &listed.name;
        assert!(!name.is_empty() && models.name(&listed.id) == Some(name));
        let drawing = listed
            .drawing
            .as_deref()
            .unwrap_or_else(|| panic!("{name}"));
        let path = models.picture_path(drawing).unwrap();
        assert!(path.parent().unwrap().ends_with("icons_models"), "{name}");
        let bytes = std::fs::read(path).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"), "{name}");
        assert_eq!(listed.cab.is_some(), listed.cab_name.is_some(), "{name}");
        for choice in &listed.choices {
            for number in std::iter::once(choice.model).chain(choice.cab) {
                let block = models.block(number, &[]);
                assert!(block.drawing.is_some(), "{}", block.name);
            }
        }
    }
    let photos = models.list().iter().filter(|m| m.picture != m.drawing);
    assert!(photos.count() > 5, "photos are the usual pictures");
}

#[test]
fn everything_is_filed_as_on_the_pedal() {
    let models = models();
    let subtypes = |name: &str| {
        let found = models.list().iter().find(|listed| listed.name == name);
        found.map(|listed| (listed.category.as_str(), listed.subtypes.join(", ")))
    };
    assert_eq!(
        subtypes("Minotaur"),
        Some(("Distortion", "Mono, Stereo".into()))
    );
    assert_eq!(
        subtypes("Facial Fuzz"),
        Some(("Distortion", "Legacy".into()))
    );
    assert_eq!(subtypes("Brit Plexi Nrm"), Some(("Amp", "Guitar".into())));
    assert!(subtypes("Send 1").is_some());
    assert_eq!(subtypes("Send 3"), None, "an XL has two");
    for listed in models.list() {
        assert!(!listed.subtypes.is_empty(), "{}", listed.name);
    }
}
