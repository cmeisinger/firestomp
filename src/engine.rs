//! Owns the pedal on one thread, so nothing ever talks to it twice at once.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch};

use crate::assignments::{Controller, End, Footswitch};
use crate::backup::{Kept, Version};
use crate::device::{
    Block, Compared, Device, Gear, Move, PanelAction, Param, Part, Paths, PresetEntry, Result,
    Saved, State, in_use,
};
use crate::files::{Incoming, Sound};
use crate::kept_blocks::Knob;
use crate::log;
use crate::offline_edits::{Edit, Held, Tried};
use crate::responses::{NewResponse, check_new};
use crate::undo::{Turning, Way};
use crate::xl::PRESETS;

/// How often the pedal is asked for news when no commands arrive.
const POLL: Duration = Duration::from_millis(30);
/// Commands allowed to wait. Beyond this the sender is told, not queued.
const QUEUE: usize = 256;

const STOPPED: &str = "The pedal connection has stopped.";
/// What phones are told after a panic. Whatever is not saved is still in the pedal.
const BROKEN: &str = "Something went wrong in Firewalker, and it has to start again. A Raspberry Pi does \
                      that by itself within about a minute. On another computer, start it yourself.";
const CHANGED_BEFORE: &str = "The preset changed before that edit arrived, so it was not applied.";
const HEARING_SAVED: &str = "This is the saved version. Go back to your changes first.";

/// How many can be put in at once.
const MOST_PARTS: usize = 3;

/// One of several models to put in: where a `block` is, or in a free place, at the end or `before` another block.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPart {
    #[serde(default)]
    block: Option<u32>,
    #[serde(default)]
    before: Option<u32>,
    model: u32,
    #[serde(default)]
    cab: Option<u32>,
}

/// What a phone can ask for. One with an `epoch` edits the preset load of that number.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    SelectPreset {
        index: usize,
        /// The person agreed to lose unsaved changes.
        #[serde(default)]
        discard: bool,
    },
    SelectSnapshot {
        epoch: u64,
        index: usize,
    },
    SetEnabled {
        epoch: u64,
        block: u32,
        enabled: bool,
    },
    SetParam {
        epoch: u64,
        block: u32,
        param: u32,
        value: f32,
    },
    SetTempo {
        epoch: u64,
        bpm: f32,
    },
    AddBlock {
        epoch: u64,
        spot: u32,
        model: u32,
        #[serde(default)]
        cab: Option<u32>,
        /// Put it before this block afterwards, as there is seldom a free spot there.
        #[serde(default)]
        before: Option<u32>,
        /// Where its controls go, if it is not a new one but one that somebody kept.
        #[serde(default)]
        knobs: Vec<Knob>,
        /// The cab that somebody had the amp paired with, by its id, instead of its usual one.
        #[serde(default)]
        paired: Option<String>,
    },
    /// Put another model where a block is.
    ChangeBlock {
        epoch: u64,
        block: u32,
        model: u32,
        #[serde(default)]
        cab: Option<u32>,
        /// Leave the controls that both have as they are.
        #[serde(default)]
        keep: bool,
        /// It is one of several that are tried one after another. Together they are one change,
        /// and `keep` is about the controls of the first.
        #[serde(default)]
        step: bool,
        /// Where its controls go, if somebody kept it.
        #[serde(default)]
        knobs: Vec<Knob>,
        /// The cab that somebody had the amp paired with, by its id, instead of its usual one.
        #[serde(default)]
        paired: Option<String>,
    },
    RemoveBlock {
        epoch: u64,
        block: u32,
    },
    /// Put a block where another one or a free spot is.
    MoveBlock {
        epoch: u64,
        block: u32,
        to: u32,
    },
    /// Divide the blocks over two paths, or put them all on one.
    SetPaths {
        epoch: u64,
        paths: Paths,
    },
    /// Have a footswitch turn a block on and off, or none.
    AssignSwitch {
        epoch: u64,
        block: u32,
        number: Option<u8>,
    },
    /// Have a MIDI control do that, or none.
    AssignMidi {
        epoch: u64,
        block: u32,
        cc: Option<u8>,
    },
    /// Have something move one of a block's controls, or nothing.
    AssignControl {
        epoch: u64,
        block: u32,
        param: u32,
        controller: Option<Controller>,
    },
    /// Say how far a control is moved.
    SetTravel {
        epoch: u64,
        block: u32,
        param: u32,
        end: End,
        value: f32,
    },
    /// Say how a footswitch behaves in this preset.
    SetFootswitch {
        epoch: u64,
        footswitch: Footswitch,
    },
    /// Give the preset that is playing another name, where it is stored.
    Rename {
        epoch: u64,
        name: String,
    },
    /// Give a snapshot of the preset that is playing another name.
    RenameSnapshot {
        epoch: u64,
        index: usize,
        name: String,
    },
    /// Make a snapshot sound like another one.
    CopySnapshot {
        epoch: u64,
        from: usize,
        to: usize,
    },
    /// Take back the last change to the preset that is playing.
    Undo {
        epoch: u64,
    },
    /// Make the change that was taken back again.
    Redo {
        epoch: u64,
    },
    /// Play the saved version of the preset, or the one with unsaved changes again.
    Compare {
        epoch: u64,
        saved: bool,
    },
    /// Play an earlier version of the preset without saving it.
    HearVersion {
        epoch: u64,
        backup: String,
    },
    /// Put all of these in, as one change.
    PutIn {
        epoch: u64,
        parts: Vec<NewPart>,
    },
    /// Keep what is playing as one of several tries.
    KeepTry {
        epoch: u64,
    },
    /// Play one of them.
    HearTry {
        epoch: u64,
        number: u32,
    },
    DropTry {
        epoch: u64,
        number: u32,
    },
    /// Store what is playing over the preset it was loaded from.
    Save {
        epoch: u64,
    },
    /// Store what is playing in a blank slot under this name, and play that one.
    SaveAs {
        epoch: u64,
        to: usize,
        name: String,
    },
    /// Empty a slot, if it still holds the preset of this name.
    DeletePreset {
        index: usize,
        name: String,
        /// The person agreed to lose unsaved changes.
        #[serde(default)]
        discard: bool,
    },
    /// Put a preset in another slot, if it still has this name.
    MovePreset {
        from: usize,
        to: usize,
        /// The two change places. Otherwise all those between them make room.
        #[serde(default)]
        swap: bool,
        name: String,
        /// The person agreed to lose unsaved changes.
        #[serde(default)]
        discard: bool,
    },
    /// Put a preset as it is stored in a blank slot too, if it still has this name.
    CopyPreset {
        from: usize,
        to: usize,
        name: String,
    },
    BackUp {
        /// Everything, not just the presets.
        #[serde(default)]
        full: bool,
    },
    /// Put back parts of a backup, or only one preset.
    Restore {
        backup: String,
        #[serde(default = "just_presets")]
        parts: Vec<Part>,
        #[serde(default)]
        index: Option<usize>,
        /// The person agreed to lose unsaved changes.
        #[serde(default)]
        discard: bool,
    },
    /// Look up how the pedal itself is set up.
    ReadSettings,
    /// Give one of the pedal's own settings another of its choices.
    SetSetting {
        setting: u32,
        value: u8,
    },
    /// Look up which impulse responses there are.
    ReadResponses,
    /// Give an impulse response another name, if it is still called what it `was`.
    RenameResponse {
        slot: u8,
        was: String,
        name: String,
    },
    /// Delete an impulse response, if its slot still holds the one of this name.
    DeleteResponse {
        slot: u8,
        name: String,
    },
    /// Let go of the pedal, so that another program can have it, or connect anew.
    SetConnected {
        connected: bool,
    },
    /// Play changes that were not saved before the pedal was switched off, or leave them among the
    /// earlier versions of their preset.
    BringBack {
        wanted: bool,
    },
    PressPanel {
        action: PanelAction,
    },
}

/// All that a restore puts back unless it is asked for more.
fn just_presets() -> Vec<Part> {
    vec![Part::Presets]
}

impl Command {
    /// The preset load this was meant for, if it edits what is loaded.
    fn epoch(&self) -> Option<u64> {
        match self {
            Command::SelectSnapshot { epoch, .. }
            | Command::SetEnabled { epoch, .. }
            | Command::SetParam { epoch, .. }
            | Command::SetTempo { epoch, .. }
            | Command::AddBlock { epoch, .. }
            | Command::ChangeBlock { epoch, .. }
            | Command::RemoveBlock { epoch, .. }
            | Command::MoveBlock { epoch, .. }
            | Command::SetPaths { epoch, .. }
            | Command::AssignSwitch { epoch, .. }
            | Command::AssignMidi { epoch, .. }
            | Command::AssignControl { epoch, .. }
            | Command::SetTravel { epoch, .. }
            | Command::SetFootswitch { epoch, .. }
            | Command::Rename { epoch, .. }
            | Command::RenameSnapshot { epoch, .. }
            | Command::CopySnapshot { epoch, .. }
            | Command::Undo { epoch }
            | Command::Redo { epoch }
            | Command::Compare { epoch, .. }
            | Command::SaveAs { epoch, .. }
            | Command::HearVersion { epoch, .. }
            | Command::PutIn { epoch, .. }
            | Command::KeepTry { epoch }
            | Command::HearTry { epoch, .. }
            | Command::DropTry { epoch, .. }
            | Command::Save { epoch } => Some(*epoch),
            Command::SelectPreset { .. }
            | Command::DeletePreset { .. }
            | Command::MovePreset { .. }
            | Command::CopyPreset { .. }
            | Command::BackUp { .. }
            | Command::Restore { .. }
            | Command::ReadSettings
            | Command::SetSetting { .. }
            | Command::ReadResponses
            | Command::RenameResponse { .. }
            | Command::DeleteResponse { .. }
            | Command::SetConnected { .. }
            | Command::BringBack { .. }
            | Command::PressPanel { .. } => None,
        }
    }

    /// Whether it changes the preset that is playing in a way that can be taken back.
    fn is_change(&self) -> bool {
        let is_other = matches!(
            self,
            Command::SelectSnapshot { .. }
                | Command::Rename { .. }
                | Command::Undo { .. }
                | Command::Redo { .. }
                | Command::Compare { .. }
                | Command::KeepTry { .. }
                | Command::DropTry { .. }
                | Command::Save { .. }
                | Command::SaveAs { .. }
        );
        self.epoch().is_some() && !is_other
    }

    /// Whether it needs the version with unsaved changes to be the one that is playing.
    fn is_for_edited(&self) -> bool {
        let is_other = matches!(
            self,
            Command::Undo { .. }
                | Command::Redo { .. }
                | Command::KeepTry { .. }
                | Command::Save { .. }
                | Command::SaveAs { .. }
                | Command::SetConnected { connected: false }
        );
        self.is_change() || is_other
    }

    /// What it turns, if that takes many commands.
    fn turning(&self) -> Option<Turning> {
        match *self {
            Command::SetParam { block, param, .. } => Some(Turning::Control(block, param)),
            Command::SetTravel {
                block, param, end, ..
            } => Some(Turning::Travel(block, param, end)),
            Command::SetTempo { .. } => Some(Turning::Tempo),
            Command::ChangeBlock {
                block, step: true, ..
            } => Some(Turning::Model(block)),
            _ => None,
        }
    }

    /// Whether `next` makes sending this one pointless: a knob on its way
    /// somewhere else.
    fn replaced_by(&self, next: &Command) -> bool {
        match (self, next) {
            (
                Command::SetParam {
                    epoch: e1,
                    block: b1,
                    param: p1,
                    ..
                },
                Command::SetParam {
                    epoch: e2,
                    block: b2,
                    param: p2,
                    ..
                },
            ) => (e1, b1, p1) == (e2, b2, p2),
            (
                Command::SetTravel {
                    epoch: e1,
                    block: b1,
                    param: p1,
                    end: at1,
                    ..
                },
                Command::SetTravel {
                    epoch: e2,
                    block: b2,
                    param: p2,
                    end: at2,
                    ..
                },
            ) => (e1, b1, p1, at1) == (e2, b2, p2, at2),
            (Command::SetTempo { epoch: a, .. }, Command::SetTempo { epoch: b, .. }) => a == b,
            (
                Command::SelectPreset { discard: a, .. },
                Command::SelectPreset { discard: b, .. },
            ) => a == b,
            _ => false,
        }
    }
}

/// Something to do, and where to say how it went.
enum Request {
    Command(Command, oneshot::Sender<Result<()>>),
    /// Read a stored preset.
    Export(usize, oneshot::Sender<Result<Kept>>),
    /// Read the stored version of what is playing.
    Saved(oneshot::Sender<Result<Saved>>),
    /// List the earlier versions of what is in a slot.
    Earlier(usize, oneshot::Sender<Result<Vec<Version>>>),
    /// Compare one of them with what is in the slot now.
    Compared(usize, String, oneshot::Sender<Result<Compared>>),
    ComparedTry(u32, oneshot::Sender<Result<Compared>>),
    /// Say what is in each slot.
    Inside(oneshot::Sender<Vec<Option<Vec<Gear>>>>),
    /// Start writing presets. The flag is as for loading: the person agreed to
    /// lose unsaved changes.
    Import(Vec<Incoming>, bool, oneshot::Sender<Result<()>>),
    /// Put an offline edit in its slot, made from these bytes if the slot does not have them.
    SendEdit(Box<Edit>, Option<Held>, oneshot::Sender<Result<Tried>>),
    /// Start writing impulse responses.
    Install(Vec<NewResponse>, oneshot::Sender<Result<()>>),
    /// See that there is a copy of the impulse responses.
    KeepResponses,
}

/// What the phones are told.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Update<'a> {
    Presets {
        presets: &'a [PresetEntry],
    },
    State {
        #[serde(flatten)]
        state: &'a State,
    },
}

/// The message for an update.
fn json(update: &Update) -> Arc<str> {
    serde_json::to_string(update)
        .expect("updates are plain data")
        .into()
}

/// A handle to the pedal. The thread stops when the last one is dropped.
#[derive(Clone)]
pub struct Engine {
    commands: SyncSender<Request>,
    /// Always the latest update, ready to send. A slow phone skips the ones it
    /// missed instead of falling behind.
    pub presets: watch::Receiver<Arc<str>>,
    pub state: watch::Receiver<Arc<str>>,
    is_broken: watch::Receiver<bool>,
    stopping: Arc<AtomicBool>,
    thread: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl Engine {
    /// The latest state of the pedal as the phones got it, to look something up in it.
    pub fn told(&self) -> serde_json::Value {
        serde_json::from_str(&self.state.borrow()).unwrap_or_default()
    }

    /// Give the pedal a thread of its own.
    ///
    /// # Panics
    ///
    /// If the system has no thread to give.
    pub fn start(device: Box<dyn Device>) -> Engine {
        Self::start_with(device, |_| ())
    }

    /// The same, and call `on_move` whenever a preset has got to another slot.
    ///
    /// # Panics
    ///
    /// If the system has no thread to give.
    pub fn start_with(device: Box<dyn Device>, on_move: impl Fn(Move) + Send + 'static) -> Engine {
        let (commands, inbox) = sync_channel(QUEUE);
        let (presets_tx, presets) = watch::channel(json(&Update::Presets {
            presets: &device.presets(),
        }));
        let (state_tx, state) = watch::channel(json(&Update::State {
            state: &device.state(),
        }));
        let (broken_tx, is_broken) = watch::channel(false);
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let work = move || {
            let all = || run(device, &inbox, &presets_tx, &state_tx, on_move, &stop);
            // What it panicked in is gone by then, and with it the connection to the pedal.
            if catch_unwind(AssertUnwindSafe(all)).is_err() {
                state_tx.send_modify(|state| *state = broken(state));
                broken_tx.send_replace(true);
                refuse(&inbox, &stop);
            }
        };
        let thread = std::thread::Builder::new()
            .name("pedal".into())
            .spawn(work)
            .expect("could not start the pedal thread");
        Engine {
            commands,
            presets,
            state,
            is_broken,
            stopping,
            thread: Arc::new(Mutex::new(Some(thread))),
        }
    }

    /// Let go of the pedal properly before the program ends. Vanishing in the
    /// middle of a conversation can leave it refusing the next one.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let thread = self.thread.lock().ok().and_then(|mut t| t.take());
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }

    /// Wait until the thread of the pedal has panicked. Nothing works any more then, until the program is
    /// started again. Never returns if all is well.
    pub async fn broken(&self) {
        let mut is_broken = self.is_broken.clone();
        if is_broken.wait_for(|is_broken| *is_broken).await.is_err() {
            // It has stopped, as it was told to.
            std::future::pending::<()>().await;
        }
    }

    /// Queue a command. The receiver hears how it went.
    pub fn send(&self, command: Command) -> Result<oneshot::Receiver<Result<()>>> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::Command(command, reply))
            .map(|()| answer)
    }

    /// Read a preset as it is stored.
    pub async fn export(&self, index: usize) -> Result<Kept> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::Export(index, reply))?;
        answer.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// What is stored of the preset that is playing.
    pub async fn saved(&self) -> Result<Saved> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::Saved(reply))?;
        answer.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// The versions that a slot had before the one it has now.
    pub async fn earlier(&self, index: usize) -> Result<Vec<Version>> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::Earlier(index, reply))?;
        answer.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// One of those versions, to tell what is different from what the slot has now.
    pub async fn compared(&self, index: usize, backup: String) -> Result<Compared> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::Compared(index, backup, reply))?;
        answer.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// One of the tries, to tell what is different from what is playing.
    pub async fn compared_try(&self, number: u32) -> Result<Compared> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::ComparedTry(number, reply))?;
        answer.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// What each slot has in it, or nothing where that is not known yet.
    pub async fn inside(&self) -> Result<Vec<Option<Vec<Gear>>>> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::Inside(reply))?;
        answer.await.map_err(|_| STOPPED.into())
    }

    /// Put what a phone changed offline into its slot.
    pub async fn send_edit(&self, edit: Edit, other: Option<Held>) -> Result<Tried> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::SendEdit(Box::new(edit), other, reply))?;
        answer.await.unwrap_or_else(|_| Err(STOPPED.into()))
    }

    /// Start putting presets from a file in the slots they name.
    pub fn import(
        &self,
        presets: Vec<Incoming>,
        discard: bool,
    ) -> Result<oneshot::Receiver<Result<()>>> {
        let (reply, answer) = oneshot::channel();
        let request = Request::Import(presets, discard, reply);
        self.queue(request).map(|()| answer)
    }

    /// Start putting impulse responses in the slots they name.
    pub fn install(&self, new: Vec<NewResponse>) -> Result<oneshot::Receiver<Result<()>>> {
        let (reply, answer) = oneshot::channel();
        self.queue(Request::Install(new, reply)).map(|()| answer)
    }

    /// See that there is a copy of the impulse responses. If the pedal is busy, somebody
    /// has to ask again later.
    pub fn keep_responses(&self) {
        let _ = self.queue(Request::KeepResponses);
    }

    fn queue(&self, request: Request) -> Result<()> {
        self.commands.try_send(request).map_err(|e| match e {
            TrySendError::Full(_) => "The pedal is busy. Try again.".into(),
            TrySendError::Disconnected(_) => STOPPED.into(),
        })
    }
}

/// This state, as phones are told it after a panic.
fn broken(state: &str) -> Arc<str> {
    let mut state: serde_json::Value = serde_json::from_str(state).unwrap_or_default();
    state["problem"] = BROKEN.into();
    // Nothing is being copied any more either, and whoever waits for that hears that it is over.
    if let Some(backups) = state["backups"].as_object_mut() {
        let version = backups["version"].as_u64().unwrap_or_default();
        backups.insert("version".into(), (version + 1).into());
        // Otherwise one that broke off would look as if it had gone well.
        backups.insert("problem".into(), BROKEN.into());
        backups.insert("restored".into(), serde_json::Value::Null);
        backups.insert("running".into(), serde_json::Value::Null);
        backups.insert("restoring".into(), serde_json::Value::Null);
    }
    state.to_string().into()
}

/// Answer after a panic, until told to stop.
fn refuse(inbox: &Receiver<Request>, stopping: &AtomicBool) {
    while !stopping.load(Ordering::Relaxed) {
        match inbox.recv_timeout(POLL) {
            Ok(Request::Command(_, reply)) => {
                let _ = reply.send(Err(BROKEN.into()));
            }
            // Whoever waits for an answer hears that there is none.
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Carry out commands and listen to the pedal, until told to stop.
fn run(
    mut device: Box<dyn Device>,
    inbox: &Receiver<Request>,
    presets: &watch::Sender<Arc<str>>,
    state: &watch::Sender<Arc<str>>,
    on_move: impl Fn(Move),
    stopping: &AtomicBool,
) {
    let publish = |device: &dyn Device| {
        for (channel, update) in [
            (
                presets,
                json(&Update::Presets {
                    presets: &device.presets(),
                }),
            ),
            (
                state,
                json(&Update::State {
                    state: &device.state(),
                }),
            ),
        ] {
            channel.send_if_modified(|current| {
                let changed = *current != update;
                *current = update;
                changed
            });
        }
    };
    while !stopping.load(Ordering::Relaxed) {
        let mut changed = false;
        match inbox.recv_timeout(POLL) {
            Ok(first) => {
                let waiting: Vec<Request> =
                    std::iter::once(first).chain(inbox.try_iter()).collect();
                let mut waiting = waiting.into_iter().peekable();
                while let Some(request) = waiting.next() {
                    // Even a refusal can come with news, such as a lost pedal.
                    changed = true;
                    // Nobody listening is fine: the phone may have gone.
                    match request {
                        Request::Command(command, reply) => {
                            let skip = matches!(waiting.peek(), Some(Request::Command(next, _))
                                if command.replaced_by(next));
                            let outcome = if skip {
                                Ok(())
                            } else {
                                log::debug(format_args!("A phone asks for {command:?}"));
                                let asked = kind_of(&command);
                                let was_fine = device.state().problem.is_none();
                                let outcome = apply(device.as_mut(), command);
                                if was_fine && device.state().problem.is_some() {
                                    log::warn(format_args!("A phone had asked for {asked} then"));
                                }
                                outcome
                            };
                            if let Err(problem) = &outcome {
                                log::debug(format_args!("That was refused: {problem}"));
                            }
                            let _ = reply.send(outcome);
                        }
                        Request::Export(index, reply) => {
                            // Not worth the pedal's time if the phone has gone.
                            if !reply.is_closed() {
                                let _ = reply.send(device.export(index));
                            }
                        }
                        Request::Saved(reply) => {
                            if !reply.is_closed() {
                                let _ = reply.send(device.saved());
                            }
                        }
                        Request::Earlier(index, reply) => {
                            if !reply.is_closed() {
                                let _ = reply.send(device.earlier(index));
                            }
                        }
                        Request::Compared(index, backup, reply) => {
                            if !reply.is_closed() {
                                let _ = reply.send(device.compared(index, &backup));
                            }
                        }
                        Request::ComparedTry(number, reply) => {
                            if !reply.is_closed() {
                                let _ = reply.send(device.compared_try(number));
                            }
                        }
                        Request::Inside(reply) => {
                            let _ = reply.send(device.inside());
                        }
                        Request::Import(presets, discard, reply) => {
                            let _ = reply.send(import(device.as_mut(), presets, discard));
                        }
                        Request::SendEdit(edit, other, reply) => {
                            // Not if the phone has gone: it sends it again.
                            if !reply.is_closed() {
                                let _ = reply.send(device.send_edit(&edit, other));
                            }
                        }
                        Request::Install(new, reply) => {
                            let done = check_new(&new).and_then(|()| device.install_responses(new));
                            let _ = reply.send(done);
                        }
                        Request::KeepResponses => {
                            if let Err(problem) = device.keep_responses() {
                                log::error(format_args!("The IRs could not be copied: {problem}"));
                            }
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        match device.poll() {
            Ok(news) => changed |= news,
            Err(error) => log::warn(format_args!("Reading from the pedal failed: {error}")),
        }
        if let Some(going) = device.moved() {
            on_move(going);
        }
        if changed {
            publish(device.as_ref());
        }
    }
    // Only this program has the version with the changes.
    if device.state().comparing
        && let Err(problem) = device.compare(false)
    {
        log::error(format_args!(
            "Your changes could not be put back: {problem}"
        ));
    }
}

/// Whether something is unsaved that nobody agreed to `discard`, and that would be lost if
/// `is_replaced` says so. What somebody turned on the pedal a moment ago counts as well.
fn would_lose(
    device: &mut dyn Device,
    discard: bool,
    is_replaced: impl Fn(&State) -> bool,
) -> Result<bool> {
    if !device.state().edited {
        let heard = device.hear_edits();
        if !discard {
            heard?;
        }
    }
    let state = device.state();
    let is_lost = state.edited && is_replaced(&state);
    if is_lost && discard {
        device.keep_dropped();
    }
    Ok(is_lost && !discard)
}

/// Write presets from a file, unless that would lose unsaved changes nobody agreed
/// to lose. One that has to be put together takes the place of what is playing.
fn import(device: &mut dyn Device, presets: Vec<Incoming>, discard: bool) -> Result<()> {
    let is_replaced = |state: &State| {
        let mut each = presets.iter();
        each.any(|p| p.index == state.preset || matches!(p.sound, Sound::Recipe(_)))
    };
    if would_lose(device, discard, is_replaced)? {
        return Err(
            "The preset that is playing has unsaved changes, which this \
                    would lose. Nothing was imported."
                .into(),
        );
    }
    device.import(presets)
}

/// Undo trying one amp after another, so that all of it is as it was, with its cab, microphone and
/// footswitches. Only the snapshot stays the one that plays now.
fn back_to_the_first(device: &mut dyn Device) -> Result<()> {
    let snapshot = device.state().snapshot;
    device.step(Way::Back)?;
    device.settle();
    // The amp is back, so this is no reason to say that it is not.
    if device.state().snapshot != snapshot
        && let Err(problem) = device.select_snapshot(snapshot)
    {
        log::warn(format_args!("Another snapshot plays now: {problem}"));
    }
    Ok(())
}

/// What a command is called, without what is in it, such as names.
fn kind_of(command: &Command) -> String {
    let whole = format!("{command:?}");
    let end = whole.find(|c: char| !c.is_alphanumeric());
    whole[..end.unwrap_or(whole.len())].into()
}

/// Carry out one command, unless it was meant for another preset. What it changes can be
/// taken back.
fn apply(device: &mut dyn Device, command: Command) -> Result<()> {
    if command.epoch().is_some_and(|e| e != device.state().epoch) {
        return Err(CHANGED_BEFORE.into());
    }
    if command.is_for_edited() && device.state().comparing {
        return Err(HEARING_SAVED.into());
    }
    if let Command::ChangeBlock {
        block,
        model,
        step: true,
        ..
    } = command
    {
        // What was just done on the pedal is no part of trying amps, and must not go with them. It may
        // also be another preset now, or another block in this place.
        let epoch = device.state().epoch;
        device.catch_up()?;
        if device.state().epoch != epoch {
            return Err(CHANGED_BEFORE.into());
        }
        if device.began_with(block, model) {
            return back_to_the_first(device);
        }
    }
    if !command.is_change() {
        return carry_out(device, command);
    }
    device.before_change(command.turning());
    let outcome = carry_out(device, command);
    device.after_change(outcome.is_ok());
    outcome
}

/// The controls of a block, as they are now.
fn params_of(device: &dyn Device, block: u32) -> Vec<Param> {
    let blocks = device.state().blocks.into_iter();
    let mut found = blocks.filter(|b| b.id == block);
    found.next().map_or_else(Vec::new, |b| b.params)
}

/// Every amp has its own idea of how far up this goes. At 10, where a Fender starts, a Marshall is far louder.
const LOUDNESS: &str = "Master";

/// Whether this block is on, if it is there.
fn is_on(device: &dyn Device, block: u32) -> Option<bool> {
    let mut blocks = device.state().blocks.into_iter();
    blocks.find(|b| b.id == block).map(|b| b.enabled)
}

/// Switch a block that was changed as it was before, if that is known. A new one is on.
fn stay(device: &mut dyn Device, block: u32, was_on: Option<bool>) {
    let Some(on) = was_on else {
        return;
    };
    device.settle();
    // The block was changed, so this is no reason to say that it was not.
    if is_on(device, block) != Some(on)
        && let Err(problem) = device.set_enabled(block, on)
    {
        log::warn(format_args!("It was not switched as before: {problem}"));
    }
}

/// Turn those controls of a block that are wanted to where those of the same name were `before`. Only where they go
/// from and to the same values, as others do not mean the same.
fn turn_like(
    device: &mut dyn Device,
    block: u32,
    before: &[Param],
    is_wanted: impl Fn(&str) -> bool,
) {
    if before.is_empty() {
        return;
    }
    device.settle();
    let params = params_of(device, block).into_iter();
    for param in params.filter(|p| is_wanted(&p.name)) {
        let is_same = |old: &&Param| {
            (&old.name, old.min, old.max, &old.options)
                == (&param.name, param.min, param.max, &param.options)
        };
        let Some(old) = before.iter().find(is_same) else {
            continue;
        };
        // The block was changed, which can be undone. So this is no reason to say that it was not.
        if old.value != param.value
            && let Err(problem) = device.set_param(block, param.id, old.value)
        {
            log::warn(format_args!("{} was not kept: {problem}", param.name));
        }
    }
}

/// Put several models in. The pedal may have no power left for all of them, and one that it refuses is left out: the
/// app sees what is there.
fn put_in(device: &mut dyn Device, parts: &[NewPart]) -> Result<()> {
    if parts.len() > MOST_PARTS {
        return Err("That is too much at once.".into());
    }
    if parts.is_empty() {
        return Err("Nothing was chosen.".into());
    }
    let preset = device.state().preset;
    let mut is_done = false;
    let mut first_problem = None;
    for part in parts {
        device.settle();
        if device.state().preset != preset {
            break; // somebody chose another one on the pedal
        }
        match put_one_in(device, part) {
            Ok(()) => is_done = true,
            Err(problem) => {
                log::warn(format_args!("One of several was not put in: {problem}"));
                first_problem.get_or_insert(problem);
            }
        }
    }
    if is_done {
        return Ok(());
    }
    Err(first_problem.unwrap_or_else(|| CHANGED_BEFORE.into()))
}

fn put_one_in(device: &mut dyn Device, part: &NewPart) -> Result<()> {
    let &NewPart {
        block,
        before,
        model,
        cab,
    } = part;
    if let Some(block) = block {
        return device.change_block(block, model, cab);
    }
    let spots = device.state().spots.into_iter().filter(|s| s.lane == 0);
    let last = spots.max_by_key(|s| s.position);
    let spot = last.ok_or("There is no room for more.")?.id;
    device.add_block(spot, model, cab)?;
    if let Some(first) = before {
        go_before(device, spot, first);
    }
    Ok(())
}

/// Move a block that was just added before another one. It is there, which can be undone. So a problem with this is no
/// reason to say that it is not.
fn go_before(device: &mut dyn Device, block: u32, first: u32) {
    device.settle();
    if let Err(problem) = device.move_block(block, first) {
        log::warn(format_args!("The new block stays at the end: {problem}"));
    }
}

/// The cab to take instead of this one, if the pedal still has the one that was paired with the amp.
fn pair(device: &dyn Device, usual: Option<u32>, paired: Option<&str>) -> Option<u32> {
    let usual = usual?;
    Some(paired.and_then(|id| device.cab_called(id)).unwrap_or(usual))
}

/// Turn the controls of a block, and of the cab that is `paired` with it, to where somebody kept them. What the pedal
/// does not have like that stays as it is, and so does another cab.
fn turn_to(device: &mut dyn Device, block: u32, knobs: &[Knob], paired: Option<&str>) {
    if knobs.is_empty() {
        return;
    }
    device.settle();
    let blocks = device.state().blocks;
    let of = |on_cab: bool| {
        blocks.iter().find(|b| {
            if on_cab {
                b.part_of == Some(block) && b.model.as_deref() == paired
            } else {
                b.id == block
            }
        })
    };
    for knob in knobs {
        let Some(part) = of(knob.on_cab) else {
            continue;
        };
        let mut params = part.params.iter();
        let Some(param) = params.find(|p| (p.id, &p.name) == (knob.id, &knob.name)) else {
            log::warn(format_args!("There is no {} on it any more", knob.name));
            continue;
        };
        // The block is there, which can be undone. So this is no reason to say that it is not.
        if param.value != knob.value
            && let Err(problem) = device.set_param(part.id, param.id, knob.value)
        {
            log::warn(format_args!("{} was not turned: {problem}", knob.name));
        }
    }
}

/// Have the pedal do it, unless that would lose unsaved changes nobody agreed to lose.
fn carry_out(device: &mut dyn Device, command: Command) -> Result<()> {
    match command {
        Command::SelectPreset { index, discard } => {
            if would_lose(device, discard, |_| true)? {
                return Err("This preset has unsaved changes, so it was not switched.".into());
            }
            device.select_preset(index)
        }
        Command::SelectSnapshot { index, .. } => device.select_snapshot(index),
        Command::SetEnabled { block, enabled, .. } => device.set_enabled(block, enabled),
        Command::SetParam {
            block,
            param,
            value,
            ..
        } => device.set_param(block, param, value),
        Command::SetTempo { bpm, .. } => device.set_tempo(bpm),
        Command::AddBlock {
            spot,
            model,
            cab,
            before,
            knobs,
            paired,
            ..
        } => {
            let cab = pair(device, cab, paired.as_deref());
            device.add_block(spot, model, cab)?;
            turn_to(device, spot, &knobs, paired.as_deref());
            if let Some(first) = before {
                go_before(device, spot, first);
            }
            Ok(())
        }
        Command::ChangeBlock {
            block,
            model,
            cab,
            keep,
            step,
            knobs,
            paired,
            ..
        } => {
            let cab = pair(device, cab, paired.as_deref());
            // An amp that was here already comes back as it was left, and one that is off stays off.
            let left = step.then(|| device.as_left(block, model, cab)).flatten();
            let was_on = step.then(|| is_on(device, block)).flatten();
            let before = match (keep, step) {
                (false, _) => vec![],
                (true, true) => device.params_before(block),
                (true, false) => params_of(device, block),
            };
            device.change_block(block, model, cab)?;
            match left {
                Some(parts) => {
                    device.settle();
                    // The cab that comes with it may be another one, if somebody had paired it with that elsewhere.
                    let now = device.state().blocks;
                    let is_there =
                        |part: &Block| now.iter().any(|b| (b.id, &b.name) == (part.id, &part.name));
                    for part in parts.iter().filter(|part| is_there(part)) {
                        turn_like(device, part.id, &part.params, |_| true);
                    }
                }
                None => turn_like(device, block, &before, |name| name != LOUDNESS),
            }
            turn_to(device, block, &knobs, paired.as_deref());
            stay(device, block, was_on);
            Ok(())
        }
        Command::RemoveBlock { block, .. } => device.remove_block(block),
        Command::MoveBlock { block, to, .. } => device.move_block(block, to),
        Command::SetPaths { paths, .. } => device.set_paths(&paths),
        Command::AssignSwitch { block, number, .. } => device.assign_switch(block, number),
        Command::AssignMidi { block, cc, .. } => device.assign_midi(block, cc),
        Command::AssignControl {
            block,
            param,
            controller,
            ..
        } => device.assign_control(block, param, controller),
        Command::SetTravel {
            block,
            param,
            end,
            value,
            ..
        } => device.set_travel(block, param, end, value),
        Command::SetFootswitch { footswitch, .. } => device.set_footswitch(footswitch),
        Command::Rename { name, .. } => device.rename(&name),
        Command::RenameSnapshot { index, name, .. } => device.rename_snapshot(index, &name),
        Command::CopySnapshot { from, to, .. } => device.copy_snapshot(from, to),
        Command::Undo { .. } => device.step(Way::Back),
        Command::Redo { .. } => device.step(Way::Forth),
        Command::Compare { saved, .. } => device.compare(saved),
        Command::HearVersion { backup, .. } => device.hear_version(&backup),
        Command::PutIn { parts, .. } => put_in(device, &parts),
        Command::KeepTry { .. } => device.keep_try(),
        Command::HearTry { number, .. } => device.hear_try(number),
        Command::DropTry { number, .. } => {
            device.drop_try(number);
            Ok(())
        }
        Command::Save { .. } => device.save(),
        Command::SaveAs { to, name, .. } => {
            if to >= PRESETS {
                return Err("There is no such slot.".into());
            }
            if to == device.state().preset {
                return Err(in_use(to, "saved"));
            }
            device.save_as(to, &name)
        }
        Command::DeletePreset {
            index,
            name,
            discard,
        } => {
            if would_lose(device, discard, |state| index == state.preset)? {
                return Err("This preset has unsaved changes, so it was not deleted.".into());
            }
            device.delete_preset(index, &name)
        }
        Command::MovePreset {
            from,
            to,
            swap,
            name,
            discard,
        } => {
            let going = Move { from, to, swap };
            going.check()?;
            // It is loaded again where it is then, as it was last saved.
            let is_moved = |state: &State| going.now_in(state.preset) != state.preset;
            if would_lose(device, discard, is_moved)? {
                return Err(
                    "The preset that is playing has unsaved changes, which this \
                            would lose. Nothing was moved."
                        .into(),
                );
            }
            device.move_preset(going, &name)
        }
        Command::CopyPreset { from, to, name } => {
            if from >= PRESETS || to >= PRESETS {
                return Err("There is no such slot.".into());
            }
            // A blank slot that somebody is just building a sound in.
            if from == to || would_lose(device, false, |state| to == state.preset)? {
                return Err(in_use(to, "copied"));
            }
            device.copy_preset(from, to, &name)
        }
        Command::BackUp { full } => device.back_up(full),
        Command::Restore {
            backup,
            parts,
            index,
            discard,
        } => {
            let is_replaced = |state: &State| {
                parts.contains(&Part::Presets) && index.is_none_or(|i| i == state.preset)
            };
            if would_lose(device, discard, is_replaced)? {
                return Err(
                    "The preset that is playing has unsaved changes, which this \
                            would lose. Nothing was restored."
                        .into(),
                );
            }
            device.restore(&backup, &parts, index)
        }
        Command::ReadSettings => device.read_settings(),
        Command::SetSetting { setting, value } => device.set_setting(setting, value),
        Command::ReadResponses => device.read_responses(),
        Command::RenameResponse { slot, was, name } => device.rename_response(slot, &was, &name),
        Command::DeleteResponse { slot, name } => device.delete_response(slot, &name),
        Command::SetConnected { connected } => device.set_connected(connected),
        Command::BringBack { wanted } => device.bring_back(wanted),
        Command::PressPanel { action } => device.press_panel(action),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::Category;
    use crate::files::Recipe;
    use crate::sim::SimulatedPedal;

    fn param(epoch: u64, param: u32, value: f32) -> Command {
        Command::SetParam {
            epoch,
            block: 0,
            param,
            value,
        }
    }

    /// A pedal that says when it is let go of, and on which somebody can choose another preset by hand.
    struct Held {
        pedal: SimulatedPedal,
        released: Arc<AtomicBool>,
        is_pressed: Arc<AtomicBool>,
        /// Whether it was told to keep changes that somebody dropped.
        has_kept: Arc<AtomicBool>,
    }
    impl Drop for Held {
        fn drop(&mut self) {
            self.released.store(true, Ordering::Relaxed);
        }
    }
    impl Device for Held {
        fn presets(&self) -> Vec<PresetEntry> {
            self.pedal.presets()
        }
        fn inside(&self) -> Vec<Option<Vec<Gear>>> {
            self.pedal.inside()
        }
        fn state(&self) -> State {
            self.pedal.state()
        }
        fn select_preset(&mut self, index: usize) -> Result<()> {
            self.pedal.select_preset(index)
        }
        fn select_snapshot(&mut self, index: usize) -> Result<()> {
            self.pedal.select_snapshot(index)
        }
        fn set_enabled(&mut self, block: u32, enabled: bool) -> Result<()> {
            self.pedal.set_enabled(block, enabled)
        }
        fn set_param(&mut self, block: u32, param: u32, value: f32) -> Result<()> {
            self.pedal.set_param(block, param, value)
        }
        fn set_tempo(&mut self, bpm: f32) -> Result<()> {
            self.pedal.set_tempo(bpm)
        }
        fn add_block(&mut self, spot: u32, model: u32, cab: Option<u32>) -> Result<()> {
            self.pedal.add_block(spot, model, cab)
        }
        fn change_block(&mut self, block: u32, model: u32, cab: Option<u32>) -> Result<()> {
            self.pedal.change_block(block, model, cab)
        }
        fn remove_block(&mut self, block: u32) -> Result<()> {
            self.pedal.remove_block(block)
        }
        fn move_block(&mut self, block: u32, to: u32) -> Result<()> {
            self.pedal.move_block(block, to)
        }
        fn set_paths(&mut self, paths: &Paths) -> Result<()> {
            self.pedal.set_paths(paths)
        }
        fn save(&mut self) -> Result<()> {
            self.pedal.save()
        }
        fn rename(&mut self, name: &str) -> Result<()> {
            self.pedal.rename(name)
        }
        fn rename_snapshot(&mut self, index: usize, name: &str) -> Result<()> {
            self.pedal.rename_snapshot(index, name)
        }
        fn copy_snapshot(&mut self, from: usize, to: usize) -> Result<()> {
            self.pedal.copy_snapshot(from, to)
        }
        fn delete_preset(&mut self, index: usize, name: &str) -> Result<()> {
            self.pedal.delete_preset(index, name)
        }
        fn move_preset(&mut self, going: Move, name: &str) -> Result<()> {
            self.pedal.move_preset(going, name)
        }
        fn set_connected(&mut self, connected: bool) -> Result<()> {
            self.pedal.set_connected(connected)
        }
        fn keep_dropped(&mut self) {
            self.has_kept.store(true, Ordering::Relaxed);
        }
        fn poll(&mut self) -> Result<bool> {
            if self.is_pressed.swap(false, Ordering::Relaxed) {
                self.pedal.select_preset(1)?;
                return Ok(true);
            }
            self.pedal.poll()
        }
    }

    /// Its own cab comes back, with its knobs. If the pedal has it no more, the usual one stays as it is.
    #[test]
    fn several_are_put_in_as_one_change() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
        let models = Arc::new(crate::models::Models::load(&folder).unwrap());
        let mut pedal = SimulatedPedal::with_models(models.clone());
        let one = |kind| {
            let mut found = models.list().iter().filter(|m| m.kind == kind);
            found.find_map(|m| m.choices.first()).unwrap().clone()
        };
        let names = |pedal: &SimulatedPedal| -> Vec<String> {
            let mut blocks = pedal.state().blocks;
            blocks.retain(|b| b.part_of.is_none() && b.lane == 0);
            blocks.sort_by_key(|b| b.position);
            blocks.into_iter().map(|b| b.name).collect()
        };
        let put = |pedal: &mut SimulatedPedal, parts| {
            let epoch = pedal.state().epoch;
            apply(pedal, Command::PutIn { epoch, parts })
        };
        let part = |block, before, choice: &crate::models::Choice| NewPart {
            block,
            before,
            model: choice.model,
            cab: choice.cab,
        };
        assert!(put(&mut pedal, vec![]).is_err(), "there is nothing to do");
        let were = names(&pedal);
        let (drive, reverb) = (one(Category::Drive), one(Category::Reverb));
        let called = |choice: &crate::models::Choice| models.new_block(choice.model).name;
        let nonsense = NewPart {
            model: u32::MAX,
            ..part(None, None, &drive)
        };
        // One that cannot be had is left out, and the others come.
        let first = pedal
            .state()
            .blocks
            .iter()
            .find(|b| b.position == 0)
            .unwrap()
            .id;
        let parts = vec![nonsense.clone(), part(Some(first), None, &reverb)];
        put(&mut pedal, parts).unwrap();
        let now = names(&pedal);
        assert_eq!((&now[0], &now[1..]), (&called(&reverb), &were[1..]));
        let epoch = pedal.state().epoch;
        apply(&mut pedal, Command::Undo { epoch }).unwrap();
        assert_eq!(names(&pedal), were);

        assert!(put(&mut pedal, vec![nonsense.clone()]).is_err());
        assert!(put(&mut pedal, vec![nonsense; 4]).is_err());
        assert_eq!(names(&pedal), were);
    }

    #[test]
    fn new_ones_go_to_the_end_or_before_another() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
        let models = Arc::new(crate::models::Models::load(&folder).unwrap());
        let mut pedal = SimulatedPedal::with_models(models.clone());
        let slots = pedal.presets().len();
        let roomy = (0..slots).find(|slot| {
            pedal.select_preset(*slot).unwrap();
            let state = pedal.state();
            let is_plain = state.fork.is_none() && state.blocks.iter().all(|b| b.lane == 0);
            is_plain && (1..6).contains(&state.blocks.len())
        });
        roomy.unwrap();
        let drive = models
            .list()
            .iter()
            .find(|m| m.kind == Category::Drive)
            .unwrap();
        let model = drive.choices[0].model;
        let in_order = |pedal: &SimulatedPedal| {
            let mut blocks = pedal.state().blocks;
            blocks.retain(|b| b.part_of.is_none());
            blocks.sort_by_key(|b| b.position);
            blocks
        };
        let first = in_order(&pedal)[0].id;
        let part = |before| NewPart {
            block: None,
            before,
            model,
            cab: None,
        };
        let parts = vec![part(None), part(Some(first))];
        let epoch = pedal.state().epoch;
        let had = in_order(&pedal).len();
        apply(&mut pedal, Command::PutIn { epoch, parts }).unwrap();
        let now = in_order(&pedal);
        assert_eq!(now.len(), had + 2);
        assert_eq!(
            (&now[0].name, &now[had + 1].name),
            (&drive.name, &drive.name)
        );
    }

    #[test]
    fn a_kept_amp_comes_back_with_the_cab_it_had() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
        let models = Arc::new(crate::models::Models::load(&folder).unwrap());
        let mut pedal = SimulatedPedal::with_models(models.clone());
        let mut choices = models.list().iter().flat_map(|m| &m.choices);
        let choice = choices.find(|c| c.cab.is_some()).unwrap();
        let usual = models.new_block(choice.cab.unwrap());
        let cabs = models.list().iter().filter(|m| m.kind == Category::Cab);
        let mut cabs = cabs.flat_map(|m| &m.choices);
        let mut cabs = cabs.by_ref().map(|c| models.new_block(c.model));
        let other = cabs.find(|cab| cab.model != usual.model && !cab.params.is_empty());
        let other = other.unwrap();
        let block = pedal
            .state()
            .blocks
            .iter()
            .find(|b| b.category == Category::Amp)
            .unwrap()
            .id;
        let amp = models.new_block(choice.model);
        let knob = |part: &Block, on_cab, value: f32| {
            let param = &part.params[0];
            Knob {
                id: param.id,
                name: param.name.clone(),
                value,
                on_cab,
            }
        };
        let gone = Knob {
            name: "Gone".into(),
            ..knob(&amp, false, 0.0)
        };
        let mut put = |cab: &str, on_cab: Knob| {
            let command = Command::ChangeBlock {
                epoch: pedal.state().epoch,
                block,
                model: choice.model,
                cab: choice.cab,
                keep: false,
                step: false,
                knobs: vec![gone.clone(), knob(&amp, false, amp.params[0].min), on_cab],
                paired: Some(cab.into()),
            };
            apply(&mut pedal, command).unwrap();
            let blocks = pedal.state().blocks;
            let cab = blocks
                .iter()
                .find(|b| b.part_of == Some(block))
                .unwrap()
                .clone();
            let amp = blocks.into_iter().find(|b| b.id == block).unwrap();
            (amp.params[0].value, cab.model, cab.params[0].value)
        };
        let lowest = other.params[0].min;
        let as_kept = put(other.model.as_deref().unwrap(), knob(&other, true, lowest));
        assert_eq!(as_kept, (amp.params[0].min, other.model.clone(), lowest));
        let without = put("no such cab", knob(&usual, true, usual.params[0].min));
        let as_new = usual.params[0].value;
        assert_eq!(without, (amp.params[0].min, usual.model.clone(), as_new));
    }

    #[test]
    fn stopping_lets_go_of_the_pedal() {
        let released = Arc::new(AtomicBool::new(false));
        let engine = Engine::start(Box::new(Held {
            pedal: SimulatedPedal::new(),
            released: released.clone(),
            is_pressed: Arc::default(),
            has_kept: Arc::default(),
        }));
        let _a_phone = engine.clone();
        engine.stop();
        assert!(released.load(Ordering::Relaxed));
    }

    #[test]
    fn nobody_waits_for_a_backup_after_a_panic() {
        let told =
            broken(r#"{"problem":null,"backups":{"running":40,"restoring":null,"version":3}}"#);
        let told: serde_json::Value = serde_json::from_str(&told).unwrap();
        let over = serde_json::json!({
            "running": null, "restoring": null, "version": 4, "problem": BROKEN, "restored": null
        });
        assert_eq!(told["backups"], over);
        assert!(broken(r#"{"problem":null,"backups":null}"#).contains(r#""backups":null"#));
    }

    /// A mistake in the program must not leave an app that looks well and does nothing.
    #[tokio::test]
    async fn a_panic_is_told_and_known() {
        let engine = Engine::start_with(Box::new(SimulatedPedal::new()), |_| panic!("a mistake"));
        let is_broken = async |engine: &Engine| {
            let wait = tokio::time::timeout(Duration::from_millis(300), engine.broken());
            wait.await.is_ok()
        };
        assert!(!is_broken(&engine).await);
        let moved = Command::MovePreset {
            from: 0,
            to: 1,
            swap: true,
            name: "Glass Morning".into(),
            discard: true,
        };
        let _ = engine.send(moved).unwrap().await;
        assert!(is_broken(&engine).await);
        // The phones stay connected, and say what is wrong.
        assert_eq!(engine.told()["problem"], BROKEN);
        assert!(engine.state.has_changed().is_ok());
        let index = 1;
        let discard = false;
        let refused = engine.send(Command::SelectPreset { index, discard });
        assert_eq!(refused.unwrap().await.unwrap(), Err(BROKEN.into()));
        assert_eq!(engine.export(0).await.unwrap_err(), STOPPED);
        engine.stop();

        let engine = Engine::start(Box::new(SimulatedPedal::new()));
        engine.stop();
        assert!(!is_broken(&engine).await, "it was told to stop");
    }

    #[test]
    fn phones_hear_what_was_done_on_the_pedal_although_nobody_asked_for_anything() {
        let is_pressed = Arc::new(AtomicBool::new(false));
        let engine = Engine::start(Box::new(Held {
            pedal: SimulatedPedal::new(),
            released: Arc::default(),
            is_pressed: is_pressed.clone(),
            has_kept: Arc::default(),
        }));
        assert_eq!(engine.told()["preset"], 0);
        is_pressed.store(true, Ordering::Relaxed);
        let begun = std::time::Instant::now();
        while engine.told()["preset"] != 1 {
            assert!(begun.elapsed().as_secs() < 5, "nobody was told");
            std::thread::sleep(POLL);
        }
        engine.stop();
    }

    #[test]
    fn unsaved_changes_are_only_lost_on_purpose() {
        let mut pedal = SimulatedPedal::new();
        let epoch = pedal.state().epoch;
        apply(&mut pedal, param(epoch, 0, 1.0)).unwrap();
        let switch = |discard| Command::SelectPreset { index: 1, discard };
        assert!(apply(&mut pedal, switch(false)).is_err());
        assert_eq!(pedal.state().preset, 0);
        apply(&mut pedal, switch(true)).unwrap();
        assert_eq!(pedal.state().preset, 1);
        assert!(!pedal.state().edited);
    }

    #[test]
    fn the_saved_version_is_only_listened_to() {
        let mut pedal = SimulatedPedal::new();
        let before = pedal.state();
        let compare = |pedal: &mut SimulatedPedal, saved| {
            let epoch = pedal.state().epoch;
            apply(pedal, Command::Compare { epoch, saved })
        };
        assert!(compare(&mut pedal, true).is_err(), "nothing has changed");
        apply(&mut pedal, param(before.epoch, 0, 1.0)).unwrap();
        let edited = pedal.state();
        compare(&mut pedal, true).unwrap();
        compare(&mut pedal, true).unwrap();
        let state = pedal.state();
        assert_eq!(state.blocks, before.blocks);
        assert!(state.comparing && state.edited, "nothing is lost unasked");
        let epoch = state.epoch;
        for refused in [
            param(epoch, 0, 2.0),
            Command::Undo { epoch },
            Command::Save { epoch },
            Command::SaveAs {
                epoch,
                to: 100,
                name: "Other".into(),
            },
            Command::SetConnected { connected: false },
        ] {
            assert_eq!(apply(&mut pedal, refused), Err(HEARING_SAVED.into()));
        }
        let leave = Command::SelectPreset {
            index: 1,
            discard: false,
        };
        assert!(apply(&mut pedal, leave).is_err());
        apply(&mut pedal, Command::SelectSnapshot { epoch, index: 2 }).unwrap();
        compare(&mut pedal, false).unwrap();
        let state = pedal.state();
        assert_eq!(state.blocks[0].params, edited.blocks[0].params);
        assert!(!state.comparing && state.edited && state.can_undo);
        assert_eq!(state.snapshot, 2, "both are heard in the same one");
        compare(&mut pedal, true).unwrap();
        pedal.select_preset(1).unwrap();
        assert!(!pedal.state().comparing);
    }

    #[test]
    fn a_turned_knob_is_taken_back_at_once() {
        let mut pedal = SimulatedPedal::new();
        let before = pedal.state();
        for value in [1.0, 2.0, 3.0] {
            apply(&mut pedal, param(before.epoch, 0, value)).unwrap();
        }
        assert!(apply(&mut pedal, param(before.epoch, 0, -10.0)).is_err());
        assert!(pedal.state().can_undo && pedal.state().edited);
        let epoch = before.epoch;
        apply(&mut pedal, Command::Undo { epoch }).unwrap();
        let state = pedal.state();
        assert_eq!(state.blocks, before.blocks);
        assert!(!state.can_undo && state.can_redo && !state.edited);
        let late = apply(&mut pedal, param(epoch, 0, 4.0));
        assert!(late.is_err(), "what was on its way does not land on this");
        let epoch = state.epoch;
        apply(&mut pedal, Command::Redo { epoch }).unwrap();
        assert_eq!(pedal.state().blocks[0].params[0].value, 3.0);
        assert!(pedal.state().edited);
    }

    #[test]
    fn importing_over_unsaved_changes_needs_a_yes() {
        let mut pedal = SimulatedPedal::new();
        let epoch = pedal.state().epoch;
        apply(&mut pedal, param(epoch, 0, 1.0)).unwrap();
        let mut refusal = |index, sound, discard| {
            let preset = Incoming {
                index,
                name: "Mine".into(),
                sound,
                notes: vec![],
            };
            import(&mut pedal, vec![preset], discard).unwrap_err()
        };
        let recipe = || Sound::Recipe(Recipe::default());
        assert!(refusal(0, Sound::Empty, false).contains("unsaved changes"));
        assert!(refusal(5, recipe(), false).contains("unsaved changes"));
        // These get as far as the pedal, which is only a pretend one.
        assert!(refusal(0, Sound::Empty, true).contains("real pedal"));
        assert!(refusal(5, recipe(), true).contains("real pedal"));
        assert!(refusal(5, Sound::Empty, false).contains("real pedal"));
    }

    #[test]
    fn tries_are_switched_between_and_undone() {
        let mut pedal = SimulatedPedal::new();
        let mut run = |command: &str| {
            let epoch = pedal.state().epoch;
            let command = command.replace("EPOCH", &epoch.to_string());
            let done = apply(&mut pedal, serde_json::from_str(&command).unwrap());
            (done, pedal.state())
        };
        let keep = r#"{"type":"keep_try","epoch":EPOCH}"#;
        let tempo = |bpm| format!(r#"{{"type":"set_tempo","epoch":EPOCH,"bpm":{bpm}}}"#);
        let hear = |number| format!(r#"{{"type":"hear_try","epoch":EPOCH,"number":{number}}}"#);
        run(keep).0.unwrap();
        for bpm in [101, 102, 103, 104, 105] {
            run(&tempo(bpm)).0.unwrap();
            run(keep).0.unwrap();
        }
        run(&tempo(106)).0.unwrap();
        let (full, state) = run(keep);
        assert_eq!(
            full.unwrap_err(),
            "There are 6 tries already. Delete one first."
        );
        assert_eq!((state.tries.len(), state.trying), (6, None));
        let (done, state) = run(&hear(2));
        done.unwrap();
        assert_eq!(
            (state.tempo, state.trying, state.edited),
            (101.0, Some(2), true)
        );
        let (_, state) = run(&hear(1));
        assert!(!state.edited, "the first one is as it is saved");
        let (_, state) = run(r#"{"type":"undo","epoch":EPOCH}"#);
        assert_eq!(state.tempo, 101.0);
        let (_, state) = run(r#"{"type":"drop_try","epoch":EPOCH,"number":2}"#);
        assert_eq!((state.tries, state.trying), (vec![1, 3, 4, 5, 6], None));
        run(r#"{"type":"drop_try","epoch":EPOCH,"number":6}"#)
            .0
            .unwrap();
        let (_, state) = run(keep);
        assert_eq!(
            state.tries,
            [1, 3, 4, 5, 7],
            "another phone may still show 6"
        );
        assert_eq!(run(&hear(2)).0.unwrap_err(), "That try is no longer there.");
    }

    #[test]
    fn only_changes_that_are_dropped_are_kept() {
        let has_kept = Arc::new(AtomicBool::new(false));
        let mut pedal = Held {
            pedal: SimulatedPedal::new(),
            released: Arc::default(),
            is_pressed: Arc::default(),
            has_kept: has_kept.clone(),
        };
        let load = |discard| Command::SelectPreset { index: 1, discard };
        carry_out(&mut pedal, load(true)).unwrap();
        assert!(!has_kept.load(Ordering::Relaxed), "nothing was changed");
        pedal.set_tempo(99.0).unwrap();
        assert!(carry_out(&mut pedal, load(false)).is_err());
        assert!(!has_kept.load(Ordering::Relaxed), "it still plays");
        carry_out(&mut pedal, load(true)).unwrap();
        assert!(has_kept.load(Ordering::Relaxed));
    }

    #[test]
    fn a_save_meant_for_another_preset_is_refused() {
        let mut pedal = SimulatedPedal::new();
        let old = pedal.state().epoch;
        apply(&mut pedal, param(old, 0, 1.0)).unwrap();
        pedal.select_preset(1).unwrap();
        assert!(apply(&mut pedal, Command::Save { epoch: old }).is_err());
        pedal.select_preset(0).unwrap();
        assert_ne!(pedal.state().blocks[0].params[0].value, 1.0);
    }

    #[test]
    fn a_change_meant_for_another_preset_is_refused() {
        let mut pedal = SimulatedPedal::new();
        let old = pedal.state().epoch;
        pedal.select_preset(1).unwrap();
        let before = (pedal.state(), pedal.presets());
        for late in [
            param(old, 0, 1.0),
            Command::ChangeBlock {
                epoch: old,
                block: 0,
                model: 0,
                cab: None,
                keep: false,
                step: false,
                knobs: vec![],
                paired: None,
            },
            Command::RemoveBlock {
                epoch: old,
                block: 0,
            },
            Command::MoveBlock {
                epoch: old,
                block: 0,
                to: 1,
            },
            Command::SetPaths {
                epoch: old,
                paths: Paths::default(),
            },
            Command::Rename {
                epoch: old,
                name: "Other".into(),
            },
            Command::RenameSnapshot {
                epoch: old,
                index: 0,
                name: "Other".into(),
            },
            Command::CopySnapshot {
                epoch: old,
                from: 0,
                to: 1,
            },
        ] {
            assert!(apply(&mut pedal, late).is_err());
        }
        assert_eq!((pedal.state(), pedal.presets()), before);
    }

    #[test]
    fn only_the_same_knob_on_the_same_preset_is_skipped() {
        assert!(param(1, 0, 1.0).replaced_by(&param(1, 0, 2.0)));
        assert!(!param(1, 0, 1.0).replaced_by(&param(1, 1, 2.0)));
        assert!(!param(1, 0, 1.0).replaced_by(&param(2, 0, 2.0)));
        assert!(!param(1, 0, 1.0).replaced_by(&Command::SelectPreset {
            index: 3,
            discard: false
        }));
    }

    #[test]
    fn nothing_is_accepted_once_it_has_stopped() {
        let engine = Engine::start(Box::new(SimulatedPedal::new()));
        let answer = engine.send(Command::BackUp { full: false }).unwrap();
        assert!(answer.blocking_recv().unwrap().is_err(), "it is pretend");
        engine.stop();
        engine.stop();
        assert!(engine.send(Command::BackUp { full: true }).is_err());
    }

    #[test]
    fn unknown_commands_and_fields_are_refused() {
        for bad in [
            r#"{"type":"erase_everything"}"#,
            r#"{"type":"select_preset"}"#,
            r#"{"type":"select_preset","index":-1}"#,
            r#"{"type":"select_preset","index":1,"extra":true}"#,
            r#"{"type":"restore","backup":"x","parts":["firmware"]}"#,
        ] {
            assert!(serde_json::from_str::<Command>(bad).is_err(), "{bad}");
        }
    }
}
