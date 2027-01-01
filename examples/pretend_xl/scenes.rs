//! What can be done to the pretend pedal, to the server and to the phones from outside, to see how a program copes.

use std::mem::replace;
use std::sync::{Arc, Weak};

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use firewalker::device::{is_unnamed, slot_label};
use firewalker::fingerprint::fingerprint;
use hx_proto::msgpack::Value;
use hx_proto::rpc::key;
use serde::{Deserialize, Serialize};

use crate::fake::{PRESETS, Xl, fixture, models};
use crate::phones::Way;
use crate::stage::Stage;

/// A knob was turned on the pedal, and a preset was saved there, as it announces them.
const KNOB: i64 = 30;
const SAVED: i64 = 5;

/// How much of its range a knob is turned by. It takes many turns until it is back where it was.
const TURN: f32 = 0.37;

/// The scenes, as `{"do": "change", "slot": 0}`. docs/developing.md says what each one is for.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Scene {
    Change { slot: usize },
    Rename { slot: usize, name: String },
    Clear { slot: usize },
    Swap { slot: usize, with: usize },
    Fill,
    Edit,
    Rewrite,
    Unplug,
    UnplugWhileWriting,
    Plug,
    Cut,
    CutAfterWriting,
    Mute,
    Reconnect,
    Restart,
    RestartAfterWriting,
    Reset,
}

/// What the pedal really has, whatever the server knows of it.
#[derive(Serialize)]
struct Real {
    playing: usize,
    slots: Vec<Slot>,
    is_plugged_in: bool,
    is_running: bool,
    way: Way,
    /// The scene that waits for the next preset to be written.
    waiting: Option<&'static str>,
}

#[derive(Serialize)]
struct Slot {
    name: String,
    fingerprint: String,
}

/// Where the scenes are asked for.
pub fn controls(stage: Arc<Stage>) -> Router {
    Router::new()
        .route("/", get(look).post(play))
        .with_state(stage)
}

async fn look(State(stage): State<Arc<Stage>>) -> Json<Real> {
    let xl = stage.xl();
    let xl = xl.lock().unwrap();
    let slots = xl.stored.iter().map(|(name, preset)| Slot {
        name: name.clone(),
        fingerprint: fingerprint(name, preset.as_deref()),
    });
    Json(Real {
        playing: xl.playing,
        slots: slots.collect(),
        is_plugged_in: !xl.unplugged,
        is_running: stage.phones.has_server(),
        way: stage.phones.way(),
        waiting: xl.meanwhile.as_ref().map(|(name, _)| *name),
    })
}

/// Play a scene. It is over when this answers, except for those that wait for a preset to be written.
async fn play(
    State(stage): State<Arc<Stage>>,
    Json(scene): Json<Scene>,
) -> Result<StatusCode, (StatusCode, String)> {
    match scene {
        Scene::Restart => stage.restart().await,
        Scene::Reset => stage.reset().await,
        Scene::Cut => stage.phones.set_way(Way::Cut),
        Scene::Mute => stage.phones.set_way(Way::Mute),
        Scene::Reconnect => stage.phones.set_way(Way::Open),
        Scene::CutAfterWriting => {
            let stage = Arc::downgrade(&stage);
            after_writing(&stage.clone(), "cut_after_writing", move |_| {
                if let Some(stage) = stage.upgrade() {
                    stage.phones.set_way(Way::Cut);
                }
            });
        }
        Scene::RestartAfterWriting => restart_after_writing(&stage),
        at_the_pedal => {
            let xl = stage.xl();
            let done = at_pedal(&mut xl.lock().unwrap(), at_the_pedal);
            done.map_err(|problem| (StatusCode::CONFLICT, problem.into()))?;
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Do this right after the next preset was written to a slot, before the pedal says so.
fn after_writing(
    stage: &Weak<Stage>,
    name: &'static str,
    act: impl FnOnce(&mut Xl) + Send + 'static,
) {
    if let Some(stage) = stage.upgrade() {
        stage.xl().lock().unwrap().meanwhile = Some((name, Box::new(act)));
    }
}

fn restart_after_writing(stage: &Arc<Stage>) {
    let (weak, runtime) = (Arc::downgrade(stage), tokio::runtime::Handle::current());
    after_writing(&weak.clone(), "restart_after_writing", move |_| {
        let Some(stage) = weak.upgrade() else { return };
        // No answer gets out from here on. The rest waits for the thread that this is on.
        stage.phones.lead_to(None);
        runtime.spawn(async move { stage.restart().await });
    });
}

/// What somebody does at the pedal, or to its cable.
fn at_pedal(xl: &mut Xl, scene: Scene) -> Result<(), &'static str> {
    let is_slot = |slot: usize| {
        (slot < PRESETS)
            .then_some(slot)
            .ok_or("There is no such slot.")
    };
    match scene {
        Scene::Change { slot } => change(xl, is_slot(slot)?)?,
        Scene::Rename { slot, name } => xl.stored[is_slot(slot)?].0 = name,
        Scene::Clear { slot } => xl.stored[is_slot(slot)?] = ("New Preset".into(), None),
        Scene::Swap { slot, with } => {
            let (slot, with) = (is_slot(slot)?, is_slot(with)?);
            xl.stored.swap(slot, with);
            // What plays goes along with its preset.
            if xl.playing == slot {
                xl.playing = with;
            } else if xl.playing == with {
                xl.playing = slot;
            }
        }
        Scene::Fill => {
            for (index, (name, preset)) in xl.stored.iter_mut().enumerate() {
                if preset.is_none() {
                    *preset = Some(fixture("bypassed"));
                    if is_unnamed(name) {
                        *name = format!("Full {}", slot_label(index));
                    }
                }
            }
        }
        Scene::Edit => {
            turn_a_knob(xl)?;
            xl.announce(KNOB);
        }
        Scene::Rewrite => {
            let act = |xl: &mut Xl| {
                let (_, asked) = xl.requests.last().expect("it was just asked to write");
                let slot = asked.get(key::PRESET_INDEX).and_then(Value::as_i64);
                // One without a knob stays as it was sent.
                let _ = change(xl, slot.expect("it says where") as usize);
            };
            xl.meanwhile = Some(("rewrite", Box::new(act)));
        }
        Scene::Unplug => xl.unplugged = true,
        Scene::UnplugWhileWriting => {
            let act = |xl: &mut Xl| xl.unplugged = true;
            xl.meanwhile = Some(("unplug_while_writing", Box::new(act)));
        }
        Scene::Plug => xl.unplugged = false,
        _ => unreachable!("the others are not about the pedal"),
    }
    Ok(())
}

/// Store the preset of a slot with another value for one of its knobs. The pedal only speaks of it if that preset is
/// playing without changes, as it then was saved there.
fn change(xl: &mut Xl, slot: usize) -> Result<(), &'static str> {
    let before = xl.stored[slot].1.clone().ok_or("That slot is blank.")?;
    let playing = replace(&mut xl.buffer, before.clone());
    let turned = turn_a_knob(xl);
    let after = replace(&mut xl.buffer, playing);
    turned?;
    if slot == xl.playing && xl.buffer == before {
        xl.buffer.clone_from(&after);
        xl.announce(KNOB);
        xl.announce(SAVED);
    }
    xl.stored[slot].1 = Some(after);
    Ok(())
}

/// Turn the first knob there is in what plays.
fn turn_a_knob(xl: &mut Xl) -> Result<(), &'static str> {
    let models = models();
    let sound = xl.sound();
    let knobs = sound.slots.iter().enumerate().find_map(|(place, slot)| {
        let params = models.new_block(slot.model?).params;
        params.into_iter().find_map(|param| {
            let now = *slot.values.get(param.id as usize)?;
            (param.options.is_empty() && param.max > param.min).then_some((place, param, now))
        })
    });
    let (place, param, now) = knobs.ok_or("Nothing in that preset has a knob.")?;
    let range = param.max - param.min;
    let share = ((now - param.min) / range + TURN) % 1.0;
    let value = Value::F32(param.min + share * range);
    xl.turn(place, false, param.id as usize, value);
    Ok(())
}
