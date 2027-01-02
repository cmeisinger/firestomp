//! Sending what a phone changed offline to a pretend pedal, through the program that talks to the real one.

#[allow(dead_code, reason = "the other tests use the rest")]
mod fake;

use std::fs;

use fake::{PRESETS, Rig, Xl, fixture, models};
use firewalker::backup::{Kind, Library};
use firewalker::device::Device;
use firewalker::fingerprint::fingerprint;
use firewalker::offline_edits::{Answer, Edit, Held, There, Tried, Why};
use firewalker::pedal::{Description, known, like, may_be_another};
use hx_proto::Preset;
use hx_proto::msgpack::Value;
use hx_proto::rpc::op;
use serde_json::{Value as Json, json};

/// A pedal like an XL, with the first slots filled. It plays the last one, so that no edit is about what plays.
fn rig(name: &str) -> Rig {
    Rig::with(name, false, |xl| {
        xl.like_an_xl();
        xl.choose_snapshot(1);
        xl.switch(1, false);
        xl.choose_snapshot(0);
        xl.stored[0].1 = Some(xl.buffer.clone());
        xl.stored[PRESETS - 1] = ("Last".into(), Some(fixture("bypassed")));
        xl.load(PRESETS - 1);
    })
}

/// Its backups.
fn library(rig: &Rig) -> Library {
    Library::new(rig.folder.clone())
}

/// What `/own-presets` would say after a backup of the slots as they are.
fn own(rig: &Rig) -> Json {
    let library = library(rig);
    let mut backup = library.begin("HX Stomp XL", Kind::Presets).unwrap();
    for (index, (name, bytes)) in rig.xl().stored.iter().enumerate() {
        backup.add(index, name, bytes.as_deref()).unwrap();
    }
    backup.finish().unwrap();
    let (folder, contents) = library.latest().unwrap();
    serde_json::to_value(known(&folder, &contents, &models())).unwrap()
}

/// An edit of a slot as a phone sends it, with this changed in what it has.
fn edit(own: &Json, slot: usize, change: impl FnOnce(&mut Json)) -> Json {
    let mut stored = own["stored"][slot].clone();
    change(&mut stored);
    json!({
        "id": format!("edit of {slot}"), "slot": slot, "what": "change",
        "fingerprint": own["fingerprints"][slot], "stored": stored,
    })
}

/// Send it, with these bytes at hand.
fn send_with(rig: &mut Rig, edit: &Json, other: Option<Held>) -> Tried {
    let edit: Edit = serde_json::from_value(edit.clone()).unwrap();
    rig.pedal.send_edit(&edit, other).unwrap()
}

fn send(rig: &mut Rig, edit: &Json) -> Answer {
    match send_with(rig, edit, None) {
        Tried::Answered(answer) | Tried::OtherBlocks(answer) => answer,
    }
}

/// What the slots have, apart from this one.
fn others(rig: &Rig, slot: usize) -> Vec<(String, Option<Vec<u8>>)> {
    let mut all = rig.xl().stored.clone();
    all.remove(slot);
    all
}

fn now(rig: &Rig, slot: usize) -> String {
    let (name, bytes) = rig.xl().stored[slot].clone();
    fingerprint(&name, bytes.as_deref())
}

/// How often the pedal was told to store something.
fn writes(rig: &Rig) -> usize {
    rig.xl().asked(op::WRITE_SLOT_NAMED)
}

/// It is refused for this reason, and nothing was written.
fn is_refused(rig: &mut Rig, edit: &Json, why: &str) {
    let before = rig.xl().stored.clone();
    let answer = send(rig, edit);
    assert!(
        matches!(&answer, Answer::Refused { words } if words.contains(why)),
        "{answer:?}"
    );
    assert_eq!(rig.xl().stored, before);
}

fn asks(rig: &mut Rig, edit: &Json, wanted: Why) -> There {
    let before = rig.xl().stored.clone();
    let answer = send(rig, edit);
    assert_eq!(
        rig.xl().stored,
        before,
        "nothing is written before the answer"
    );
    match answer {
        Answer::Ask { why, now, .. } if why == wanted => now,
        other => panic!("{other:?}"),
    }
}

/// It is done, and the phone hears what the slot really has.
fn is_done(rig: &mut Rig, edit: &Json) {
    let slot = usize::try_from(edit["slot"].as_u64().unwrap()).unwrap();
    let answer = send(rig, edit);
    let Answer::Done { fingerprint, .. } = &answer else {
        panic!("{answer:?}");
    };
    assert_eq!(*fingerprint, now(rig, slot));
}

#[test]
fn what_was_changed_reaches_the_slot_and_nothing_else_does() {
    let mut rig = rig("offline-change");
    let own = own(&rig);
    let (rest, before) = (others(&rig, 0), rig.xl().stored[0].1.clone().unwrap());
    let wanted = edit(&own, 0, |stored| {
        stored["name"] = json!("Louder");
        stored["tempo"] = json!(97);
        stored["blocks"][0]["params"][0]["value"] = json!(0.75);
        stored["blocks"][0]["params"][0]["text"] = Json::Null;
        stored["snapshots"][0]["enabled"][0] = json!(false);
        stored["snapshots"][1]["enabled"][1] = json!(true);
        stored["snapshots"][2]["name"] = json!("Solo");
    });
    is_done(&mut rig, &wanted);
    assert_eq!(others(&rig, 0), rest);
    let (name, bytes) = rig.xl().stored[0].clone();
    let bytes = bytes.unwrap();
    assert_eq!(name, "Louder");
    let models = models();
    let read = Description::of(&name, Some(&bytes), &models);
    let mut shown = wanted["stored"].clone();
    // A snapshot that never played shows the blocks as they are in the one that plays.
    for never in [2, 3] {
        shown["snapshots"][never]["enabled"] = shown["snapshots"][0]["enabled"].clone();
    }
    let shown: Description = serde_json::from_value(shown).unwrap();
    assert!(read.is_same(&shown), "{read:?}");

    // All that a phone cannot show is as it was.
    let mut again = Preset::parse(&bytes).unwrap();
    let then = Preset::parse(&before).unwrap();
    for (now, was) in again.slots.iter().zip(&then.slots) {
        assert_eq!((now.model, now.paired), (was.model, was.paired));
    }
    for path in [&[3][..], &[4]] {
        assert_eq!(again.tone.at_mut(path), then.tone.clone().at_mut(path));
    }
    // The version before is among the backups.
    let old = fingerprint("Full Rig", Some(&before));
    assert_eq!(library(&rig).with_fingerprint(&old, 1), Some(Some(before)));
    let replaced = library(&rig).list().len();
    assert_eq!(replaced, 2, "the backup, and the one of what was replaced");
    let copy = library(&rig).list().remove(0);
    assert!(copy.replaced && copy.id.contains("before sending"));
    assert!(!rig.settle().edited);
}

#[test]
fn a_second_sending_writes_nothing() {
    let mut rig = rig("offline-twice");
    let own = own(&rig);
    let wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    is_done(&mut rig, &wanted);
    let writes_then = writes(&rig);
    is_done(&mut rig, &wanted);
    // The id is known, also to a server that started again, and whatever became of the slot.
    rig.restart();
    rig.xl().stored[1] = ("Another".into(), Some(fixture("full-rig")));
    assert!(matches!(send(&mut rig, &wanted), Answer::Done { .. }));
    // Another edit with the same one is not taken for it.
    let mut reused = wanted.clone();
    reused["stored"]["tempo"] = json!(98.5);
    asks(&mut rig, &reused, Why::Changed);
    // Without it, the slot tells.
    is_done(&mut rig, &edit(&own, 0, |_| ()));
    let mut lost = edit(&own, 2, |_| ());
    lost["stored"] = own["stored"][1].clone();
    lost["fingerprint"] = own["fingerprints"][1].clone();
    rig.xl().stored[2] = ("Bypassed".into(), Some(fixture("bypassed")));
    is_done(&mut rig, &lost);
    assert_eq!(writes(&rig), writes_then);
}

#[test]
fn a_slot_that_changed_is_only_replaced_after_a_yes() {
    let mut rig = rig("offline-changed");
    let own = own(&rig);
    let mut wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    let old = rig.xl().stored[1].clone();
    // Somebody moved it, and put something else there.
    rig.xl().stored[7] = old.clone();
    rig.xl().stored[1] = ("Another".into(), Some(fixture("full-rig")));
    let there = asks(&mut rig, &wanted, Why::Changed);
    assert_eq!(
        (there.name.as_str(), there.is_blank, there.moved_to),
        ("Another", false, Some(7))
    );
    assert_eq!(there.fingerprint, now(&rig, 1));
    // With another one, it is not known which.
    rig.xl().stored[8] = old.clone();
    assert_eq!(asks(&mut rig, &wanted, Why::Changed).moved_to, None);

    // A yes to something else than what is there now does not count.
    wanted["replace"] = json!(there.fingerprint);
    rig.xl().stored[1].0 = "Yet another".into();
    let there = asks(&mut rig, &wanted, Why::Changed);
    wanted["replace"] = json!(there.fingerprint);
    is_refused(&mut rig, &wanted, "none of the backups");
    let began = library(&rig).with_fingerprint(own["fingerprints"][1].as_str().unwrap(), 1);
    assert_eq!(began, Some(old.1));
    let tried = send_with(&mut rig, &wanted, began);
    assert!(
        matches!(tried, Tried::Answered(Answer::Done { .. })),
        "{tried:?}"
    );
    let (name, bytes) = rig.xl().stored[1].clone();
    assert_eq!(name, "Bypassed");
    assert_eq!(Preset::parse(&bytes.unwrap()).unwrap().tempo(), Some(97.5));
}

#[test]
fn an_edit_that_does_not_say_what_it_began_from_always_asks() {
    let mut rig = rig("offline-unknown");
    let own = own(&rig);
    let mut wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    wanted["fingerprint"] = Json::Null;
    let there = asks(&mut rig, &wanted, Why::Unknown);
    wanted["replace"] = json!(there.fingerprint);
    is_refused(&mut rig, &wanted, "did not say");
    wanted["base"] = own["stored"][0].clone();
    is_refused(&mut rig, &wanted, "no longer has");
    wanted["base"] = own["stored"][1].clone();
    is_done(&mut rig, &wanted);
}

#[test]
fn a_copy_goes_to_a_blank_slot_with_all_it_has() {
    let mut rig = rig("offline-copy");
    let own = own(&rig);
    let mut wanted = edit(&own, 5, |_| ());
    wanted["stored"] = own["stored"][0].clone();
    wanted["stored"]["name"] = json!("Copy");
    let tried = send_with(&mut rig, &wanted, None);
    assert!(
        matches!(tried, Tried::OtherBlocks(Answer::Refused { .. })),
        "{tried:?}"
    );
    let stored: Description = serde_json::from_value(wanted["stored"].clone()).unwrap();
    let found = like(&library(&rig), &stored, &models()).unwrap();
    assert_eq!(Some(&found), rig.xl().stored[0].1.as_ref());
    let tried = send_with(&mut rig, &wanted, Some(Some(found.clone())));
    assert!(
        matches!(tried, Tried::Answered(Answer::Done { .. })),
        "{tried:?}"
    );
    assert_eq!(rig.xl().stored[5], ("Copy".into(), Some(found)));

    // Two that look the same, but are not: nobody can tell which one it was.
    let first = rig.xl().stored[0].clone();
    rig.xl().stored[6] = first;
    let mut other = Preset::parse(&rig.xl().stored[6].1.clone().unwrap()).unwrap();
    *other.tone.at_mut(&[6]).unwrap() = Value::Int(3);
    rig.xl().stored[6].1 = Some(other.encode());
    self::own(&rig);
    assert_eq!(like(&library(&rig), &stored, &models()), None);

    // To keep both, it has to be blank. A sound that nobody gave a name is not.
    wanted["slot"] = json!(1);
    wanted["id"] = json!("both");
    wanted["only_if_blank"] = json!(true);
    rig.xl().stored[1].0 = "New Preset".into();
    assert!(!asks(&mut rig, &wanted, Why::Taken).is_blank);
    // Nor is an empty one with a name, as somebody may keep it for something.
    wanted["slot"] = json!(7);
    rig.xl().stored[7] = ("For Tuesday".into(), None);
    assert!(!asks(&mut rig, &wanted, Why::Taken).is_blank);
}

/// What somebody did to a preset offline.
type Change = fn(&mut Json);

#[test]
fn what_cannot_be_sent_is_refused_with_its_reason() {
    let mut rig = rig("offline-refused");
    let own = own(&rig);
    let changes: [(&str, Change); 12] = [
        ("removed blocks", |p| {
            p["blocks"].as_array_mut().unwrap().remove(0);
        }),
        ("removed blocks", |p| p["blocks"][0]["position"] = json!(14)),
        ("removed blocks", |p| {
            p["blocks"][0]["model"] = json!("HD2_Other");
        }),
        ("removed blocks", |p| {
            p["blocks"][0]["lane"] = json!(1);
            p["fork"] = json!({ "split": 0, "join": 4 });
        }),
        ("footswitches", |p| p["footswitches"][0]["color"] = json!(3)),
        ("footswitches", |p| {
            let new = json!({ "block": 1, "param": null, "controller": { "kind": "midi", "number": 9 },
                "travel": null });
            p["assignments"].as_array_mut().unwrap().push(new);
        }),
        ("never played", |p| {
            p["snapshots"][2]["enabled"][0] = json!(false);
        }),
        ("must be between", |p| {
            p["blocks"][0]["params"][0]["value"] = json!(900);
        }),
        ("tempo", |p| p["tempo"] = json!(900)),
        ("name", |p| p["snapshots"][0]["name"] = json!("   ")),
        ("at most", |p| {
            p["name"] = json!("A name that is much too long");
        }),
        ("cannot be read", |p| p["is_damaged"] = json!(true)),
    ];
    for (why, change) in changes {
        is_refused(&mut rig, &edit(&own, 0, change), why);
    }
    // All blocks gone is no way to delete it.
    let mut blank = edit(&own, 0, |_| ());
    blank["stored"] = own["stored"][9].clone();
    is_refused(&mut rig, &blank, "Delete it instead");
    blank["stored"] = Json::Null;
    is_refused(&mut rig, &blank, "nothing in that change");
    assert_eq!(writes(&rig), 0);
}

#[test]
fn knobs_that_snapshots_change_are_refused() {
    let mut rig = rig("offline-by-snapshot");
    rig.xl().load(0);
    rig.restart();
    rig.pedal
        .assign_control(1, 0, Some(firewalker::assignments::Controller::Snapshots))
        .unwrap();
    // Each snapshot has its own value of it.
    for (snapshot, value) in [(1, 0.25), (0, 0.5)] {
        rig.xl().choose_snapshot(snapshot);
        rig.xl().turn(1, false, 0, Value::F32(value));
    }
    let before = rig.xl().buffer.clone();
    rig.xl().stored[0].1 = Some(before.clone());
    rig.xl().load(PRESETS - 1);
    rig.restart();
    let own = own(&rig);
    let turned = edit(&own, 0, |p| {
        p["blocks"][0]["params"][0]["value"] = json!(0.75);
    });
    is_refused(&mut rig, &turned, "snapshots change");
    is_done(
        &mut rig,
        &edit(&own, 0, |p| {
            p["blocks"][0]["params"][1]["value"] = json!(0.75);
        }),
    );
    // Only the four bytes of the knob that was turned are others, so each snapshot still has its own value.
    let after = rig.xl().stored[0].1.clone().unwrap();
    assert_eq!(after.len(), before.len());
    let others: Vec<usize> = (0..after.len())
        .filter(|&i| after[i] != before[i])
        .collect();
    let (first, last) = (others[0], others[others.len() - 1]);
    assert!(last - first < 4, "{others:?}");
    rig.xl().load(0);
    for (snapshot, value) in [(1, 0.25), (0, 0.5)] {
        rig.xl().choose_snapshot(snapshot);
        let buffer = Preset::parse(&rig.xl().buffer).unwrap();
        let knob = buffer
            .tone
            .clone()
            .at_mut(&[0, 22])
            .and_then(|slots| match slots {
                Value::Array(slots) => match slots[1].at_mut(&[20, 11, 4])? {
                    Value::Array(values) => Some(values[0].clone()),
                    _ => None,
                },
                _ => None,
            });
        assert_eq!(knob, Some(Value::F32(value)), "snapshot {snapshot}");
    }
}

#[test]
fn what_plays_is_asked_about_and_loaded_again() {
    let mut rig = rig("offline-playing");
    let own = own(&rig);
    rig.xl().load(1);
    rig.restart();
    let epoch = rig.pedal.state().epoch;
    let mut wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    asks(&mut rig, &wanted, Why::Playing);
    wanted["even_playing"] = json!(true);
    is_done(&mut rig, &wanted);
    let state = rig.settle();
    assert_eq!((state.preset, state.tempo, state.edited), (1, 97.5, false));
    assert!(state.epoch > epoch && !state.can_undo);
}

#[test]
fn it_waits_while_anything_could_be_lost() {
    let mut rig = rig("offline-wait");
    let own = own(&rig);
    let wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    let waits = |rig: &mut Rig, why: &str| {
        let before = rig.xl().stored.clone();
        let answer = send(rig, &wanted);
        assert!(
            matches!(&answer, Answer::Wait { words } if words.contains(why)),
            "{answer:?}"
        );
        assert_eq!(rig.xl().stored, before);
    };
    rig.pedal.back_up(false).unwrap();
    waits(&mut rig, "A backup is being made");
    rig.until("made", |s| s.backups.as_ref().unwrap().running.is_none());
    rig.pedal.set_tempo(88.0).unwrap();
    waits(&mut rig, "not saved");
    rig.pedal.select_preset(0).unwrap();
    rig.settle();
    let calm = rig.keep_calm();
    rig.until("connected", |s| s.problem.is_none());
    waits(&mut rig, "track is playing");
    drop(calm);
    rig.settle();
    is_done(&mut rig, &wanted);
    rig.view();
    let other = edit(&own, 0, |stored| stored["tempo"] = json!(97.5));
    is_refused(&mut rig, &other, "not change it");
}

#[test]
fn an_empty_slot_that_plays_has_nothing_to_lose() {
    let mut rig = rig("offline-empty");
    let own = own(&rig);
    rig.xl().load(9);
    rig.restart();
    is_done(
        &mut rig,
        &edit(&own, 1, |stored| stored["tempo"] = json!(97.5)),
    );
    let models = models();
    let amp = models
        .list()
        .iter()
        .find(|m| m.name == "Brit 2204")
        .unwrap();
    let (amp, cab) = (amp.choices[0].model, amp.choices[0].cab);
    let spot = rig.pedal.state().spots[0].id;
    rig.pedal.add_block(spot, amp, cab).unwrap();
    rig.settle();
    let answer = send(
        &mut rig,
        &edit(&own, 0, |stored| stored["tempo"] = json!(97.5)),
    );
    assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
}

#[test]
fn nothing_is_written_without_a_copy_of_what_it_replaces() {
    let mut rig = rig("offline-no-copy");
    let own = own(&rig);
    let wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    let folder = rig.folder.clone();
    let aside = folder.with_extension("aside");
    fs::rename(&folder, &aside).unwrap();
    fs::write(&folder, "in the way").unwrap();
    let answer = send(&mut rig, &wanted);
    fs::remove_file(&folder).unwrap();
    fs::rename(&aside, &folder).unwrap();
    assert!(
        matches!(&answer, Answer::Wait { words } if words.contains("Nothing was written")),
        "{answer:?}"
    );
    assert_eq!(writes(&rig), 0);
}

#[test]
fn deleting_is_only_done_when_it_is_asked_for() {
    let mut rig = rig("offline-delete");
    let own = own(&rig);
    let mut wanted = edit(&own, 1, |_| ());
    wanted["what"] = json!("delete");
    let rest = others(&rig, 1);
    let old = rig.xl().stored[1].clone();
    rig.xl().stored[1].0 = "Another".into();
    asks(&mut rig, &wanted, Why::Changed);
    rig.xl().stored[1] = old.clone();
    is_done(&mut rig, &wanted);
    assert_eq!(rig.xl().stored[1].1, None);
    assert_eq!(others(&rig, 1), rest);
    let kept = library(&rig).with_fingerprint(own["fingerprints"][1].as_str().unwrap(), 1);
    assert_eq!(kept, Some(old.1));
}

/// What the pedal does with a preset while it is written.
fn meddled(name: &str, act: impl FnOnce(&mut Xl) + Send + 'static) -> (Rig, Answer) {
    let mut rig = rig(name);
    let own = own(&rig);
    let wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    rig.xl().meanwhile = Some(("meddle", Box::new(act)));
    let edit: Edit = serde_json::from_value(wanted).unwrap();
    let answer = match rig.pedal.send_edit(&edit, None) {
        Ok(Tried::Answered(answer) | Tried::OtherBlocks(answer)) => answer,
        Err(words) => Answer::Wait { words },
    };
    (rig, answer)
}

#[test]
fn what_did_not_come_out_right_is_put_back() {
    for snapshot_only in [false, true] {
        let name = format!("offline-wrong-{snapshot_only}");
        let (rig, answer) = meddled(&name, move |xl| {
            let mut preset = Preset::parse(&xl.stored[1].1.clone().unwrap()).unwrap();
            if snapshot_only {
                assert!(preset.set_snapshot_name(1, "Other"));
            } else {
                assert!(preset.set_tempo(61.0));
            }
            xl.stored[1].1 = Some(preset.encode());
        });
        assert!(
            matches!(&answer, Answer::Failed { words } if words.contains("The old version is back")),
            "{answer:?}"
        );
        assert_eq!(
            rig.xl().stored[1],
            ("Bypassed".into(), Some(fixture("bypassed")))
        );
    }
}

#[test]
fn a_cable_that_is_pulled_halfway_is_sorted_out_by_sending_it_again() {
    let (mut rig, answer) = meddled("offline-unplugged", |xl| xl.unplugged = true);
    assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
    rig.xl().unplugged = false;
    rig.until("connected again", |s| s.problem.is_none());
    let library = library(&rig);
    let (folder, contents) = library.latest().unwrap();
    let own = serde_json::to_value(known(&folder, &contents, &models())).unwrap();
    is_done(
        &mut rig,
        &edit(&own, 1, |stored| stored["tempo"] = json!(97.5)),
    );
}

#[test]
fn the_simulated_pedal_says_no_at_once() {
    let edit = json!({ "id": "a", "slot": 1, "what": "delete" });
    let edit: Edit = serde_json::from_value(edit).unwrap();
    let tried = firewalker::sim::SimulatedPedal::new().send_edit(&edit, None);
    assert!(
        matches!(tried, Ok(Tried::Answered(Answer::Refused { .. }))),
        "{tried:?}"
    );
}

/// A preset whose first knob is moved by snapshots, with this value in the second one. A phone sees the same whatever
/// that is.
fn hidden(rig: &mut Rig, value: f32) -> Vec<u8> {
    rig.xl().load(0);
    rig.restart();
    rig.pedal
        .assign_control(1, 0, Some(firewalker::assignments::Controller::Snapshots))
        .unwrap();
    let mut xl = rig.xl();
    xl.choose_snapshot(1);
    xl.turn(1, false, 0, Value::F32(value));
    xl.choose_snapshot(0);
    xl.buffer.clone()
}

/// What the first knob is in the second snapshot.
fn in_second(rig: &Rig, slot: usize) -> f32 {
    let mut xl = rig.xl();
    xl.load(slot);
    xl.choose_snapshot(1);
    let value = xl.sound().slots[1].values[0];
    xl.load(PRESETS - 1);
    value
}

/// Two presets that look the same to a phone, in the third and the fourth slot.
fn two_alike(name: &str, names: [&str; 2]) -> Rig {
    let mut rig = rig(name);
    for (slot, value) in [(2, 0.25), (3, 0.875)] {
        let bytes = hidden(&mut rig, value);
        rig.xl().stored[slot] = (names[slot - 2].into(), Some(bytes));
    }
    rig.xl().load(PRESETS - 1);
    rig.restart();
    rig
}

#[test]
fn a_copy_that_looks_like_what_it_replaces_is_still_a_copy() {
    for names in [["Target", "Source"], ["Same", "Same"]] {
        let mut rig = two_alike(&format!("offline-alike-{}", names[1]), names);
        let own = own(&rig);
        let mut wanted = edit(&own, 2, |_| ());
        wanted["stored"] = own["stored"][3].clone();
        let asked = |wanted: &Json| serde_json::from_value::<Edit>(wanted.clone()).unwrap();
        let is_unsure = may_be_another(&library(&rig), &asked(&wanted), &models());
        assert_eq!(
            is_unsure,
            names[0] != names[1],
            "with one name, nothing was changed"
        );
        wanted["stored"]["blocks"][0]["params"][1]["value"] = json!(0.625);
        assert!(!may_be_another(&library(&rig), &asked(&wanted), &models()));
        wanted["stored"] = own["stored"][3].clone();

        let print = own["fingerprints"][3].as_str().unwrap();
        wanted["copied_from"] = json!(print);
        let original = library(&rig).with_fingerprint(print, 2);
        let tried = send_with(&mut rig, &wanted, original.clone());
        assert!(
            matches!(tried, Tried::Answered(Answer::Done { .. })),
            "{tried:?}"
        );
        assert!((in_second(&rig, 2) - 0.875).abs() < 1e-6, "{names:?}");
        // Without the note, the slot tells.
        fs::remove_file(rig.folder.join(".sent.json")).unwrap();
        let before = writes(&rig);
        let tried = send_with(&mut rig, &wanted, original);
        assert!(
            matches!(tried, Tried::Answered(Answer::Done { .. })),
            "{tried:?}"
        );
        assert_eq!(writes(&rig), before);
    }

    // A new name alone is no copy, and nor is a knob.
    let rig = two_alike("offline-alike-renamed", ["Target", "Source"]);
    let own = own(&rig);
    let changes: [Change; 2] = [|p| p["name"] = json!("Mine"), |p| p["tempo"] = json!(97.5)];
    for change in changes {
        let edit: Edit = serde_json::from_value(edit(&own, 2, change)).unwrap();
        assert!(!may_be_another(&library(&rig), &edit, &models()));
    }
}

#[test]
fn what_somebody_does_on_the_pedal_meanwhile_is_not_lost() {
    let mut rig = rig("offline-turned");
    let own = own(&rig);
    rig.xl().load(1);
    rig.restart();
    let mut wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    wanted["even_playing"] = json!(true);
    let turn = |xl: &mut Xl| {
        xl.turn(1, false, 1, Value::F32(0.125));
        xl.announce(30);
    };
    rig.xl().meanwhile = Some(("turn", Box::new(turn)));
    is_done(&mut rig, &wanted);
    assert!(rig.settle().edited);
    assert!((rig.xl().sound().slots[1].values[1] - 0.125).abs() < 1e-6);

    // Somebody loads the slot right after it was read, so its older version plays.
    let mut rig = self::rig("offline-loaded");
    let own = self::own(&rig);
    let wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    let load = |xl: &mut Xl| {
        xl.playing = 1;
        xl.buffer = fixture("bypassed");
        xl.announce(8);
        xl.announce(4);
    };
    rig.xl().meanwhile = Some(("load", Box::new(load)));
    is_done(&mut rig, &wanted);
    let state = rig.settle_long();
    assert_eq!(
        (state.preset, state.edited),
        (1, true),
        "it is not what the slot has"
    );
}

/// One of the parts of a snapshot.
fn part(preset: &mut Preset, snapshot: usize, key: i64) -> &mut Value {
    let Some(Value::Array(all)) = preset.tone.at_mut(&[10, 10]) else {
        panic!("a preset has snapshots")
    };
    all[snapshot].at_mut(&[key]).unwrap()
}

#[test]
fn what_only_the_pedal_knows_of_a_snapshot_has_to_come_out_right_too() {
    let tries = [
        ("tempo", 0, 5, Value::F32(61.0)),
        ("color", 0, 12, Value::Int(7)),
        ("tempo-elsewhere", 1, 5, Value::F32(61.0)),
        ("played", 1, 0, Value::Bool(false)),
    ];
    for (what, snapshot, key, value) in tries {
        let mut rig = two_alike(&format!("offline-wrong-{what}"), ["Target", "Source"]);
        let own = own(&rig);
        let wanted = edit(&own, 2, |stored| stored["tempo"] = json!(97.5));
        let meddle = move |xl: &mut Xl| {
            let mut preset = Preset::parse(&xl.stored[2].1.clone().unwrap()).unwrap();
            *part(&mut preset, snapshot, key) = value.clone();
            xl.stored[2].1 = Some(preset.encode());
        };
        let before = rig.xl().stored[2].clone();
        rig.xl().meanwhile = Some(("meddle", Box::new(meddle)));
        let answer = send(&mut rig, &wanted);
        assert!(
            matches!(answer, Answer::Failed { .. }),
            "{what}: {answer:?}"
        );
        assert_eq!(rig.xl().stored[2], before, "{what}");
    }
}

#[test]
fn a_snapshot_without_a_tempo_of_its_own_gets_none() {
    let mut rig = rig("offline-tempo");
    let bytes = rig.xl().stored[0].1.clone().unwrap();
    let mut preset = Preset::parse(&bytes).unwrap();
    for snapshot in 0..4 {
        *part(&mut preset, snapshot, 5) = Value::F32(0.0);
    }
    rig.xl().stored[0].1 = Some(preset.encode());
    let own = own(&rig);
    is_done(&mut rig, &edit(&own, 0, |p| p["tempo"] = json!(97.0)));
    let stored = rig.xl().stored[0].1.clone().unwrap();
    let stored = Preset::parse(&stored).unwrap();
    let tempos: Vec<_> = stored.snapshot_details().iter().map(|d| d.tempo).collect();
    assert_eq!((stored.tempo(), tempos), (Some(97.0), vec![Some(0.0); 4]));
}

#[test]
fn a_snapshot_that_never_played_does_not_hide_that_it_arrived() {
    let mut rig = rig("offline-never");
    let own = own(&rig);
    let wanted = edit(&own, 0, |p| p["snapshots"][0]["enabled"][0] = json!(false));
    is_done(&mut rig, &wanted);
    fs::remove_file(rig.folder.join(".sent.json")).unwrap();
    let before = writes(&rig);
    is_done(&mut rig, &wanted);
    assert_eq!(writes(&rig), before);
}

#[test]
fn what_was_replaced_stays_when_few_backups_are_kept() {
    let mut rig = rig("offline-few");
    let own = own(&rig);
    library(&rig).keep_at_most(Some(2)).unwrap();
    rig.xl().stored[1].0 = "Precious".into();
    let precious = rig.xl().stored[1].1.clone().unwrap();
    let mut wanted = edit(&own, 1, |stored| stored["tempo"] = json!(97.5));
    wanted["replace"] = json!(now(&rig, 1));
    let print = own["fingerprints"][1].as_str().unwrap();
    let began = library(&rig).with_fingerprint(print, 1);
    send_with(&mut rig, &wanted, began);
    let folder = fs::read_dir(rig.folder.join("before saving")).unwrap();
    let kept: Vec<_> = folder.map(|file| file.unwrap().path()).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].to_str().unwrap().contains("Precious"));
    assert_eq!(fs::read(&kept[0]).unwrap(), precious);
}

#[test]
fn another_snapshot_that_plays_is_no_change() {
    let mut rig = two_alike("offline-snapshot", ["Target", "Source"]);
    let own = own(&rig);
    let play = |rig: &mut Rig, snapshot| {
        let mut xl = rig.xl();
        xl.load(2);
        xl.announce(8);
        xl.announce(4);
        xl.choose_snapshot(snapshot);
        xl.announce(42);
        xl.announce(46);
    };
    play(&mut rig, 1);
    let state = rig.settle_long();
    assert_eq!((state.preset, state.snapshot, state.edited), (2, 1, false));
    let mut wanted = edit(&own, 2, |stored| stored["tempo"] = json!(97.5));
    wanted["even_playing"] = json!(true);
    is_done(&mut rig, &wanted);
    assert!(!rig.settle_long().edited);
}

#[test]
fn what_is_built_in_an_empty_slot_meanwhile_is_not_lost() {
    let mut rig = rig("offline-built");
    rig.xl().load(10);
    rig.restart();
    let own = own(&rig);
    let mut wanted = edit(&own, 10, |_| ());
    wanted["stored"] = own["stored"][1].clone();
    let print = own["fingerprints"][1].as_str().unwrap();
    wanted["copied_from"] = json!(print);
    wanted["even_playing"] = json!(true);
    wanted["only_if_blank"] = json!(true);
    let original = library(&rig).with_fingerprint(print, 10);
    let model = Preset::parse(&fixture("bypassed")).unwrap().slots[1].model;
    let build = move |xl: &mut Xl| {
        xl.place(5, i64::from(model.unwrap()), -1);
        xl.turn(5, false, 0, Value::F32(0.123));
        xl.announce(30);
    };
    rig.xl().meanwhile = Some(("build", Box::new(build)));
    let tried = send_with(&mut rig, &wanted, original);
    assert!(
        matches!(tried, Tried::Answered(Answer::Done { .. })),
        "{tried:?}"
    );
    assert!(rig.settle_long().edited);
    assert!((rig.xl().sound().slots[5].values[0] - 0.123).abs() < 1e-6);
}

#[test]
fn the_same_change_in_two_alike_is_no_copy() {
    let mut rig = rig("offline-twins");
    let bytes = rig.xl().stored[1].1.clone();
    rig.xl().stored[5] = ("Its Twin".into(), bytes);
    let phone = own(&rig);
    let edits = [1, 5].map(|slot| edit(&phone, slot, |stored| stored["tempo"] = json!(97.5)));
    let is_unsure = |rig: &Rig| {
        edits.iter().any(|edit| {
            let edit: Edit = serde_json::from_value(edit.clone()).unwrap();
            may_be_another(&library(rig), &edit, &models())
        })
    };
    for edit in &edits {
        assert!(!is_unsure(&rig));
        is_done(&mut rig, edit);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        own(&rig);
    }
    assert!(!is_unsure(&rig));
}

#[test]
fn unsaved_changes_in_another_snapshot_are_not_lost_after_a_restart() {
    let mut rig = two_alike("offline-restart", ["Target", "Source"]);
    let own = own(&rig);
    {
        let mut xl = rig.xl();
        xl.load(2);
        xl.choose_snapshot(1);
        xl.turn(1, false, 0, Value::F32(0.5));
        xl.choose_snapshot(0);
    }
    rig.restart();
    let mut wanted = edit(&own, 2, |stored| stored["tempo"] = json!(97.5));
    wanted["even_playing"] = json!(true);
    let before = writes(&rig);
    let answer = send(&mut rig, &wanted);
    assert!(
        matches!(&answer, Answer::Wait { words } if words.contains("not saved")),
        "{answer:?}"
    );
    assert_eq!(writes(&rig), before);
    assert!(!rig.folder.join("before saving").exists());
    let mut xl = rig.xl();
    xl.choose_snapshot(1);
    assert!((xl.sound().slots[1].values[0] - 0.5).abs() < 1e-6);
}

#[test]
fn what_the_pedal_rewrites_as_it_loads_is_not_taken_for_a_change() {
    let mut rig = two_alike("offline-rewritten", ["Target", "Source"]);
    let own = own(&rig);
    rig.xl().rewrites = true;
    let mut wanted = edit(&own, 2, |stored| stored["tempo"] = json!(97.5));
    wanted["even_playing"] = json!(true);
    let waits = |rig: &mut Rig| {
        let answer = send(rig, &wanted);
        matches!(&answer, Answer::Wait { words } if words.contains("not saved"))
    };
    // Nobody can tell what was loaded before the server started.
    rig.xl().load(2);
    rig.restart();
    assert!(waits(&mut rig));
    rig.pedal.select_preset(2).unwrap();
    rig.settle();
    is_done(&mut rig, &wanted);

    // The pedal builds other blocks too while such a preset plays.
    let wanted = edit(&own, 1, |stored| {
        add(stored, new_block("Minotaur", 100, 0, 7));
    });
    let same = rig.xl().stored[3].clone();
    rig.xl().stored[PRESETS - 1] = same;
    rig.pedal.select_preset(PRESETS - 1).unwrap();
    rig.settle();
    is_built(&mut rig, &wanted);
}

/* ---------- Presets with other blocks, which the pedal builds ---------- */

/// A new block as a phone adds it, with every knob where it starts.
fn new_block(name: &str, id: u32, lane: u8, column: u8) -> Json {
    let models = models();
    let mut all = (0..2000).map(|number| models.new_block(number));
    let block = all.find(|block| block.name == name && block.model.is_some());
    let mut block = serde_json::to_value(block.expect("there is one with that name")).unwrap();
    block["id"] = json!(id);
    block["lane"] = json!(lane);
    block["position"] = json!(column * 2);
    block
}

/// Add it to a preset, on in every snapshot.
fn add(stored: &mut Json, block: Json) {
    stored["blocks"].as_array_mut().unwrap().push(block);
    for snapshot in stored["snapshots"].as_array_mut().unwrap() {
        snapshot["enabled"]
            .as_array_mut()
            .unwrap()
            .push(json!(true));
    }
}

/// Take one out, and its cab with it.
fn remove(stored: &mut Json, id: &Json) {
    while let Some(place) = stored["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .position(|block| block["id"] == *id || block["part_of"] == *id)
    {
        let block = stored["blocks"].as_array_mut().unwrap().remove(place);
        for snapshot in stored["snapshots"].as_array_mut().unwrap() {
            snapshot["enabled"].as_array_mut().unwrap().remove(place);
        }
        let assignments = stored["assignments"].as_array_mut().unwrap();
        assignments.retain(|assignment| assignment["block"] != block["id"]);
    }
}

/// Send it with the yes to building it, as the server does once no backup has such a preset.
fn build(rig: &mut Rig, edit: &Json) -> Answer {
    let mut edit: Edit = serde_json::from_value(edit.clone()).unwrap();
    edit.even_building = true;
    edit.may_build = true;
    match rig.pedal.send_edit(&edit, None) {
        Ok(Tried::Answered(answer) | Tried::OtherBlocks(answer)) => answer,
        Err(words) => Answer::Wait { words },
    }
}

/// It is built and written, and the slot has all that the phone wanted. What played plays again.
fn is_built(rig: &mut Rig, edit: &Json) {
    let slot = usize::try_from(edit["slot"].as_u64().unwrap()).unwrap();
    let (rest, sound) = (others(rig, slot), rig.xl().buffer.clone());
    let answer = build(rig, edit);
    assert!(matches!(answer, Answer::Done { .. }), "{answer:?}");
    assert_eq!(
        others(rig, slot),
        rest,
        "nothing is stored where it is built"
    );
    assert_eq!(rig.xl().playing, PRESETS - 1);
    assert_eq!(rig.xl().buffer, sound);
    let state = rig.settle();
    assert!(!state.edited && state.preset == PRESETS - 1 && !state.can_undo);
    let (name, bytes) = rig.xl().stored[slot].clone();
    let read = Description::of(&name, bytes.as_deref(), &models());
    let wanted: Edit = serde_json::from_value(edit.clone()).unwrap();
    assert!(read.has_blocks_of(&wanted.stored.unwrap()), "{read:?}");
}

#[test]
fn a_preset_with_other_blocks_is_built_in_a_blank_slot() {
    let mut rig = rig("offline-blocks");
    let own = own(&rig);
    let wanted = edit(&own, 1, |stored| {
        let blocks = stored["blocks"].as_array().unwrap().clone();
        let first = blocks[0]["id"].clone();
        remove(stored, &first);
        add(stored, new_block("Minotaur", 90, 0, 7));
        stored["blocks"].as_array_mut().unwrap().last_mut().unwrap()["params"][0]["value"] =
            json!(0.25);
        stored["tempo"] = json!(97.5);
    });
    // Without a yes, nothing happens, and without the switch for it there is no question.
    let mut asked: Edit = serde_json::from_value(wanted.clone()).unwrap();
    assert!(matches!(
        rig.pedal.send_edit(&asked, None).unwrap(),
        Tried::OtherBlocks(Answer::Refused { .. })
    ));
    asked.may_build = true;
    let heard = rig.xl().asked(op::SELECT_PRESET);
    let answer = rig.pedal.send_edit(&asked, None).unwrap();
    assert!(
        matches!(
            &answer,
            Tried::Answered(Answer::Ask {
                why: Why::Building,
                ..
            })
        ),
        "{answer:?}"
    );
    // Tries are gone afterwards, so they are only spoken of if there are any.
    let words = |answer: Tried| match answer {
        Tried::Answered(Answer::Ask { words, .. }) => words,
        other => panic!("{other:?}"),
    };
    assert!(!words(answer).contains("tries"));
    rig.pedal.keep_try().unwrap();
    let answer = rig.pedal.send_edit(&asked, None).unwrap();
    assert!(words(answer).ends_with("so save what you want to keep first."));
    asked.even_building = true;
    asked.only_check = true;
    let answer = rig.pedal.send_edit(&asked, None).unwrap();
    assert!(
        matches!(&answer, Tried::Answered(Answer::Ready { .. })),
        "{answer:?}"
    );
    let loads = rig.xl().asked(op::SELECT_PRESET);
    assert_eq!((loads, writes(&rig)), (heard, 0));
    is_built(&mut rig, &wanted);
    // The same again is known.
    let writes_then = writes(&rig);
    is_done(&mut rig, &wanted);
    assert_eq!(writes(&rig), writes_then);
}

#[test]
fn a_new_preset_is_built_from_nothing_with_two_paths() {
    let mut rig = rig("offline-new");
    let own = own(&rig);
    let wanted = edit(&own, 5, |stored| {
        stored["name"] = json!("From the couch");
        add(stored, new_block("Minotaur", 1, 0, 0));
        add(stored, new_block("Scream 808", 2, 0, 2));
        add(stored, new_block("Simple Delay", 3, 1, 3));
        stored["fork"] = json!({ "split": 4, "join": 10 });
        // Turned off everywhere, also where nothing ever played.
        for snapshot in stored["snapshots"].as_array_mut().unwrap() {
            snapshot["enabled"][1] = json!(false);
        }
    });
    is_built(&mut rig, &wanted);
}

#[test]
fn a_block_is_on_in_any_snapshots_that_never_played_however_the_pedal_counts_those() {
    let ways = [
        [true, true, true, false],
        [false, false, false, true],
        [false, true, true, false],
        [true, false, true, false],
        [false, true, true, true],
    ];
    let try_it = |way: usize, is_on: [bool; 4]| {
        for (wants_a_change, slot) in [(false, 5), (true, 5), (true, 0)] {
            let name = format!("silent-{way}-{wants_a_change}-{slot}");
            let mut rig = rig(&name);
            let before = own(&rig);
            rig.xl().wants_a_change = wants_a_change;
            let wanted = edit(&before, slot, |stored| {
                if slot == 5 {
                    stored["name"] = json!("From the couch");
                    add(stored, new_block("Minotaur", 1, 0, 0));
                }
                add(stored, new_block("Scream 808", 90, 0, 7));
                let at = stored["blocks"].as_array().unwrap().len() - 1;
                for (index, on) in is_on.into_iter().enumerate() {
                    stored["snapshots"][index]["enabled"][at] = json!(on);
                }
            });
            is_built(&mut rig, &wanted);
            let read = own(&rig);
            let stored = &read["stored"][slot];
            let blocks = stored["blocks"].as_array().unwrap();
            let at = blocks.iter().position(|b| b["name"] == "Scream 808");
            let snapshots = stored["snapshots"].as_array().unwrap();
            let found: Vec<_> = snapshots
                .iter()
                .map(|s| s["enabled"][at.unwrap()].as_bool())
                .collect();
            assert_eq!(found, is_on.map(Some), "{name}");
        }
    };
    // All at once, as the pretend pedal mostly waits.
    std::thread::scope(|scope| {
        for (way, is_on) in ways.into_iter().enumerate() {
            scope.spawn(move || try_it(way, is_on));
        }
    });
}

#[test]
fn a_second_path_that_is_only_half_built_does_not_get_in_the_way() {
    let mut rig = rig("offline-half-a-path");
    let own = own(&rig);
    let wanted = edit(&own, 5, |stored| {
        stored["name"] = json!("From the couch");
        add(stored, new_block("Simple Delay", 3, 1, 3));
        stored["fork"] = json!({ "split": 4, "join": 10 });
    });
    // The block is there, and the pedal does not know yet where its path begins.
    rig.xl().while_placing = Some(Box::new(|xl| xl.unplugged = true));
    let answer = build(&mut rig, &wanted);
    assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
    rig.xl().unplugged = false;
    let state = rig.until("connected again", |s| s.problem.is_none());
    assert!(state.edited && state.blocks.len() == 1, "{state:?}");
}

#[test]
fn blocks_are_moved_and_exchanged() {
    let mut rig = rig("offline-moved");
    let own = own(&rig);
    let wanted = edit(&own, 0, |stored| {
        let blocks = stored["blocks"].as_array_mut().unwrap();
        // The first two change places.
        let (one, other) = (blocks[0]["position"].clone(), blocks[1]["position"].clone());
        assert!(blocks[0]["part_of"].is_null() && blocks[1]["part_of"].is_null());
        (blocks[0]["position"], blocks[1]["position"]) = (other, one);
    });
    is_built(&mut rig, &wanted);
}

#[test]
fn a_second_edit_can_go_on_with_the_numbers_of_the_phone() {
    let mut rig = rig("offline-numbers");
    rig.xl().load(0);
    rig.xl().put_on_switch(3, 1, 1);
    let bytes = rig.xl().buffer.clone();
    rig.xl().stored[0].1 = Some(bytes);
    rig.xl().load(PRESETS - 1);
    rig.restart();
    let swapped = edit(&own(&rig), 0, |stored| {
        let blocks = stored["blocks"].as_array_mut().unwrap();
        let (one, other) = (blocks[0]["position"].clone(), blocks[1]["position"].clone());
        (blocks[0]["position"], blocks[1]["position"]) = (other, one);
    });
    is_built(&mut rig, &swapped);
    let slot = rig.xl().stored[0].clone();
    // The phone has no newer backup yet. So its blocks are still called what they were before they changed places.
    let base = swapped["stored"].clone();
    let mut stored = base.clone();
    add(&mut stored, new_block("Minotaur", 90, 0, 7));
    let again = json!({
        "id": "the second", "slot": 0, "what": "change", "fingerprint": now(&rig, 0), "base": base, "stored": stored,
    });
    is_built(&mut rig, &again);
    let after = rig.xl().stored[0].clone();
    // With the numbers of a new backup, it comes out the same.
    rig.xl().stored[0] = slot;
    rig.restart();
    let mut anew = edit(&own(&rig), 0, |stored| {
        add(stored, new_block("Minotaur", 90, 0, 7));
    });
    anew["id"] = json!("the same with a new backup");
    is_built(&mut rig, &anew);
    assert_eq!(rig.xl().stored[0], after);
}

#[test]
fn what_switches_a_block_stays_if_it_becomes_another_one() {
    let mut rig = rig("offline-switched");
    rig.xl().load(0);
    rig.xl().put_on_switch(3, 1, 1);
    let bytes = rig.xl().buffer.clone();
    rig.xl().stored[0].1 = Some(bytes);
    rig.xl().load(PRESETS - 1);
    rig.restart();
    let own = own(&rig);
    let has_switch = |stored: &Json| {
        let all = stored["assignments"].as_array().unwrap();
        all.iter().any(|a| a["block"] == 1 && a["param"].is_null())
    };
    assert!(has_switch(&own["stored"][0]));
    let wanted = edit(&own, 0, |stored| {
        let (old, mut new) = (stored["blocks"][0].clone(), new_block("Minotaur", 1, 0, 0));
        assert_eq!(old["id"], 1);
        new["position"] = old["position"].clone();
        new["enabled"] = old["enabled"].clone();
        stored["blocks"][0] = new;
        let all = stored["assignments"].as_array_mut().unwrap();
        all.retain(|a| a["block"] != 1 || a["param"].is_null());
    });
    is_built(&mut rig, &wanted);
}

#[test]
fn what_cannot_be_built_is_said_and_touches_no_slot() {
    let mut rig = rig("offline-no-room");
    let own = own(&rig);
    let before = rig.xl().stored.clone();
    let with = |block: Json| edit(&own, 1, move |stored| add(stored, block));
    let sound = rig.xl().buffer.clone();
    let is_refused = |rig: &mut Rig, edit: &Json, why: &str| {
        let answer = build(rig, edit);
        assert!(
            matches!(&answer, Answer::Refused { words } if words.contains(why)),
            "{answer:?}"
        );
        assert_eq!(rig.xl().stored, before);
        assert_eq!(rig.xl().playing, PRESETS - 1);
        assert_eq!(rig.xl().buffer, sound);
    };
    let taken = own["stored"][1]["blocks"][0]["position"].as_u64().unwrap() as u8 / 2;
    is_refused(
        &mut rig,
        &with(new_block("Minotaur", 90, 0, taken)),
        "same place",
    );
    is_refused(
        &mut rig,
        &with(new_block("Minotaur", 90, 0, 8)),
        "does not have",
    );
    is_refused(
        &mut rig,
        &with(new_block("Minotaur", 90, 1, 7)),
        "two paths",
    );
    let mut vague = new_block("Minotaur", 90, 0, 7);
    vague["number"] = Json::Null;
    is_refused(&mut rig, &with(vague), "mono or stereo");
    // No processing power is left, which only the pedal knows.
    let fine = with(new_block("Minotaur", 90, 0, 7));
    rig.xl().refuse.insert(op::SET_MODEL, -306);
    is_refused(&mut rig, &fine, "no processing power left for Minotaur");
    rig.xl().refuse.insert(op::SET_MODEL, -3);
    is_refused(&mut rig, &fine, "refused Minotaur");
    rig.xl().refuse.clear();
    is_built(&mut rig, &fine);
}

#[test]
fn a_full_preset_is_built_and_no_fuller_one() {
    let mut rig = rig("offline-full");
    let own = own(&rig);
    let full = |count: u8| {
        edit(&own, 5, move |stored| {
            stored["name"] = json!("Full");
            for column in 0..count {
                // The pedal gives some of them a switch or a pedal by itself.
                let name = ["Minotaur", "UK Wah 846", "Simple Delay"][usize::from(column) % 3];
                add(stored, new_block(name, u32::from(column) + 50, 0, column));
            }
        })
    };
    let answer = build(&mut rig, &full(9));
    assert!(matches!(answer, Answer::Refused { .. }), "{answer:?}");
    is_built(&mut rig, &full(8));
}

#[test]
fn an_amp_brings_its_cab_and_what_was_removed_takes_its_switch_along() {
    let mut rig = rig("offline-amp");
    rig.xl().load(0);
    rig.xl().put_on_switch(3, 1, 1);
    let bytes = rig.xl().buffer.clone();
    rig.xl().stored[0].1 = Some(bytes);
    rig.xl().load(PRESETS - 1);
    rig.restart();
    let own = own(&rig);
    let models = models();
    let amps = (0..2000).map(|number| (number, models.new_block(number)));
    let (amp, cab) = amps
        .filter(|(_, block)| block.model.is_some())
        .find_map(|(amp, _)| {
            let cab = (0..2000).find(|cab| models.can_add(amp, Some(*cab)))?;
            Some((models.new_block(amp), models.new_block(cab)))
        })
        .unwrap();
    let wanted = edit(&own, 0, |stored| {
        remove(stored, &json!(1));
        let (mut amp, mut cab) = (json!(amp), json!(cab));
        (amp["id"], amp["lane"], amp["position"]) = (json!(70), json!(0), json!(14));
        (cab["id"], cab["lane"], cab["position"]) = (json!(71), json!(0), json!(15));
        cab["part_of"] = json!(70);
        add(stored, amp);
        add(stored, cab);
    });
    is_built(&mut rig, &wanted);
    assert_eq!(crate::own(&rig)["stored"][0]["assignments"], json!([]));
}

#[test]
fn what_cannot_be_written_later_is_refused_before_anything_is_heard() {
    let mut rig = rig("offline-early");
    let own = own(&rig);
    let switch = |block: u32| {
        json!({ "block": block, "param": null, "controller": { "kind": "footswitch", "number": 2 },
            "travel": null })
    };
    let drive = || new_block("Minotaur", 90, 0, 7);
    let first = own["stored"][1]["blocks"][0]["id"].as_u64().unwrap() as u32;
    let change = |more: &dyn Fn(&mut Json)| {
        edit(&own, 1, |stored| {
            add(stored, drive());
            more(stored);
        })
    };
    let assign = |stored: &mut Json, block| {
        stored["assignments"]
            .as_array_mut()
            .unwrap()
            .push(switch(block));
    };
    let wrong = [
        ("footswitches", change(&|stored| assign(stored, 90))),
        ("footswitches", change(&|stored| assign(stored, first))),
        (
            "footswitches",
            change(&|stored| stored["footswitches"][0]["color"] = json!(3)),
        ),
        (
            "must be between",
            change(&|stored| stored["blocks"][0]["params"][0]["value"] = json!(900)),
        ),
        (
            "must be between",
            change(&|stored| {
                let new = stored["blocks"].as_array_mut().unwrap().last_mut().unwrap();
                new["params"][0]["value"] = json!(900);
            }),
        ),
        ("tempo", change(&|stored| stored["tempo"] = json!(900))),
        (
            "name",
            change(&|stored| stored["snapshots"][0]["name"] = json!("   ")),
        ),
    ];
    let loads = rig.xl().asked(op::SELECT_PRESET);
    for (why, edit) in wrong {
        let answer = build(&mut rig, &edit);
        assert!(
            matches!(&answer, Answer::Refused { words } if words.contains(why)),
            "{why}: {answer:?}"
        );
    }
    assert_eq!(rig.xl().asked(op::SELECT_PRESET), loads);
}

#[test]
fn a_new_block_can_be_off_in_one_snapshot_and_keeps_what_the_pedal_gives_it() {
    let mut rig = rig("offline-one-snapshot");
    let own = own(&rig);
    let models = models();
    let new = serde_json::to_value(firewalker::new_blocks::NewBlocks::of(&models)).unwrap();
    let all = new["blocks"].as_object().unwrap().values();
    let wah = all
        .clone()
        .find(|one| one["block"]["name"] == "UK Wah 846")
        .unwrap();
    let wanted = edit(&own, 5, |stored| {
        stored["name"] = json!("Solo only");
        add(stored, new_block("Minotaur", 1, 0, 0));
        add(stored, new_block("UK Wah 846", 2, 0, 1));
        for index in [0, 1, 3] {
            stored["snapshots"][index]["enabled"][0] = json!(false);
        }
        // As the page does it.
        for mut given in wah["assignments"].as_array().unwrap().clone() {
            given["block"] = json!(2);
            stored["assignments"].as_array_mut().unwrap().push(given);
        }
    });
    is_built(&mut rig, &wanted);
    let now = crate::own(&rig)["stored"][5].clone();
    let is_on: Vec<_> = (0..4)
        .map(|index| now["snapshots"][index]["enabled"].clone())
        .collect();
    let (off, on) = (json!([false, true]), json!([true, true]));
    assert_eq!(is_on, [off.clone(), off.clone(), on, off]);
    assert_ne!(now["assignments"], json!([]));
}

#[test]
fn nothing_is_built_without_a_blank_slot() {
    let mut rig = rig("offline-none-blank");
    for (name, _) in &mut rig.xl().stored {
        if name == "New Preset" {
            *name = "Kept for something".into();
        }
    }
    rig.restart();
    let own = own(&rig);
    let wanted = edit(&own, 1, |stored| {
        add(stored, new_block("Minotaur", 90, 0, 7));
    });
    let loads = rig.xl().asked(op::SELECT_PRESET);
    let answer = build(&mut rig, &wanted);
    assert!(
        matches!(&answer, Answer::Wait { words } if words.contains("none is blank")),
        "{answer:?}"
    );
    assert_eq!(rig.xl().asked(op::SELECT_PRESET), loads);
}

#[test]
fn somebody_who_loads_another_preset_meanwhile_keeps_it() {
    let mut rig = rig("offline-build-loaded");
    let own = own(&rig);
    let before = rig.xl().stored.clone();
    let wanted = edit(&own, 1, |stored| {
        add(stored, new_block("Minotaur", 90, 0, 7));
    });
    rig.xl().while_placing = Some(Box::new(|xl| xl.load(0)));
    let answer = build(&mut rig, &wanted);
    assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
    assert_eq!(rig.xl().playing, 0);
    assert_eq!(rig.xl().stored, before);
    let state = rig.settle();
    assert!(state.preset == 0 && !state.edited, "{state:?}");
}

#[test]
fn what_is_switched_while_a_built_preset_is_written_stays() {
    for (is_announced, is_left) in [(true, true), (false, true), (true, false), (false, false)] {
        let mut rig = rig(&format!("offline-pressed-{is_announced}-{is_left}"));
        let own = own(&rig);
        let wanted = with_a_block(&own);
        let was_on = rig.xl().sound().slots[1].enabled;
        let press = move |xl: &mut Xl| {
            xl.switch(1, !was_on);
            if is_announced {
                xl.announce(49);
            }
        };
        rig.xl().meanwhile = Some(("press", Box::new(press)));
        let answer = build(&mut rig, &wanted);
        assert!(matches!(answer, Answer::Done { .. }), "{answer:?}");
        assert!(rig.settle_long().edited, "{is_announced} {is_left}");
        if is_left {
            // Then it is only in the list of snapshots.
            rig.xl().choose_snapshot(1);
            rig.xl().announce(42);
            rig.xl().announce(46);
            rig.settle_long();
        }
        let sound = rig.xl().buffer.clone();
        let wanted = with_a_block(&crate::own(&rig));
        let answer = build(&mut rig, &wanted);
        assert!(
            matches!(&answer, Answer::Wait { words } if words.contains("not saved")),
            "{is_announced} {is_left}: {answer:?}"
        );
        assert_eq!(rig.xl().buffer, sound);
    }
}

#[test]
fn what_played_is_back_after_a_cable_was_pulled_while_building() {
    for is_saved in [false, true] {
        let mut rig = rig(&format!("offline-build-unplugged-{is_saved}"));
        rig.xl().choose_snapshot(1);
        rig.xl().announce(42);
        rig.settle_long();
        let own = own(&rig);
        let before = rig.xl().stored.clone();
        let wanted = with_a_block(&own);
        // Not right while the block is put there, but once the app has seen that it is.
        rig.xl().while_placing = Some(Box::new(|xl| {
            xl.before = Some((op::PRESET_INFO, 1, Box::new(|xl| xl.unplugged = true)));
        }));
        let answer = build(&mut rig, &wanted);
        assert!(
            matches!(&answer, Answer::Wait { words } if words.contains("was lost")),
            "{answer:?}"
        );
        assert_eq!(rig.xl().stored, before);
        let blank = rig.xl().playing;
        assert_ne!(blank, PRESETS - 1);
        if is_saved {
            let bytes = rig.xl().buffer.clone();
            rig.xl().stored[blank] = ("Mine now".into(), Some(bytes));
        }
        rig.xl().unplugged = false;
        let state = rig.until("connected again", |s| s.problem.is_none());
        assert!(state.unsaved.is_none(), "nothing half built is offered");
        if is_saved {
            assert_eq!(state.preset, blank);
            continue;
        }
        assert_eq!((state.preset, state.snapshot), (PRESETS - 1, 1));
        is_done_building(&mut rig, &wanted);
    }
}

/// An edit that adds a block to the second preset.
fn with_a_block(own: &Json) -> Json {
    edit(own, 1, |stored| {
        add(stored, new_block("Minotaur", 90, 0, 7));
    })
}

/// Somebody builds a sound of their own in this slot, by hand and without saving it. Gives that sound.
fn builds_by_hand(rig: &Rig, slot: usize) -> Vec<u8> {
    let mut xl = rig.xl();
    xl.load(slot);
    xl.buffer = xl.stored[0].1.clone().unwrap();
    xl.turn(1, false, 0, Value::F32(0.125));
    xl.buffer.clone()
}

#[test]
fn a_sound_built_by_hand_while_the_cable_was_out_stays() {
    let mut rig = rig("offline-build-by-hand");
    let own = own(&rig);
    rig.xl().while_placing = Some(Box::new(|xl| xl.unplugged = true));
    let answer = build(&mut rig, &with_a_block(&own));
    assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
    let blank = rig.xl().playing;
    let sound = builds_by_hand(&rig, blank);
    rig.xl().unplugged = false;
    rig.until("connected again", |s| s.problem.is_none());
    let state = rig.settle();
    assert_eq!(rig.xl().buffer, sound);
    assert!(state.preset == blank && state.edited, "{state:?}");
}

#[test]
fn what_somebody_does_to_a_half_built_sound_while_the_cable_is_out_stays() {
    let acts: [fn(&mut Xl); 4] = [
        |_| {},
        |xl| xl.turn(8, false, 0, Value::F32(0.125)),
        |xl| xl.switch(8, false),
        |xl| xl.choose_snapshot(1),
    ];
    for (count, act) in acts.into_iter().enumerate() {
        let mut rig = rig(&format!("offline-build-half-{count}"));
        let own = own(&rig);
        rig.xl().while_placing = Some(Box::new(|xl| xl.unplugged = true));
        let answer = build(&mut rig, &with_a_block(&own));
        assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
        act(&mut rig.xl());
        let blank = rig.xl().playing;
        let sound = rig.xl().buffer.clone();
        rig.xl().unplugged = false;
        rig.until("connected again", |s| s.problem.is_none());
        let state = rig.settle();
        assert_eq!(rig.xl().buffer, sound, "{count}");
        assert!(state.preset == blank && state.edited, "{count}: {state:?}");
        // It can be sent once another one is loaded.
        rig.pedal.select_preset(PRESETS - 1).unwrap();
        rig.settle();
        is_done_building(&mut rig, &with_a_block(&own));
    }
}

#[test]
fn a_knob_turned_in_another_preset_while_a_snapshot_is_awaited_stays() {
    for others in [0, 5, 15] {
        let mut rig = rig(&format!("offline-build-awaits-{others}"));
        let own = own(&rig);
        let wanted = edit(&own, 5, |stored| {
            stored["name"] = json!("New");
            add(stored, new_block("Minotaur", 1, 0, 0));
            stored["snapshots"][2]["enabled"][0] = json!(false);
        });
        // The snapshot is never chosen, as somebody loads another preset right then. A moment later, they turn a knob.
        rig.xl().before = Some((
            op::SELECT_SNAPSHOT,
            0,
            Box::new(move |xl| {
                xl.load(0);
                xl.ignore.insert(op::SELECT_SNAPSHOT);
                let turn = |xl: &mut Xl| xl.turn(1, false, 0, Value::F32(0.125));
                xl.before = Some((op::READ_PRESET, others, Box::new(turn)));
            }),
        ));
        let answer = build(&mut rig, &wanted);
        assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
        assert!(rig.xl().before.is_none());
        let stored = Preset::parse(rig.xl().stored[0].1.as_ref().unwrap()).unwrap();
        let now = Preset::parse(&rig.xl().buffer).unwrap();
        assert_ne!(now.slots[1].values, stored.slots[1].values, "{others}");
        rig.xl().ignore.clear();
        let state = rig.settle();
        assert!(state.preset == 0 && state.edited, "{others}: {state:?}");
    }
}

#[test]
fn a_pedal_that_is_busy_for_a_moment_still_gets_it() {
    let mut rig = rig("offline-build-busy");
    let own = own(&rig);
    // Each is another edit, as one that was sent already is not built again.
    let mut count = 0;
    let mut next = || {
        count += 1;
        let mut wanted = with_a_block(&own);
        wanted["id"] = json!(format!("edit {count}"));
        wanted
    };
    for request in [op::READ_PRESET, op::SELECT_PRESET] {
        for others in 0..2 {
            rig.xl().before = Some((
                op::SELECT_PRESET,
                others,
                Box::new(move |xl| {
                    xl.busy.insert(request, 3);
                }),
            ));
            is_done_building(&mut rig, &next());
            assert!(rig.xl().before.is_none());
            assert_eq!(rig.xl().playing, PRESETS - 1);
            rig.xl().stored[1] = ("Bypassed".into(), Some(fixture("bypassed")));
            rig.settle();
        }
    }
    // The same if it gives something once that cannot be read.
    rig.xl().while_placing = Some(Box::new(|xl| xl.garbled = 1));
    is_done_building(&mut rig, &next());
    assert_eq!(rig.xl().playing, PRESETS - 1);
}

#[test]
fn a_pedal_that_cannot_be_read_for_long_goes_back_to_what_played() {
    let mut rig = rig("offline-build-unread");
    let own = own(&rig);
    rig.xl().while_placing = Some(Box::new(|xl| xl.garbled = 24));
    let before = rig.xl().stored.clone();
    let answer = build(&mut rig, &with_a_block(&own));
    assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
    assert_eq!(rig.xl().playing, PRESETS - 1);
    assert_eq!(rig.xl().stored, before);
    let state = rig.settle();
    assert!(state.preset == PRESETS - 1 && !state.edited, "{state:?}");
}

#[test]
fn going_back_is_not_done_again_much_later() {
    let mut rig = rig("offline-build-much-later");
    let own = own(&rig);
    // What played is loaded again, but for a while it cannot be read.
    rig.xl().before = Some((
        op::SELECT_PRESET,
        1,
        Box::new(|xl| {
            xl.busy.insert(op::READ_PRESET, 24);
        }),
    ));
    let answer = build(&mut rig, &with_a_block(&own));
    assert!(matches!(answer, Answer::Wait { .. }), "{answer:?}");
    rig.xl().busy.clear();
    let state = rig.settle();
    assert!(state.preset == PRESETS - 1 && !state.edited, "{state:?}");
    let blank = rig.xl().stored.iter().position(|(_, b)| b.is_none());
    let sound = builds_by_hand(&rig, blank.unwrap());
    rig.xl().announce(4);
    rig.settle();
    rig.xl().unplugged = true;
    rig.until("lost", |s| s.problem.is_some());
    rig.xl().unplugged = false;
    rig.until("connected again", |s| s.problem.is_none());
    assert_eq!(rig.xl().buffer, sound);
}

/// Somebody loads the first preset right before the app asks for this, so many times after the first. It has to play as
/// it is stored afterwards.
fn loads_while_building(request: i64, others: usize) {
    let mut rig = rig(&format!("offline-build-loads-{request}-{others}"));
    let own = own(&rig);
    let before = rig.xl().stored.clone();
    rig.xl().before = Some((request, others, Box::new(|xl| xl.load(0))));
    let answer = build(&mut rig, &with_a_block(&own));
    let has_happened = rig.xl().before.is_none();
    rig.xl().before = None;
    if !has_happened || matches!(answer, Answer::Done { .. }) {
        return;
    }
    let at = format!("{request} {others}");
    assert!(matches!(answer, Answer::Wait { .. }), "{at}: {answer:?}");
    assert_eq!(rig.xl().stored, before);
    let state = rig.settle_long();
    assert_eq!(rig.xl().playing, state.preset);
    let is_as_stored = rig.xl().buffer == before[state.preset].1.clone().unwrap();
    assert!(is_as_stored, "{at}: {state:?}");
}

#[test]
fn a_preset_that_somebody_loads_meanwhile_stays_as_it_is() {
    let reads = (0..16).map(|others| (op::READ_PRESET, others));
    let looks = (0..16).map(|others| (op::PRESET_INFO, others));
    let moments: Vec<_> = reads.chain(looks).collect();
    // Most of the time goes into waiting.
    std::thread::scope(|scope| {
        for some in moments.chunks(4) {
            scope.spawn(move || {
                for (request, others) in some {
                    loads_while_building(*request, *others);
                }
            });
        }
    });
}

#[test]
fn what_somebody_does_on_the_pedal_meanwhile_is_not_final() {
    let mut rig = rig("offline-build-disturbed");
    let own = own(&rig);
    let acts: [fn(&mut Xl); 2] = [|xl| xl.choose_snapshot(1), |xl| xl.load(xl.playing)];
    for act in acts {
        rig.xl().while_placing = Some(Box::new(act));
        let answer = build(&mut rig, &with_a_block(&own));
        assert!(
            matches!(&answer, Answer::Wait { words } if words.contains("Something else happened")),
            "{answer:?}"
        );
        assert_eq!(rig.xl().playing, PRESETS - 1);
    }
    is_done_building(&mut rig, &with_a_block(&own));
}

#[test]
fn a_footswitch_that_the_pedal_does_not_give_is_not_called_done() {
    let mut rig = rig("offline-build-no-switch");
    let own = own(&rig);
    let wanted = edit(&own, 1, |stored| {
        add(stored, new_block("Minotaur", 90, 0, 7));
        let switch = json!({"block": 90, "param": null, "controller": {"kind": "footswitch", "number": 8},
            "travel": null});
        stored["assignments"].as_array_mut().unwrap().push(switch);
    });
    let before = rig.xl().stored.clone();
    rig.xl().gives_nothing = true;
    let answer = build(&mut rig, &wanted);
    assert!(matches!(answer, Answer::Refused { .. }), "{answer:?}");
    assert_eq!(rig.xl().stored, before);
}

/// It is done in the end.
fn is_done_building(rig: &mut Rig, edit: &Json) {
    let answer = build(rig, edit);
    assert!(matches!(answer, Answer::Done { .. }), "{answer:?}");
}
