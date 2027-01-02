//! What this program can ask of a pedal, one method for each request.

use std::time::{Duration, Instant};

use chrono::Local;
use hx_proto::msgpack::{Key, Value};
use hx_proto::{ChannelId, Preset, rpc};
use hx_usb::Error;
use hx_usb::replay::{self, Dir, Log};

use super::unreadable::{self, Unreadable};
use super::values::Knob;
use super::wire;
use super::{CALM_HEARTBEAT, HEARTBEAT};
use crate::assignments::End;
use crate::calm::Calm;
use crate::log;
use crate::xl::{SEND_WINDOW, TEMPO};

/// Everything this program can ask of a pedal. Nothing behind it can erase a
/// favorite, whatever the rest of the program does.
pub(super) struct Link {
    session: hx_usb::Session,
    said: Log,
    /// What was said before that, as what cannot be read may have come a little earlier.
    said_before: Vec<(Dir, Vec<u8>)>,
    unreadable: Unreadable,
    /// When the pedal was last greeted.
    beat_at: Instant,
    /// It is greeted less often while it should be calm.
    calm: Calm,
}

/// Opens a conversation with a pedal. `None` if there is none to talk to.
pub type Connect = Box<dyn FnMut() -> hx_usb::Result<Option<Reached>> + Send>;

/// A conversation with a pedal that has just begun.
pub struct Reached {
    pub session: hx_usb::Session,
    /// All that was said so far. The USB library does not pass on how a pedal
    /// introduces itself.
    pub said: Log,
}

/// The first pedal on USB.
pub(super) fn plugged_in(calm: &Calm) -> hx_usb::Result<Option<Reached>> {
    let said = replay::log();
    let session = wire::open(within_limits, calm, &said)?;
    Ok(session.map(|session| Reached { session, said }))
}

/// The same pedal, with the limits that the USB library does not know.
pub fn within_limits(mut profile: hx_proto::DeviceProfile) -> hx_proto::DeviceProfile {
    profile.send_window.get_or_insert(SEND_WINDOW);
    // HX Edit ends every read of an impulse response. An HX Stomp that is not
    // told goes on saying "transferring data".
    profile.closes_ir_reads = true;
    profile
}

/// The version in a pedal's introduction, which has the number 5, a name such as
/// `P33Main`, its serial number and then the version, as `0x0380_0000` for 3.80.
fn version_in(message: &[u8]) -> Option<String> {
    const INTRODUCTION: usize = 24;
    let named = message.get(INTRODUCTION..)?.strip_prefix(&[5])?;
    let name = named.get(..11)?;
    if !name.starts_with(b"P") || !name.windows(4).any(|part| part == b"Main") {
        return None;
    }
    let version = u32::from_le_bytes(named.get(15..19)?.try_into().ok()?);
    // Two digits to a byte, as on a digital clock.
    let [major, minor, ..] = version.to_be_bytes();
    let is_decimal = |byte: u8| byte >> 4 <= 9 && byte & 15 <= 9;
    let is_version = major > 0 && is_decimal(major) && is_decimal(minor);
    is_version.then(|| format!("{major:x}.{minor:02x}"))
}

/// How long the pedal gets to write something down.
const FLASH: Duration = Duration::from_millis(750);

/// Which preset is playing.
pub(super) struct Info {
    pub(super) preset: usize,
    pub(super) name: String,
}

/// How often to ask again, at most, when there was only news of the pedal's tuner.
const TUNER_PATIENCE: usize = 10;

impl Link {
    pub(super) fn new(reached: Reached, calm: Calm) -> Self {
        Self {
            session: reached.session,
            said: reached.said,
            said_before: vec![],
            unreadable: Unreadable::default(),
            beat_at: Instant::now(),
            calm,
        }
    }

    /// Greet the pedal less often while it should be calm.
    pub(super) fn calm_with(&mut self, calm: Calm) {
        self.calm = calm;
    }

    /// The version of its firmware, if it gave one when it introduced itself.
    pub(super) fn firmware(&self) -> Option<String> {
        let said = self.said.lock().ok()?;
        let mut heard = said.iter().filter(|(from, _)| *from == Dir::In);
        heard.find_map(|(_, bytes)| version_in(bytes))
    }

    /// Let go of what was said before the last time, which would otherwise pile up.
    pub(super) fn forget(&mut self) {
        if let Ok(mut said) = self.said.lock() {
            self.said_before = std::mem::take(&mut *said);
        }
    }

    /// How much came from the pedal, of any kind, since it last forgot.
    pub(super) fn heard(&self) -> usize {
        let from_it =
            |said: &[(Dir, Vec<u8>)]| said.iter().filter(|(from, _)| *from == Dir::In).count();
        self.said.lock().map_or(0, |said| from_it(&said))
    }

    /// Print what the pedal said, if this error is about a message that makes no sense.
    pub(super) fn show_unreadable(&self, error: &Error) {
        if unreadable::is_one_message(error)
            && let Ok(said) = self.said.lock()
        {
            let time = Local::now().format("%Y-%m-%d %H:%M:%S");
            let message = unreadable::describe(self.said_before.iter().chain(said.iter()));
            log::warn(format_args!(
                "The pedal said something unreadable at {time} ({error}). {message}"
            ));
        }
    }

    /// Write down what was said last, as the pedal does not answer any more.
    pub(super) fn show_last_words(&self) {
        if let Ok(said) = self.said.lock() {
            let words = unreadable::last_words(self.said_before.iter().chain(said.iter()));
            let since = self.beat_at.elapsed().as_millis();
            log::warn(format_args!("{words} Last greeted {since} ms ago."));
        }
    }

    /// Whether what made no sense was only about the pedal's tuner.
    fn is_tuner(&self) -> bool {
        let Ok(said) = self.said.lock() else {
            return false;
        };
        unreadable::is_tuner(self.said_before.iter().chain(said.iter()))
    }

    /// Greet the pedal on every channel, if it is time to. It stops answering on
    /// a channel that has been quiet for some seconds.
    pub(super) fn heartbeat(&mut self) -> hx_usb::Result<()> {
        self.session().map(drop)
    }

    /// What every request goes through, so that a long job on one channel, such
    /// as putting a preset together, does not leave the others quiet.
    fn session(&mut self) -> hx_usb::Result<&mut hx_usb::Session> {
        let pause = if self.calm.is_on() {
            CALM_HEARTBEAT
        } else {
            HEARTBEAT
        };
        if self.beat_at.elapsed() >= pause {
            self.session.keepalive()?;
            self.beat_at = Instant::now();
        }
        Ok(&mut self.session)
    }

    pub(super) fn name(&self) -> &'static str {
        self.session.profile.name
    }

    pub(super) fn preset_names(&mut self) -> hx_usb::Result<Vec<String>> {
        self.session()?.presets(0)
    }

    pub(super) fn info(&mut self) -> hx_usb::Result<Info> {
        let reply = self
            .session()?
            .request(ChannelId::DATA, rpc::op::PRESET_INFO, Value::Nil)?;
        let preset = reply
            .get(rpc::key::PRESET_INDEX)
            .and_then(Value::as_i64)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| {
                Error::Protocol("the pedal did not say which preset is loaded".into())
            })?;
        Ok(Info {
            preset,
            name: reply
                .get(rpc::key::NAME)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .into(),
        })
    }

    pub(super) fn loaded_preset(&mut self) -> hx_usb::Result<Preset> {
        self.session()?.read_preset()
    }

    /// A preset as it was last saved, without loading it.
    pub(super) fn stored_preset(&mut self, index: usize) -> hx_usb::Result<Option<Preset>> {
        self.session()?.read_preset_at(0, index as i64)
    }

    /// The same, exactly as the pedal keeps it. `None` for an empty slot.
    pub(super) fn stored_bytes(&mut self, index: usize) -> hx_usb::Result<Option<Vec<u8>>> {
        let args = hx_proto::msgmap! {
            rpc::key::SETLIST => Value::Int(0),
            rpc::key::PRESET_INDEX => Value::Int(index as i64),
            rpc::key::ARGS => Value::Int(2),
        };
        let reply = self
            .session()?
            .request(ChannelId::DATA, rpc::op::FETCH_PRESET, args)?;
        match reply.as_raw() {
            Some(bytes) => Ok(Some(bytes.to_vec())),
            None if matches!(reply, Value::Nil) => Ok(None),
            None => Err(Error::Protocol("a stored preset was not a document".into())),
        }
    }

    /// `None` for a number that is not one of its settings.
    pub(super) fn setting(&mut self, id: i64) -> hx_usb::Result<Option<Value>> {
        match self.session()?.object(id) {
            Err(Error::Device(_)) | Ok(Value::Nil) => Ok(None),
            other => other.map(Some),
        }
    }

    /// The slots that hold impulse responses, and their names.
    pub(super) fn responses(&mut self) -> hx_usb::Result<Vec<(i64, String)>> {
        self.session()?.irs()
    }

    /// Asks for nothing if the pedal does not list the slot. Asking for one
    /// that is empty can lock a pedal up.
    pub(super) fn response(&mut self, slot: i64) -> hx_usb::Result<Vec<f32>> {
        self.session()?.read_ir_samples(slot)
    }

    pub(super) fn favorites(&mut self) -> hx_usb::Result<Vec<(i64, String)>> {
        self.session()?.favourites()
    }

    pub(super) fn favorite(&mut self, index: i64) -> hx_usb::Result<Value> {
        let args = hx_proto::msgmap! { rpc::key::OBJECT_ID => Value::Int(index) };
        self.session()?
            .request(ChannelId::DATA, rpc::op::FETCH_FAVOURITE, args)
    }

    /// `None` if one of them could not be read. Others may have been lost with it, so
    /// anything may have changed. If that goes on, it is an error.
    pub(super) fn announcements(&mut self) -> hx_usb::Result<Option<Vec<(i64, Value)>>> {
        let mut news = self.session()?.poll_notifications();
        // Its tuner says something unreadable several times in a row, and nothing is wrong. What came after it is only
        // told the next time, and may be that another preset was loaded.
        for _ in 0..TUNER_PATIENCE {
            match &news {
                Err(error) if unreadable::is_one_message(error) && self.is_tuner() => {
                    news = self.session()?.poll_notifications();
                }
                _ => break,
            }
        }
        match news {
            Err(error) if unreadable::is_one_message(&error) && self.is_tuner() => Ok(None),
            Err(error)
                if unreadable::is_one_message(&error) && self.unreadable.bear(Instant::now()) =>
            {
                self.show_unreadable(&error);
                Ok(None)
            }
            other => other.map(Some),
        }
    }

    // From here on, changes to what is playing. Loading a preset undoes them.

    /// Returns once the pedal says that preset is the one playing.
    pub(super) fn load_preset(&mut self, index: usize) -> hx_usb::Result<()> {
        self.session()?.select_preset(0, index as i64)
    }

    pub(super) fn choose_snapshot(&mut self, index: usize) -> hx_usb::Result<()> {
        self.session()?.select_snapshot(index as i64)
    }

    pub(super) fn switch_block(&mut self, slot: u32, on: bool) -> hx_usb::Result<()> {
        self.session()?.set_enabled(slot.into(), on)
    }

    /// Not hx-usb's `set_param`, which only reaches the first model in a slot.
    /// A real XL reported its cab knobs as these same numbers, with a path of 1.
    pub(super) fn turn_knob(&mut self, knob: Knob, value: Value) -> hx_usb::Result<()> {
        let args = hx_proto::msgmap! {
            rpc::key::BLOCK => Value::Int(knob.slot as i64),
            rpc::key::COMMIT => Value::Bool(true),
            rpc::key::PATH => Value::Int(knob.second.into()),
            rpc::key::PARAM_INDEX => Value::Int(knob.index as i64),
            rpc::key::VALUE => value,
        };
        self.session()?
            .request(ChannelId::DATA, rpc::op::SET_PARAM, args)
            .map(drop)
    }

    /// Fill an empty slot, or replace what is in it.
    pub(super) fn place(
        &mut self,
        slot: usize,
        model: u32,
        cab: Option<u32>,
    ) -> hx_usb::Result<()> {
        match cab {
            Some(cab) => self.session()?.set_model_pair(slot as i64, model, cab),
            None => self.session()?.set_model(slot as i64, model),
        }
    }

    pub(super) fn clear(&mut self, slot: usize) -> hx_usb::Result<()> {
        self.session()?.clear_block(slot as i64)
    }

    /// Replace what is playing. The pedal has no request to move a block, so
    /// the whole preset is sent, a piece at a time as it makes room. It
    /// returns once the pedal gives back what it was sent.
    pub(super) fn write_playing(&mut self, preset: &Preset) -> hx_usb::Result<()> {
        self.session()?.write_preset(preset)?;
        // It says it loaded a preset. That was this one.
        self.announcements().map(drop)
    }

    /// Have a footswitch turn a block on and off.
    pub(super) fn assign_switch(&mut self, slot: u32, number: u8) -> hx_usb::Result<()> {
        self.session()?
            .assign_bypass_footswitch(slot.into(), number)
    }

    /// And have it leave the block alone.
    pub(super) fn release_switch(&mut self, slot: u32, number: u8) -> hx_usb::Result<()> {
        self.session()?
            .unassign_bypass_footswitch(slot.into(), number)
    }

    /// Have a MIDI control turn a block on and off, or none.
    pub(super) fn assign_midi(&mut self, slot: u32, cc: Option<u8>) -> hx_usb::Result<()> {
        self.session()?
            .assign_bypass_midi(slot.into(), cc.map(Into::into))
    }

    /// Have something move a control, by the number the preset has for it, or nothing. Not
    /// hx-usb's `assign_parameter`, which has the numbers of an HX Stomp.
    pub(super) fn assign_control(&mut self, knob: Knob, by: Option<i64>) -> hx_usb::Result<()> {
        // HX Edit has a 4 for everything that is assigned, and a 0 for nothing.
        let is_assigned = if by.is_some() { 4 } else { 0 };
        self.about_control(
            rpc::op::ASSIGN_CONTROLLER,
            knob,
            vec![
                (rpc::key::ASSIGN_FLAGS, Value::Int(by.unwrap_or(0))),
                (rpc::key::ASSIGN_KIND, Value::Int(is_assigned)),
                (rpc::key::ASSIGN_EXTRA, Value::Bool(false)),
            ],
        )
    }

    /// Which MIDI control moves it, once one does.
    pub(super) fn set_cc(&mut self, knob: Knob, cc: u8) -> hx_usb::Result<()> {
        let args = vec![(rpc::key::CC, Value::Int(cc.into()))];
        self.about_control(rpc::op::SET_ASSIGN_CC, knob, args)
    }

    /// Where one end of a control's travel is, from 0 to 1 of all it can do.
    pub(super) fn set_end(&mut self, knob: Knob, end: End, share: f32) -> hx_usb::Result<()> {
        let opcode = match end {
            End::Min => rpc::op::ASSIGN_MIN_OP,
            End::Max => rpc::op::ASSIGN_MAX_OP,
        };
        self.about_control(opcode, knob, vec![(rpc::key::VALUE, Value::F32(share))])
    }

    /// Ask something about what moves a control.
    fn about_control(
        &mut self,
        opcode: i64,
        knob: Knob,
        more: Vec<(i64, Value)>,
    ) -> hx_usb::Result<()> {
        let which = [
            (rpc::key::BLOCK, Value::Int(knob.slot as i64)),
            (rpc::key::COMMIT, Value::Bool(true)),
            (rpc::key::PATH, Value::Int(knob.second.into())),
            (rpc::key::PARAM_INDEX, Value::Int(knob.index as i64)),
        ];
        let args = which.into_iter().chain(more);
        let args = Value::Map(args.map(|(key, value)| (Key::Int(key), value)).collect());
        self.session()?
            .request(ChannelId::DATA, opcode, args)
            .map(drop)
    }

    pub(super) fn set_switch_momentary(&mut self, number: u8, on: bool) -> hx_usb::Result<()> {
        self.session()?.set_switch_momentary(number, on)
    }

    /// `None` for the name of what it does.
    pub(super) fn set_switch_name(&mut self, number: u8, name: Option<&str>) -> hx_usb::Result<()> {
        self.session()?.set_switch_label(number, name)
    }

    /// By its place in HX Edit's list, with 0 for the color of what it does.
    pub(super) fn set_switch_color(&mut self, number: u8, color: u8) -> hx_usb::Result<()> {
        let chosen = (color > 0).then_some(color.into());
        self.session()?.set_switch_colour(number, chosen)
    }

    /// Not hx-usb's `set_tempo`, which writes the whole preset back.
    pub(super) fn set_tempo(&mut self, bpm: f32) -> hx_usb::Result<()> {
        self.session()?.set_object(TEMPO, Value::F32(bpm))
    }

    /// Put a preset from a backup in a slot, or empty it. This lasts, and what
    /// was there is gone. It waits for the pedal to finish writing.
    pub(super) fn store(
        &mut self,
        index: usize,
        name: &str,
        preset: Option<&Preset>,
    ) -> hx_usb::Result<()> {
        match preset {
            Some(preset) => self
                .session()?
                .write_preset_at(0, index as i64, name, preset),
            None => self.session()?.clear_preset_at(0, index as i64),
        }
    }

    /// This lasts too: store what is playing in a slot. It is a
    /// small message, as the pedal already has the preset, and it waits for
    /// the pedal to finish writing.
    pub(super) fn save_playing(&mut self, index: usize, name: &str) -> hx_usb::Result<()> {
        self.session()?.save_preset(0, index as i64, name)
    }

    /// And this: the name a slot is listed by. It waits for the pedal to finish
    /// writing.
    pub(super) fn rename(&mut self, index: usize, name: &str) -> hx_usb::Result<()> {
        self.session()?.rename_preset(0, index as i64, name)
    }

    /// False if the pedal does not take it. The value has to be of the kind it
    /// already holds.
    pub(super) fn set(&mut self, id: i64, value: Value) -> hx_usb::Result<bool> {
        match self.session()?.set_object(id, value) {
            Err(Error::Device(_)) => Ok(false),
            other => other.map(|()| true),
        }
    }

    /// Replaces what is in the slot, and waits until the pedal lists it.
    pub(super) fn store_response(
        &mut self,
        slot: i64,
        name: &str,
        samples: &[f32],
    ) -> hx_usb::Result<()> {
        self.session()?.upload_ir(slot, name, samples)
    }

    /// This lasts. It waits for the pedal to finish writing.
    pub(super) fn rename_response(&mut self, slot: i64, name: &str) -> hx_usb::Result<()> {
        self.session()?.rename_ir(slot, name)
    }

    /// This lasts, and what was there is gone.
    pub(super) fn clear_response(&mut self, slot: i64) -> hx_usb::Result<()> {
        self.session()?.clear_ir(slot)
    }

    /// Add a favorite block to those there are, exactly as HX Edit does.
    pub(super) fn add_favorite(&mut self, name: &str, document: Value) -> hx_usb::Result<()> {
        const DOCUMENT: i64 = 34;
        let args = hx_proto::msgmap! {
            rpc::key::OBJECT_ID => Value::Int(0),
            DOCUMENT => document,
            rpc::key::FAVOURITE_FLAG => Value::Bool(true),
            rpc::key::NAME => Value::Str(name.into()),
        };
        self.session()?
            .request(ChannelId::DATA, rpc::op::WRITE_FAVOURITE, args)?;
        // It answers before it has finished writing, and writes on top of each
        // other have ruined a pedal's memory. HX Edit leaves gaps too.
        std::thread::sleep(FLASH);
        Ok(())
    }
}
