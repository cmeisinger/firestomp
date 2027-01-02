//! A pretend HX Stomp XL at the other end of the USB cable. It speaks the
//! pedal's own messages and keeps its presets as the pedal does, so everything
//! from the app down to the cable runs as it would with a real one.
//!
//! Its habits are those of a real XL: a block has to be highlighted before it
//! can be changed, and a request it cannot use may be answered with a yes. Being
//! sent more than it said it has room for locks up a real one. This one panics.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use firewalker::backup::Library;
use firewalker::calm::{Calm, Kept};
use firewalker::device::{Device, Param, State};
use firewalker::models::Models;
use firewalker::pedal::{Pedal, Reached, within_limits};
use firewalker::sim::given;
use hx_proto::frame::{ChannelHeader, MSG_ACK, MSG_DATA, MSG_HELLO, MSG_KEEPALIVE};
use hx_proto::msgpack::{Encoder, Key, Value};
use hx_proto::rpc::{Message, StreamReader, key, op};
use hx_proto::{ChannelId, Frame, HX_STOMP_XL, Preset, msgmap};
use hx_usb::replay::{self, RecordingWire};
use hx_usb::{Error, Result, Session, Wire};

pub const PRESETS: usize = 128;
/// Its name, serial number (made up) and firmware version.
const INTRODUCTION: &[u8] =
    b"\0\0\x02\0\x18\0\0\0\x05P33Main\0\0\0\0\x39\x30\0\0\0\0\x80\x03\x11\x66\x39\x10";
/// How much it can be sent before it has said it took it.
const ROOM: u32 = 512;

pub fn fixture(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::read(folder.join(format!("{name}.hxpreset"))).unwrap()
}

pub fn models() -> Arc<Models> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
    Arc::new(Models::load(&folder).unwrap())
}

/// An impulse response, at the length the pedal keeps them.
pub fn sound(level: f32) -> Vec<f32> {
    let mut samples = vec![0.0; 2048];
    samples[..3].copy_from_slice(&[level, -level, level / 3.0]);
    samples
}

/// Whether an entry in a controller's list is about this control.
fn is_control(entry: &Value, slot: i64, half: i64, index: i64) -> bool {
    let what = entry.get(1).unwrap();
    let of = |key| what.get(6).and_then(|control| control.get(key)?.as_i64());
    let block = what.get(5).and_then(Value::as_i64);
    (block, of(28), of(29)) == (Some(slot), Some(half), Some(index))
}

/// What is in a favorite block, as HX Edit sends it.
pub fn block(model: i64) -> Value {
    msgmap! { 19 => Value::Int(6), 20 => msgmap! { 9 => Value::Int(17), 25 => Value::Int(model) } }
}

/// Something that is done to the pedal, by somebody or something else than the app.
pub type Act = Box<dyn FnOnce(&mut Xl) + Send>;

pub struct Xl {
    /// How often it was greeted, on any channel.
    pub greeted: usize,
    /// Name and document of each slot. An empty one has no document.
    pub stored: Vec<(String, Option<Vec<u8>>)>,
    /// Global settings, by number.
    pub settings: BTreeMap<i64, Value>,
    pub responses: BTreeMap<i64, (String, Vec<f32>)>,
    /// Favorite blocks: their names, and what is in them.
    pub favorites: Vec<(String, Value)>,
    pub playing: usize,
    /// What is playing, with any edits.
    pub buffer: Vec<u8>,
    /// Everything it was asked: what, and with which details.
    pub requests: Vec<(i64, Value)>,
    /// Requests to refuse, and the error to give.
    pub refuse: HashMap<i64, i64>,
    /// Requests to say yes to and then forget.
    pub ignore: HashSet<i64>,
    pub unplugged: bool,
    /// What it says first, as in recordings of HX Edit connecting to an HX Stomp.
    pub introduction: Vec<u8>,
    /// Store what it is sent, but not under the name given.
    pub forget_names: bool,
    /// Keep an impulse response other than as it was sent.
    pub spoil_sounds: bool,
    /// Loading a preset turns one of its knobs.
    pub loads_otherwise: bool,
    /// A snapshot only counts as played once something was switched in it.
    pub wants_a_change: bool,
    /// Loading a preset rewrites something in the snapshots that do not play, as it does with those of older firmware.
    pub rewrites: bool,
    /// What happens once while a slot is written, and what that is called.
    pub meanwhile: Option<(&'static str, Act)>,
    /// What happens once while a block is put in its place.
    pub while_placing: Option<Act>,
    /// What happens once right before it answers a request, after so many others like it.
    pub before: Option<(i64, usize, Act)>,
    /// How often it still answers no to a request, as it does while busy.
    pub busy: HashMap<i64, usize>,
    /// How often it still gives something that is not a preset.
    pub garbled: usize,
    /// A new block gets no footswitch and no pedal.
    pub gives_nothing: bool,
    /// How many amps with a cab it has processing power for.
    pub strength: usize,
    /// Another program has it.
    pub taken: bool,
    /// How long a channel may go without a word before it stops answering there,
    /// until somebody connects again. A real one does this after some seconds.
    pub patience: Option<Duration>,
    /// How long it takes over each request.
    pub pace: Duration,
    /// When each channel last had a word.
    heard: HashMap<u16, Instant>,
    models: Arc<Models>,
    highlighted: Option<usize>,
    outbox: VecDeque<Vec<u8>>,
    inbox: HashMap<u16, StreamReader>,
    /// For each channel, how much it was sent, and how much of that it took.
    taken_in: HashMap<u16, (u32, u32)>,
    seq: u16,
}

impl Xl {
    fn new(models: Arc<Models>) -> Self {
        let mut stored = vec![("New Preset".to_string(), None); PRESETS];
        stored[0] = ("Full Rig".into(), Some(fixture("full-rig")));
        stored[1] = ("Bypassed".into(), Some(fixture("bypassed")));
        Self {
            buffer: fixture("full-rig"),
            greeted: 0,
            stored,
            // Its volume knob is number 157, and 64 is one it has no use for.
            settings: BTreeMap::from([
                (12, Value::Int(3)),
                (28, Value::Int(0)),
                // A number that is easily read back with another last digit.
                (35, Value::F32(-0.100_000_024)),
                (64, Value::Nil),
                (157, Value::F32(0.49)),
                (203, Value::Bool(true)),
            ]),
            responses: BTreeMap::from([
                (1, ("Room".into(), sound(0.5))),
                (3, ("Best/IR".into(), sound(-0.25))),
            ]),
            favorites: vec![("Clean".into(), block(1)), ("Loud".into(), block(2))],
            playing: 0,
            requests: vec![],
            refuse: HashMap::new(),
            ignore: HashSet::new(),
            unplugged: false,
            introduction: INTRODUCTION.to_vec(),
            forget_names: false,
            spoil_sounds: false,
            loads_otherwise: false,
            wants_a_change: false,
            rewrites: false,
            meanwhile: None,
            while_placing: None,
            before: None,
            busy: HashMap::new(),
            garbled: 0,
            gives_nothing: false,
            strength: usize::MAX,
            taken: false,
            patience: None,
            pace: Duration::ZERO,
            heard: HashMap::new(),
            models,
            highlighted: None,
            outbox: VecDeque::new(),
            inbox: HashMap::new(),
            taken_in: HashMap::new(),
            seq: 0,
        }
    }

    pub fn asked(&self, opcode: i64) -> usize {
        self.requests.iter().filter(|(o, _)| *o == opcode).count()
    }

    pub fn sound(&self) -> Preset {
        Preset::parse(&self.buffer).unwrap()
    }

    /// Say something unasked, as when somebody uses the pedal itself.
    pub fn announce(&mut self, event: i64) {
        let args = msgmap! { 82 => Value::Int(0), key::EVENT_ARGS => Value::Nil };
        self.reply(
            ChannelId::EVENTS.device,
            &Message::Notification { event, args },
        );
    }

    /// Say only that it is still there, as a real one does several times a second.
    pub fn say_nothing_new(&mut self) {
        self.post(ChannelId::CONTROL.device, MSG_ACK, &[]);
    }

    /// How much it said that nobody has read yet.
    pub fn unread(&self) -> usize {
        self.outbox.len()
    }

    /// Announce something that makes no sense, as a real one was seen to.
    pub fn mumble(&mut self) {
        let nothing = [0; 8];
        self.post(ChannelId::EVENTS.device, MSG_DATA, &nothing);
    }

    /// What a real one announces while its tuner is open: the last value is missing.
    pub fn tuner(&mut self) {
        let news = Self::about_the_tuner();
        self.post(ChannelId::EVENTS.device, MSG_DATA, &news);
    }

    /// Announce something, and the tuner's message right behind it, in the same transfer.
    pub fn announce_with_tuner(&mut self, event: i64) {
        let args = msgmap! { 82 => Value::Int(0), key::EVENT_ARGS => Value::Nil };
        let body = Encoder::encode(&Message::Notification { event, args }.to_value());
        let mut news = vec![0; 4];
        news.extend((body.len() as u32).to_le_bytes());
        news.extend(body);
        news.extend(Self::about_the_tuner());
        self.post(ChannelId::EVENTS.device, MSG_DATA, &news);
    }

    fn about_the_tuner() -> Vec<u8> {
        let body = [
            0x82, 0x69, 0x16, 0x6a, 0x84, 0x52, 0x00, 0x44, 0x0b, 0x79, 0x1d, 0x6a,
        ];
        [&[0, 0, 4, 0, body.len() as u8, 0, 0, 0][..], &body].concat()
    }

    /// Load a slot, as its own footswitches do.
    pub fn load(&mut self, index: usize) {
        self.playing = index;
        self.highlighted = None;
        if let Some(stored) = self.stored[index].1.clone() {
            self.buffer = stored;
        } else {
            self.buffer = fixture("empty");
            self.lists_of_an_xl();
        }
        self.rewrite();
    }

    /// What it does to the other snapshots of a preset of older firmware that plays for the first time.
    fn rewrite(&mut self) {
        if self.rewrites {
            self.edit(|tone| {
                let playing = tone.at_mut(&[10, 6]).unwrap().as_i64();
                let Some(Value::Array(snapshots)) = tone.at_mut(&[10, 10]) else {
                    panic!("a preset has snapshots")
                };
                for (index, snapshot) in snapshots.iter_mut().enumerate() {
                    if Some(index as i64) != playing {
                        *snapshot.at_mut(&[12]).expect("it has a color") = Value::Int(7);
                    }
                }
            });
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut Value)) {
        let mut preset = self.sound();
        change(&mut preset.tone);
        self.buffer = preset.encode();
    }

    fn edit_slot(&mut self, slot: usize, change: impl FnOnce(&mut Value)) {
        self.edit(|tone| {
            let Some(Value::Array(slots)) = tone.at_mut(&[0, 22]) else {
                panic!("a preset has slots")
            };
            change(&mut slots[slot]);
        });
    }

    pub fn turn(&mut self, slot: usize, second: bool, knob: usize, value: Value) {
        let values = if second { 12 } else { 11 };
        self.edit_slot(slot, |slot| {
            let Some(Value::Array(values)) = slot.at_mut(&[20, values, 4]) else {
                panic!("a block has values")
            };
            values[knob] = value;
        });
    }

    pub fn switch(&mut self, slot: usize, on: bool) {
        self.edit_slot(slot, |slot| {
            *slot.at_mut(&[20, 10]).unwrap() = Value::Bool(on);
        });
    }

    /// Play another snapshot. The one before keeps which blocks were on and the knobs that snapshots move,
    /// and this one brings back its own. If it never played, it takes over all that plays, as a real one was
    /// seen to.
    pub fn choose_snapshot(&mut self, index: i64) {
        let moved = self.knobs_by_snapshot();
        let wants_a_change = self.wants_a_change;
        self.edit(|tone| {
            let before = tone.at_mut(&[10, 6]).unwrap().as_i64().unwrap();
            *tone.at_mut(&[10, 6]).unwrap() = Value::Int(index);
            let Some(Value::Array(slots)) = tone.at_mut(&[0, 22]) else {
                panic!("a preset has slots")
            };
            let mut slots = std::mem::take(slots);
            let Some(Value::Array(snapshots)) = tone.at_mut(&[10, 10]) else {
                panic!("a preset has snapshots")
            };
            let has_played = snapshots[usize::try_from(index).unwrap()]
                .at_mut(&[0])
                .unwrap();
            let is_first = *has_played == Value::Bool(false);
            if !wants_a_change {
                *has_played = Value::Bool(true);
            }
            let mut keep = |snapshot: i64, bring_back: bool| {
                let snapshot = &mut snapshots[usize::try_from(snapshot).unwrap()];
                // Where a real one keeps the knobs is not known, only that it does. Here it is in a list
                // of which nobody knows what it is for.
                for (place, slot, path) in &moved {
                    let kept = snapshot.at_mut(&[2]).and_then(|all| match all {
                        Value::Array(all) => match all.get_mut(*place)? {
                            Value::Array(entry) => entry.get_mut(2),
                            _ => None,
                        },
                        _ => None,
                    });
                    let Some(kept) = kept else { continue };
                    let Some(Value::Array(values)) = slots[*slot].at_mut(&[20, path.0, 4]) else {
                        continue;
                    };
                    match (bring_back, &*kept) {
                        (false, _) => *kept = values[path.1].clone(),
                        (true, Value::Nil) => {}
                        (true, value) => values[path.1] = value.clone(),
                    }
                }
                let Some(Value::Array(states)) = snapshot.at_mut(&[3]) else {
                    return;
                };
                for (state, slot) in states.iter_mut().zip(&mut slots) {
                    if let (Value::Array(state), Some(on)) = (state, slot.at_mut(&[20, 10])) {
                        if bring_back {
                            *on = state[1].clone();
                        } else {
                            state[1] = on.clone();
                        }
                    }
                }
            };
            keep(before, false);
            keep(index, !is_first);
            *tone.at_mut(&[0, 22]).unwrap() = Value::Array(slots);
        });
    }

    /// The knobs that snapshots move: the place of each in that list, its slot, and where that has it.
    fn knobs_by_snapshot(&self) -> Vec<(usize, usize, (i64, usize))> {
        let sound = self.sound();
        let Some(Value::Array(lists)) = sound.tone.get(4) else {
            return vec![];
        };
        let Some(Value::Array(entries)) = lists.last() else {
            return vec![];
        };
        let found = entries.iter().filter_map(|entry| {
            let what = entry.get(1)?;
            let number = |value: Option<&Value>| usize::try_from(value?.as_i64()?).ok();
            let control = what.get(6)?;
            let half = if number(control.get(28)) == Some(1) {
                12
            } else {
                11
            };
            let knob = (half, number(control.get(29))?);
            Some((number(entry.get(0))?, number(what.get(5))?, knob))
        });
        found.collect()
    }

    /// Have as many snapshots and lists of what is assigned as an XL. The samples are an HX Stomp's.
    pub fn like_an_xl(&mut self) {
        self.lists_of_an_xl();
        self.stored[self.playing].1 = Some(self.buffer.clone());
    }

    fn lists_of_an_xl(&mut self) {
        self.edit(|tone| {
            *tone.at_mut(&[4]).unwrap() = Value::Array(vec![Value::Nil; 13]);
            *tone.at_mut(&[3, 8]).unwrap() = Value::Array(vec![Value::Nil; 8]);
            let Some(Value::Array(snapshots)) = tone.at_mut(&[10, 10]) else {
                panic!("a preset has snapshots")
            };
            if snapshots.len() == 3 {
                let mut fourth = snapshots[2].clone();
                *fourth.at_mut(&[4]).unwrap() = Value::Str("SNAPSHOT 4".into());
                snapshots.push(fourth);
            }
        });
    }

    /// How many lists of what is assigned there are.
    fn lists(&self) -> usize {
        match self.sound().tone.get(4) {
            Some(Value::Array(lists)) => lists.len(),
            _ => 0,
        }
    }

    /// Change one of the lists of what is assigned. An empty one is nothing.
    fn edit_list(&mut self, path: &[i64], place: usize, change: impl FnOnce(&mut Vec<Value>)) {
        self.edit(|tone| {
            let Some(Value::Array(lists)) = tone.at_mut(path) else {
                panic!("a preset has these lists")
            };
            let mut entries = match std::mem::replace(&mut lists[place], Value::Nil) {
                Value::Array(entries) => entries,
                _ => vec![],
            };
            change(&mut entries);
            if !entries.is_empty() {
                lists[place] = Value::Array(entries);
            }
        });
    }

    /// Have a footswitch, counted from 0, do something with a slot.
    pub fn put_on_switch(&mut self, switch: usize, kind: i64, slot: i64) {
        self.edit_list(&[3, 8], switch, |entries| {
            entries.push(msgmap! {
                10 => Value::Int(0),
                11 => msgmap! {
                    0 => Value::Int(kind), 5 => Value::Str("Its name\0".into()), 8 => Value::Int(slot),
                },
                12 => Value::Bool(false),
                13 => Value::Bool(false),
                14 => Value::Str("\0".into()),
                15 => Value::Bool(false),
                16 => Value::Int(0),
            });
        });
    }

    /// The control that a request is about: its slot, half and number, and how far it goes.
    fn control_in(&self, args: &Value) -> (i64, i64, i64, Param) {
        let number = |k| args.get(k).and_then(Value::as_i64).unwrap();
        let (slot, half, index) = (
            number(key::BLOCK),
            number(key::PATH),
            number(key::PARAM_INDEX),
        );
        let slots = self.sound().slots;
        let place = &slots[slot as usize];
        let model = if half == 1 { place.paired } else { place.model };
        let params = self.models.new_block(model.unwrap()).params;
        let param = params.into_iter().find(|p| i64::from(p.id) == index);
        (slot, half, index, param.unwrap())
    }

    /// Change what an assigned control has, wherever it is listed.
    fn edit_assigned(&mut self, args: &Value, change: impl Fn(&mut Value)) {
        let (slot, half, index, _) = self.control_in(args);
        for place in 0..self.lists() {
            self.edit_list(&[4], place, |entries| {
                for entry in entries
                    .iter_mut()
                    .filter(|e| is_control(e, slot, half, index))
                {
                    change(entry.at_mut(&[1]).unwrap());
                }
            });
        }
    }

    /// Have the controller of this number move a control, or none.
    fn assign_control(&mut self, args: &Value) {
        let (slot, half, index, param) = self.control_in(args);
        let mut ends = (Value::F32(param.min), Value::F32(param.max));
        for place in 0..self.lists() {
            let mut was_here = false;
            self.edit_list(&[4], place, |entries| {
                for entry in entries.extract_if(.., |e| is_control(e, slot, half, index)) {
                    was_here = true;
                    // Whatever moves it next moves it as far as this did.
                    let what = entry.get(1).unwrap();
                    ends = (what.get(2).unwrap().clone(), what.get(3).unwrap().clone());
                }
            });
            if was_here && self.is_switch(place as i64) {
                self.take_off_switch(place - 3, 2, slot);
            }
        }
        let place = args.get(key::ASSIGN_FLAGS).and_then(Value::as_i64).unwrap();
        if place > 0 {
            self.move_by(place, (slot, half, index), ends);
        }
    }

    /// Whether the list of this number is a footswitch's.
    fn is_switch(&self, place: i64) -> bool {
        (3..self.lists() as i64 - 2).contains(&place)
    }

    /// Have the snapshots move a knob of a block's first half.
    #[allow(dead_code, reason = "most tests do it with a request")]
    pub fn let_snapshots_move(&mut self, slot: i64, knob: i64) {
        let place = self.lists() as i64 - 1;
        self.move_by(place, (slot, 0, knob), (Value::F32(0.0), Value::F32(1.0)));
    }

    /// Have the controller of this number move a control between two ends.
    fn move_by(&mut self, place: i64, (slot, half, index): (i64, i64, i64), ends: (Value, Value)) {
        let mut number = 0;
        self.edit_list(&[4], place as usize, |entries| {
            let is_free = |n: &i64| {
                !entries
                    .iter()
                    .any(|e| e.get(0).unwrap().as_i64() == Some(*n))
            };
            number = (0..=entries.len() as i64).find(is_free).unwrap();
            entries.push(msgmap! {
                0 => Value::Int(number),
                1 => msgmap! {
                    0 => Value::Int(place),
                    1 => Value::Int(4),
                    2 => ends.0,
                    3 => ends.1,
                    5 => Value::Int(slot),
                    6 => msgmap! {
                        28 => Value::Int(half), 29 => Value::Int(index), 41 => Value::Bool(false),
                    },
                },
            });
        });
        if place == self.lists() as i64 - 1 {
            // Whatever had this place in the list before is not what the snapshots bring back.
            self.edit(|tone| {
                let snapshots = tone.at_mut(&[10, 10]);
                let Some(Value::Array(snapshots)) = snapshots else {
                    panic!("a preset has snapshots")
                };
                for snapshot in snapshots {
                    if let Some(Value::Array(all)) = snapshot.at_mut(&[2])
                        && let Some(Value::Array(kept)) = all.get_mut(number as usize)
                    {
                        kept[2] = Value::Nil;
                    }
                }
            });
        }
        // A footswitch lists it too.
        if self.is_switch(place) {
            self.put_on_switch(place as usize - 3, 2, slot);
        }
    }

    /// Have a footswitch, counted from 0, no longer do one thing of this kind with a slot. With nothing left it is
    /// not in use.
    fn take_off_switch(&mut self, switch: usize, kind: i64, slot: i64) {
        self.edit_list(&[3, 8], switch, |entries| {
            let of = |e: &Value, key| e.get(11).and_then(|d| d.get(key)?.as_i64());
            let is_it = |e: &Value| (of(e, 0), of(e, 8)) == (Some(kind), Some(slot));
            if let Some(place) = entries.iter().position(is_it) {
                entries.remove(place);
            }
        });
    }

    /// Nothing switches a slot or moves what is in it any more.
    fn forget_slot(&mut self, slot: i64) {
        for place in 0..self.lists() {
            self.edit_list(&[4], place, |entries| {
                let of = |e: &Value| e.get(1).and_then(|what| what.get(5)?.as_i64());
                entries.retain(|e| of(e) != Some(slot));
            });
        }
        for switch in 0..self.lists().saturating_sub(5) {
            self.edit_list(&[3, 8], switch, |entries| {
                let of = |e: &Value| e.get(11).and_then(|does| does.get(8)?.as_i64());
                entries.retain(|e| of(e) != Some(slot));
            });
        }
    }

    /// Put a model in a slot, as somebody who asks for one does. A new block may come with something that
    /// switches or moves it. One that was changed for another is on, and snapshots no longer move its knobs.
    /// What else moved them was not looked at on a real one, so that stays, and it is given nothing.
    fn choose_model(&mut self, slot: usize, model: i64, cab: i64) {
        let is_new = self.sound().slots[slot].model.is_none();
        self.place(slot, model, cab);
        let place = slot as i64;
        if !is_new {
            let snapshots = self.lists() - 1;
            self.edit_list(&[4], snapshots, |entries| {
                let of = |e: &Value| e.get(1).and_then(|what| what.get(5)?.as_i64());
                entries.retain(|e| of(e) != Some(place));
            });
            return;
        }
        if self.gives_nothing || self.lists() < 13 {
            return; // an HX Stomp's, which has no footswitch 8
        }
        let block = self.models.new_block(u32::try_from(model).unwrap());
        let Some(given) = block.model.as_deref().and_then(given) else {
            return;
        };
        self.switch(slot, given.is_on);
        self.put_on_switch(7, 1, place);
        if let Some((pedal, name)) = given.pedal {
            let control = block.params.iter().find(|p| p.name == name).unwrap();
            let ends = (Value::F32(control.min), Value::F32(control.max));
            self.move_by(pedal.into(), (place, 0, control.id.into()), ends);
        }
    }

    /// Have a MIDI control switch a slot. 0 is for none.
    fn assign_midi(&mut self, slot: i64, cc: i64) {
        self.edit_list(&[4], 11, |entries| {
            let is_it = |e: &Value| {
                let what = e.get(1).unwrap();
                what.get(9).is_some() && what.get(5).and_then(Value::as_i64) == Some(slot)
            };
            entries.retain(|e| !is_it(e));
            if cc > 0 {
                entries.push(msgmap! {
                    0 => Value::Int(0),
                    1 => msgmap! {
                        0 => Value::Int(11),
                        1 => Value::Int(cc),
                        2 => Value::Nil,
                        3 => Value::Nil,
                        5 => Value::Int(slot),
                        9 => Value::Int(5),
                        10 => Value::Int(300),
                    },
                });
            }
        });
    }

    /// Change how a footswitch behaves. That is kept with each thing it does.
    fn edit_switch(&mut self, switch: usize, changes: &[(i64, Value)]) {
        self.edit_list(&[3, 8], switch, |entries| {
            for entry in entries {
                for (key, value) in changes {
                    *entry.at_mut(&[*key]).unwrap() = value.clone();
                }
            }
        });
    }

    pub fn place(&mut self, slot: usize, model: i64, cab: i64) {
        let values = |number: i64| {
            let block = u32::try_from(number).map(|n| self.models.new_block(n));
            let params = block.map(|b| b.params).unwrap_or_default();
            let count = Value::Int(params.len() as i64);
            let list = params.iter().map(|p| Value::F32(p.value)).collect();
            msgmap! { 2 => count.clone(), 3 => count, 4 => Value::Array(list) }
        };
        let body = msgmap! {
            24 => msgmap! {
                23 => Value::Bool(cab >= 0),
                25 => Value::Int(model),
                26 => Value::Int(cab),
            },
            9 => Value::Int(17),
            10 => Value::Bool(true),
            11 => values(model),
            12 => values(cab),
        };
        self.edit_slot(slot, |slot| {
            *slot = msgmap! { 19 => Value::Int(6), 20 => body }
        });
    }

    /// Whether it has no processing power left for what is to go there.
    fn is_too_much(&mut self, slot: usize, args: &Value) -> bool {
        let wanted = args.get(key::MODEL_REF);
        let cab = wanted.and_then(|w| w.get(key::PAIRED_MODEL)?.as_i64());
        let others = self.sound().slots.into_iter().enumerate();
        let amps = others.filter(|(place, s)| *place != slot && s.paired.is_some());
        cab.is_some_and(|cab| cab >= 0) && amps.count() >= self.strength
    }

    /// The status and result a real one would answer with.
    fn answer(&mut self, opcode: i64, args: &Value) -> (i64, Value) {
        if let Some((of, others, act)) = self.before.take() {
            match (of == opcode, others) {
                (true, 0) => act(self),
                (is_it, _) => self.before = Some((of, others - usize::from(is_it), act)),
            }
        }
        if let Some(times) = self.busy.get_mut(&opcode).filter(|times| **times > 0) {
            *times -= 1;
            return (255, msgmap! { key::ERROR_CODE => Value::Int(-1) });
        }
        if opcode == op::READ_PRESET && self.garbled > 0 {
            self.garbled -= 1;
            return (0, Value::Bin(b"not a preset".to_vec(), 2));
        }
        if let Some(code) = self.refuse.get(&opcode) {
            return (255, msgmap! { key::ERROR_CODE => Value::Int(*code) });
        }
        if self.ignore.contains(&opcode) {
            return (0, Value::Nil);
        }
        let number = |k| args.get(k).and_then(Value::as_i64).unwrap_or(-1);
        let name = || args.get(key::NAME).and_then(Value::as_str).unwrap().into();
        let place = number(key::IR_SLOT);
        let id = number(key::OBJECT_ID);
        let listed = |list: Vec<Value>| {
            if list.is_empty() {
                Value::Nil
            } else {
                Value::Array(list)
            }
        };
        let slot = number(key::BLOCK) as usize;
        let index = number(key::PRESET_INDEX) as usize;
        match opcode {
            op::LIST_PRESETS => {
                let names = self.stored.iter().enumerate().map(|(index, (name, _))| {
                    let details = msgmap! { key::NAME => Value::Str(name.clone()) };
                    Value::Map(vec![(Key::Int(index as i64), details)])
                });
                return (0, Value::Array(names.collect()));
            }
            op::PRESET_INFO => {
                let info = msgmap! {
                    key::SETLIST => Value::Int(0),
                    key::PRESET_INDEX => Value::Int(self.playing as i64),
                    // A test may claim to be somewhere there is no slot.
                    key::NAME => Value::Str(self.stored.get(self.playing).map_or(String::new(), |s| s.0.clone())),
                };
                return (0, info);
            }
            op::READ_PRESET => return (0, Value::Bin(self.buffer.clone(), 2)),
            op::FETCH_PRESET => {
                let stored = self.stored[index].1.clone();
                return (0, stored.map_or(Value::Nil, |bytes| Value::Bin(bytes, 2)));
            }
            op::SELECT_PRESET => {
                self.load(index);
                if self.loads_otherwise {
                    self.turn(1, false, 0, Value::F32(0.75));
                }
                // As a real one does, it speaks of a block before it says that it is done.
                self.announce(49);
                self.announce(4);
            }
            op::SELECT_SNAPSHOT => {
                self.choose_snapshot(number(key::SNAPSHOT));
                self.announce(42);
                self.announce(46);
            }
            op::SET_ENABLED => {
                let on = args.get(key::ENABLED).and_then(Value::as_bool).unwrap();
                self.switch(slot, on);
                self.edit(|tone| {
                    let plays = tone.at_mut(&[10, 6]).unwrap().as_i64().unwrap();
                    let Some(Value::Array(snapshots)) = tone.at_mut(&[10, 10]) else {
                        panic!("a preset has snapshots")
                    };
                    *snapshots[usize::try_from(plays).unwrap()]
                        .at_mut(&[0])
                        .unwrap() = Value::Bool(true);
                });
            }
            op::SET_PARAM => {
                let value = args.get(key::VALUE).unwrap().clone();
                let knob = number(key::PARAM_INDEX) as usize;
                self.turn(slot, number(key::PATH) == 1, knob, value);
            }
            op::SET_OBJECT => {
                let value = match args.get(key::VALUE).unwrap() {
                    Value::UInt(number) => Value::Int(*number as i64),
                    other => other.clone(),
                };
                if id == 16 {
                    self.edit(|tone| *tone.at_mut(&[5, 16]).unwrap() = value);
                } else {
                    let now = self.settings.get_mut(&id).unwrap();
                    let same_kind = std::mem::discriminant(now) == std::mem::discriminant(&value);
                    assert!(same_kind, "a real one refuses this");
                    *now = value;
                }
            }
            op::FETCH_OBJECT => {
                return match self.settings.get(&id) {
                    Some(value) => {
                        let id = Value::Int(id);
                        (
                            0,
                            msgmap! { key::OBJECT_ID => id, key::VALUE => value.clone() },
                        )
                    }
                    None => (255, msgmap! { key::ERROR_CODE => Value::Int(-3) }),
                };
            }
            // HX Edit says these around everything it asks about responses.
            op::BEGIN | op::END | op::LIST_SETLISTS => {}
            op::LIST_IRS => {
                let list = self.responses.iter().map(|(place, (name, _))| {
                    msgmap! { key::IR_SLOT => Value::Int(*place), key::NAME => Value::Str(name.clone()) }
                });
                return (0, listed(list.collect()));
            }
            op::IR_SAMPLES => {
                let (_, samples) = self
                    .responses
                    .get(&place)
                    .expect("an empty one locks it up");
                let bytes = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
                return (0, Value::Bin(bytes, 2));
            }
            op::UPLOAD_IR => {
                let bytes = args.get(key::IR_SAMPLES).and_then(Value::as_raw).unwrap();
                assert!(bytes.len() <= 2048 * 4, "more would lock it up");
                let (words, _) = bytes.as_chunks::<4>();
                let mut samples: Vec<f32> = words.iter().map(|w| f32::from_le_bytes(*w)).collect();
                samples.resize(2048, 0.0);
                if self.spoil_sounds {
                    samples[0] += 1.0;
                }
                self.responses.insert(place, (name(), samples));
            }
            op::RENAME_IR => {
                let found = self.responses.get_mut(&place);
                found.expect("there is one to rename").0 = name();
            }
            op::CLEAR_IR => {
                self.responses.remove(&place);
            }
            op::LIST_FAVOURITES => {
                let list = self.favorites.iter().enumerate().map(|(index, (name, _))| {
                    msgmap! { key::OBJECT_ID => Value::Int(index as i64), key::NAME => Value::Str(name.clone()) }
                });
                return (0, listed(list.collect()));
            }
            op::FETCH_FAVOURITE => {
                // It says a little more than it was told, in another order.
                let (name, Value::Map(block)) = &self.favorites[id as usize] else {
                    panic!("a block is a map")
                };
                let mut block = block.clone();
                block.insert(0, (Key::Int(28), Value::Int(0)));
                let described = msgmap! {
                    key::OBJECT_ID => Value::Int(id),
                    key::NAME => Value::Str(name.clone()),
                    64 => Value::Map(block),
                    35 => Value::Nil,
                };
                return (0, described);
            }
            op::WRITE_FAVOURITE => {
                let block = args.get(34).and_then(|document| document.get(64));
                self.favorites.insert(0, (name(), block.unwrap().clone()));
            }
            op::SELECT_BLOCK => self.highlighted = Some(slot),
            op::ASSIGN_CONTROLLER if args.get(key::ASSIGN_TARGET).is_some() => {
                self.assign_midi(slot as i64, number(key::ASSIGN_KIND));
            }
            op::ASSIGN_CONTROLLER => self.assign_control(args),
            op::SET_ASSIGN_CC => {
                let cc = Value::Int(number(key::CC));
                self.edit_assigned(args, |what| *what.at_mut(&[1]).unwrap() = cc.clone());
            }
            op::ASSIGN_MIN_OP | op::ASSIGN_MAX_OP => {
                let (.., param) = self.control_in(args);
                let share = args.get(key::VALUE).and_then(Value::as_f32).unwrap();
                let value = param.min + share * (param.max - param.min);
                let end = if opcode == op::ASSIGN_MIN_OP { 2 } else { 3 };
                self.edit_assigned(args, |what| {
                    *what.at_mut(&[end]).unwrap() = Value::F32(value);
                });
            }
            op::ASSIGN_FOOTSWITCH => {
                self.put_on_switch(number(key::SWITCH) as usize, 1, slot as i64);
            }
            op::UNASSIGN_FOOTSWITCH => {
                self.take_off_switch(number(key::SWITCH) as usize, 1, slot as i64);
            }
            op::SWITCH_TYPE => {
                let momentary = args.get(key::MOMENTARY).unwrap().clone();
                self.edit_switch(number(key::SWITCH) as usize, &[(12, momentary)]);
            }
            op::SWITCH_LABEL => {
                let name = args.get(key::NAME).and_then(Value::as_str).unwrap();
                let name = Value::Str(format!("{name}\0"));
                let changes = [(13, Value::Bool(true)), (14, name)];
                self.edit_switch(number(key::SWITCH) as usize, &changes);
            }
            op::SWITCH_LABEL_CLEAR => {
                // The name stays, as on a real one.
                self.edit_switch(number(key::SWITCH) as usize, &[(13, Value::Bool(false))]);
            }
            op::SWITCH_COLOUR => {
                let color = Value::Int(number(key::LED_COLOUR));
                self.edit_switch(
                    number(key::SWITCH) as usize,
                    &[(15, Value::Bool(true)), (16, color)],
                );
            }
            op::SWITCH_COLOUR_AUTO => {
                // The number stays, as on a real one.
                self.edit_switch(number(key::SWITCH) as usize, &[(15, Value::Bool(false))]);
            }
            // It says yes to these two whatever happens.
            op::SET_MODEL if self.highlighted == Some(slot) && self.is_too_much(slot, args) => {
                return (255, msgmap! { key::ERROR_CODE => Value::Int(-306) });
            }
            op::SET_MODEL if self.highlighted == Some(slot) => {
                let wanted = args.get(key::MODEL_REF).unwrap();
                let number = |k| wanted.get(k).and_then(Value::as_i64).unwrap();
                self.choose_model(slot, number(key::MODEL), number(key::PAIRED_MODEL));
                if let Some(act) = self.while_placing.take() {
                    act(self);
                }
            }
            op::CLEAR_BLOCK if self.highlighted == Some(slot) => {
                self.edit_slot(slot, |slot| {
                    *slot = msgmap! { 19 => Value::Int(8), 20 => Value::Nil }
                });
                self.forget_slot(slot as i64);
            }
            op::SET_MODEL | op::CLEAR_BLOCK => {}
            op::WRITE_SLOT_NAMED => {
                let Some(Value::Bin(bytes, _)) = args.get(key::DOCUMENT) else {
                    panic!("a preset is sent as it is")
                };
                let name = if self.forget_names {
                    "New Preset".into()
                } else {
                    name()
                };
                self.stored[index] = (name, Some(bytes.clone()));
                if let Some((_, act)) = self.meanwhile.take() {
                    act(self);
                }
            }
            op::WRITE_PRESET => {
                self.buffer = args
                    .get(key::DOCUMENT)
                    .and_then(Value::as_raw)
                    .unwrap()
                    .to_vec();
                let sound = self.sound();
                let has_block = |slot: usize| sound.slots[slot].model.is_some();
                let shared = (1..9).find(|slot| has_block(*slot) && has_block(slot + 10));
                assert_eq!(shared, None, "an XL shows one block in a column");
                self.rewrite();
                // As if somebody had loaded it.
                self.announce(8);
                self.announce(4);
            }
            op::RENAME_PRESET => self.stored[index].0 = name(),
            op::CLEAR_SLOT => {
                self.stored[index] = ("New Preset".into(), None);
                // Any slot being written sounds like the one playing being saved.
                self.announce(5);
            }
            op::SAVE_PRESET => {
                self.stored[index] = (name(), Some(self.buffer.clone()));
                if let Some((_, act)) = self.meanwhile.take() {
                    act(self);
                }
                self.announce(5);
            }
            other => panic!("the app should never ask for {other}"),
        }
        (0, Value::Nil)
    }

    fn receive(&mut self, bytes: &[u8]) {
        let frame = Frame::decode(bytes).unwrap();
        let (header, rest) = ChannelHeader::decode(&frame.payload).unwrap();
        if header.msg_type == MSG_KEEPALIVE {
            self.greeted += 1;
        }
        if header.msg_type == MSG_HELLO {
            self.taken_in.remove(&frame.dst);
            self.heard.remove(&frame.dst);
        }
        let heard = self.heard.entry(frame.dst).or_insert_with(Instant::now);
        if self.patience.is_some_and(|most| heard.elapsed() > most) {
            return;
        }
        *heard = Instant::now();
        if !header.has_data() || rest.is_empty() {
            return;
        }
        let (sent, took) = self.taken_in.entry(frame.dst).or_default();
        *sent += rest.len() as u32;
        assert!(*sent - *took <= ROOM, "a real pedal would have locked up");
        // It introduces itself to whoever opens service 5.
        if rest.starts_with(&[1, 0, 5]) && !self.introduction.is_empty() {
            let introduction = self.introduction.clone();
            self.post(frame.dst, MSG_DATA, &introduction);
        }
        let reader = self.inbox.entry(frame.dst).or_default();
        reader.push(rest);
        for message in reader.take_messages().unwrap() {
            // Opening a channel sends a bare number, which needs no answer.
            if let Ok(Message::Request { txn, opcode, args }) =
                Message::try_from_value(message.body)
            {
                std::thread::sleep(self.pace);
                self.requests.push((opcode, args.clone()));
                // The same number asks for the favorites on another channel.
                let ready = opcode == op::READY && frame.dst == ChannelId::CONTROL.device;
                let (status, result) = if ready {
                    (0, Value::Nil)
                } else {
                    self.answer(opcode, &args)
                };
                self.reply(
                    frame.dst,
                    &Message::Response {
                        txn,
                        status,
                        result,
                    },
                );
            }
        }
    }

    fn reply(&mut self, channel: u16, message: &Message) {
        let body = Encoder::encode(&message.to_value());
        let mut data = vec![0; 4];
        data.extend((body.len() as u32).to_le_bytes());
        data.extend(body);
        self.post(channel, MSG_DATA, &data);
    }

    /// Everything it says also says how much it has taken in.
    fn post(&mut self, channel: u16, msg_type: u16, data: &[u8]) {
        let (sent, took) = self.taken_in.entry(channel).or_default();
        *took = *sent;
        let mut payload = vec![];
        ChannelHeader {
            seq: self.seq,
            msg_type,
            ack: *took + ROOM,
        }
        .encode_into(&mut payload);
        self.seq = self.seq.wrapping_add(1);
        payload.extend(data);
        let host = ChannelId::ALL.iter().find(|c| c.device == channel).unwrap();
        let frame = Frame::new(host.host, channel, payload);
        self.outbox.push_back(frame.encode().unwrap());
    }
}

struct Cable(Arc<Mutex<Xl>>);

impl Cable {
    fn xl(&self) -> Result<MutexGuard<'_, Xl>> {
        let gone = || Error::Usb("the device is gone".into());
        // Panicking again on the way out would hide why the test failed.
        let xl = self.0.lock().map_err(|_| gone())?;
        if xl.unplugged {
            return Err(gone());
        }
        Ok(xl)
    }
}

impl Wire for Cable {
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.xl()?.receive(bytes);
        Ok(())
    }

    fn recv(&mut self, _: Duration) -> Result<Vec<u8>> {
        let mut xl = self.xl()?;
        if xl.outbox.is_empty() {
            let behind = xl.taken_in.iter().find(|(_, (sent, took))| sent > took);
            if let Some(channel) = behind.map(|(channel, _)| *channel) {
                xl.post(channel, MSG_ACK, &[]);
            }
        }
        let next = xl.outbox.pop_front();
        next.ok_or_else(|| Error::Usb("read timed out".into()))
    }
}

/// The part of the program that drives a real pedal, with the pretend one at
/// the end of its cable and a folder of its own for backups.
pub struct Rig {
    pub xl: Arc<Mutex<Xl>>,
    pub pedal: Pedal,
    pub folder: PathBuf,
}

impl Rig {
    pub fn new(name: &str) -> Self {
        Self::with(name, false, |_| {})
    }

    /// Everything set up, before the app has looked for the pedal.
    pub fn unconnected(name: &str, read_only: bool, prepare: impl FnOnce(&mut Xl)) -> Self {
        let folder = std::env::temp_dir().join(format!("firewalker-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let models = models();
        let mut xl = Xl::new(models.clone());
        prepare(&mut xl);
        let xl = Arc::new(Mutex::new(xl));
        let pedal = Self::program(&xl, models, &folder, read_only);
        Self { xl, pedal, folder }
    }

    /// Connected, with everything read.
    pub fn with(name: &str, read_only: bool, prepare: impl FnOnce(&mut Xl)) -> Self {
        let mut rig = Self::unconnected(name, read_only, prepare);
        assert!(rig.pedal.poll().unwrap());
        rig
    }

    fn program(xl: &Arc<Mutex<Xl>>, models: Arc<Models>, folder: &Path, read_only: bool) -> Pedal {
        let end = xl.clone();
        let reach = move || {
            {
                let mut xl = end.lock().unwrap();
                if xl.unplugged {
                    return Ok(None);
                }
                if xl.taken {
                    return Err(Error::Claim("busy".into()));
                }
                xl.outbox.clear();
                xl.inbox.clear();
                xl.taken_in.clear();
            }
            let profile = within_limits(HX_STOMP_XL);
            let said = replay::log();
            let cable = RecordingWire::new(Box::new(Cable(end.clone())), said.clone());
            let session = Session::replaying(Box::new(cable), profile)?;
            Ok(Some(Reached { session, said }))
        };
        let library = Library::new(folder.into());
        let mut pedal = Pedal::reached_by(Box::new(reach), models, library, read_only);
        // One piece at a time, so that a test can step in between.
        pedal.burst = Duration::ZERO;
        pedal
    }

    /// As while a track plays, for as long as somebody has what this returns.
    pub fn keep_calm(&mut self) -> Kept {
        let calm = Calm::default();
        let kept = calm.keep();
        let pedal = self.take_pedal();
        self.pedal = pedal.calm_with(calm);
        kept
    }

    /// Hand the connected pedal over to somebody else.
    pub fn take_pedal(&mut self) -> Pedal {
        let next = Self::program(&self.xl, models(), &self.folder, false);
        std::mem::replace(&mut self.pedal, next)
    }

    /// Hand over the pedal of a program that starts only now, so that it finds what the one before it left.
    #[allow(dead_code, reason = "only the pretend XL needs it")]
    pub fn fresh_pedal(&mut self) -> Pedal {
        Self::program(&self.xl, models(), &self.folder, false)
    }

    /// Start the program again, as after a restart.
    pub fn restart(&mut self) {
        self.pedal = Self::program(&self.xl, models(), &self.folder, false);
        assert!(self.pedal.poll().unwrap());
    }

    /// Start the program again, only to look.
    pub fn view(&mut self) {
        self.pedal = Self::program(&self.xl, models(), &self.folder, true);
        assert!(self.pedal.poll().unwrap());
    }

    pub fn xl(&self) -> MutexGuard<'_, Xl> {
        self.xl.lock().unwrap()
    }

    /// Keep going until the app shows this.
    pub fn until(&mut self, what: &str, seen: impl Fn(&State) -> bool) -> State {
        let give_up = Instant::now() + Duration::from_secs(20);
        loop {
            self.pedal.poll().unwrap();
            let state = self.pedal.state();
            if seen(&state) {
                return state;
            }
            assert!(Instant::now() < give_up, "{what}: {state:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Long enough to find out that nothing is unsaved, if that is so.
    pub fn settle_long(&mut self) -> State {
        let end = Instant::now() + Duration::from_millis(2000);
        self.until("time passes", |_| Instant::now() > end)
    }

    /// Long enough for anything on its way to arrive.
    pub fn settle(&mut self) -> State {
        let end = Instant::now() + Duration::from_millis(700);
        self.until("time passes", |_| Instant::now() > end)
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}
