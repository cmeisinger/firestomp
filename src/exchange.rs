//! Presets and setlists as files, out of the server and in: exporting, and what
//! happens to a file between being sent and being imported.

use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::{Body, to_bytes};
use axum::extract::{Path, Query, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream;
use serde::Deserialize;
use tokio::sync::Semaphore;
use tokio::sync::oneshot::Receiver;

use crate::backup::Kept;
use crate::device::Result;
use crate::engine::Engine;
use crate::files::{self, Incoming, Opened, Sound};
use crate::models::Models;
use crate::responses::{NewResponse, Recording, Side, read_wav, response_name};
use crate::web::{PATIENCE, is_own_page};
use crate::xl::RESPONSES;

/// More than a file with a whole setlist, in bytes.
const LARGEST_FILE: usize = 4 * 1024 * 1024;
/// How many files wait to be imported before the oldest is forgotten.
const FILES_KEPT: usize = 4;
/// The same for sound files, which are small once made ready. As many as the pedal
/// has slots can go on it at once.
const RECORDINGS_KEPT: usize = 2 * RESPONSES as usize;
const AGAIN: &str = "Choose the file again.";
const NO_MODELS: &str = "This needs Line 6's files on the server.";

/// A file somebody sent, by its number.
struct Waiting {
    id: u64,
    /// A single preset does not say where it belongs.
    is_setlist: bool,
    presets: Vec<Incoming>,
}

/// A sound file made ready for the pedal, by its number.
struct Ready {
    id: u64,
    samples: Vec<f32>,
}

/// What a phone asks for: one preset of a file in a slot, or without either, all of a setlist.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Import {
    file: u64,
    #[serde(default)]
    preset: Option<usize>,
    #[serde(default)]
    slot: Option<usize>,
    /// The person agreed to lose unsaved changes.
    #[serde(default)]
    discard: bool,
}

/// What a phone asks for: a sound file it sent before, in a slot.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Install {
    file: u64,
    slot: u8,
    name: String,
}

/// What to use of a sound file.
#[derive(Deserialize)]
struct Use {
    side: Side,
}

/// What the requests here work with.
#[derive(Clone)]
struct Shared {
    engine: Engine,
    models: Option<Arc<Models>>,
    files: Files,
}

/// Exporting, and sending a file to import from.
pub fn router(engine: Engine, models: Option<Arc<Models>>, files: Files) -> Router {
    Router::new()
        .route("/presets/{index}", get(export_preset))
        .route("/setlist", get(export_setlist))
        .route("/files", post(open_file))
        .route("/responses", post(open_response))
        .with_state(Shared {
            engine,
            models,
            files,
        })
}

/// Files somebody sent, until they say which slots they are for.
#[derive(Clone)]
pub struct Files {
    kept: Arc<Mutex<Vec<Waiting>>>,
    /// Sound files made ready for the pedal, by number.
    recordings: Arc<Mutex<Vec<Ready>>>,
    last: Arc<AtomicU64>,
    /// Unpacking one takes memory, so it is one at a time.
    turn: Arc<Semaphore>,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            kept: Arc::default(),
            recordings: Arc::default(),
            last: Arc::default(),
            turn: Arc::new(Semaphore::new(1)),
        }
    }
}

impl Files {
    /// Keep one, and give its number.
    fn keep(&self, is_setlist: bool, presets: Vec<Incoming>) -> u64 {
        let id = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push(Waiting {
            id,
            is_setlist,
            presets,
        });
        if kept.len() > FILES_KEPT {
            kept.remove(0);
        }
        id
    }

    /// Keep a sound file that was made ready, and give its number.
    fn keep_recording(&self, samples: Vec<f32>) -> u64 {
        let id = self.last.fetch_add(1, Ordering::Relaxed) + 1;
        let mut kept = self
            .recordings
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        kept.push(Ready { id, samples });
        if kept.len() > RECORDINGS_KEPT {
            kept.remove(0);
        }
        id
    }

    /// Start writing the impulse responses that a phone asks for.
    pub fn install(&self, engine: &Engine, wanted: Vec<Install>) -> Result<Receiver<Result<()>>> {
        let new = {
            let kept = self
                .recordings
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut new = vec![];
            for Install { file, slot, name } in wanted {
                let found = kept.iter().find(|ready| ready.id == file).ok_or(AGAIN)?;
                new.push(NewResponse {
                    slot,
                    name: response_name(&name)?.into(),
                    samples: found.samples.clone(),
                });
            }
            new
        };
        engine.install(new)
    }

    /// Start writing what a phone asks for.
    pub fn import(&self, engine: &Engine, wanted: &Import) -> Result<Receiver<Result<()>>> {
        engine.import(self.choose(wanted)?, wanted.discard)
    }

    /// The presets to write: one of a file in a slot of its own, or all of them
    /// where the file has them.
    fn choose(&self, wanted: &Import) -> Result<Vec<Incoming>> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let found = kept.iter().find(|waiting| waiting.id == wanted.file);
        let waiting = found.ok_or(AGAIN)?;
        let presets = &waiting.presets;
        match (wanted.preset, wanted.slot) {
            (Some(preset), Some(slot)) => {
                let chosen = presets
                    .get(preset)
                    .filter(|p| !matches!(p.sound, Sound::Empty));
                let chosen = chosen.ok_or("That file does not have that preset.")?;
                Ok(vec![Incoming {
                    index: slot,
                    ..chosen.clone()
                }])
            }
            (None, None) if waiting.is_setlist => Ok(presets.clone()),
            // It would replace the first preset on the pedal.
            (None, None) => Err("Choose a slot for that preset.".into()),
            _ => Err("That request was not understood.".into()),
        }
    }
}

/// What to answer a phone that asked for something it cannot have.
fn refusal(status: StatusCode, problem: &str) -> Response {
    (status, Json(serde_json::json!({ "problem": problem }))).into_response()
}

/// A preset as a file.
async fn export_preset(State(shared): State<Shared>, Path(index): Path<usize>) -> Response {
    let Some(models) = shared.models else {
        return refusal(StatusCode::CONFLICT, NO_MODELS);
    };
    let kept = shared.engine.export(index).await;
    match kept.and_then(|kept| files::preset_file(&kept, &models)) {
        Ok(file) => file_answer(Body::from(file)),
        Err(problem) => refusal(StatusCode::CONFLICT, &problem),
    }
}

/// How far reading the setlist is.
struct Reading {
    engine: Engine,
    models: Arc<Models>,
    slots: Vec<Kept>,
    count: usize,
    done: bool,
}

/// Every preset as one file. Reading them takes longer than a connection may be
/// silent, so a space is sent for each one, which such a file can start with.
/// It is too late then for a status, so a problem takes the place of the file.
async fn export_setlist(State(shared): State<Shared>) -> Response {
    let Some(models) = shared.models else {
        return refusal(StatusCode::CONFLICT, NO_MODELS);
    };
    let count = {
        let presets = shared.engine.presets.borrow();
        let listed: serde_json::Value = serde_json::from_str(&presets).unwrap_or_default();
        listed["presets"].as_array().map_or(0, Vec::len)
    };
    let reading = Reading {
        engine: shared.engine,
        models,
        slots: vec![],
        count,
        done: false,
    };
    let parts = stream::unfold(reading, |mut reading| async move {
        if reading.done {
            return None;
        }
        let part = if reading.slots.len() < reading.count {
            reading
                .engine
                .export(reading.slots.len())
                .await
                .map(|kept| {
                    reading.slots.push(kept);
                    " ".to_string()
                })
        } else {
            reading.done = true;
            files::setlist_file(&reading.slots, &reading.models)
        };
        let part = part.unwrap_or_else(|problem| {
            reading.done = true;
            serde_json::json!({ "problem": problem }).to_string()
        });
        Some((Ok::<_, Infallible>(part), reading))
    });
    file_answer(Body::from_stream(parts))
}

/// A file to keep, not to look at. It is read anew each time.
fn file_answer(file: Body) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream"),
        (header::CONTENT_DISPOSITION, "attachment"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    (headers, file).into_response()
}

/// Take in a file that this app's own page sends, and read it. One at a time.
async fn take_in<T: Send + 'static>(
    files: &Files,
    request: Request,
    read: impl FnOnce(&[u8]) -> Result<T> + Send + 'static,
) -> std::result::Result<Result<T>, Response> {
    let (parts, body) = request.into_parts();
    if !is_own_page(&parts.headers) {
        return Err(StatusCode::FORBIDDEN.into_response());
    }
    let Ok(turn) = files.turn.clone().try_acquire_owned() else {
        let words = "Another file is being read. Try again.";
        return Err(refusal(StatusCode::TOO_MANY_REQUESTS, words));
    };
    let Ok(Ok(bytes)) = tokio::time::timeout(PATIENCE, to_bytes(body, LARGEST_FILE)).await else {
        let words = "That file is too large, or did not arrive in full.";
        return Err(refusal(StatusCode::PAYLOAD_TOO_LARGE, words));
    };
    // Reading goes on if the sender hangs up, and its turn is over only after that.
    let read = tokio::task::spawn_blocking(move || {
        let _turn = turn;
        read(&bytes)
    });
    let read = read.await;
    Ok(read.unwrap_or_else(|_| Err("That file could not be read.".into())))
}

/// Take in a sound file, and make it ready for the pedal. Nothing is written yet.
async fn open_response(
    State(shared): State<Shared>,
    Query(Use { side }): Query<Use>,
    request: Request,
) -> Response {
    let read = take_in(&shared.files, request, move |bytes| read_wav(bytes, side));
    match read.await {
        Ok(Ok(Recording { samples, is_stereo })) => {
            let id = shared.files.keep_recording(samples);
            Json(serde_json::json!({ "id": id, "is_stereo": is_stereo })).into_response()
        }
        Ok(Err(problem)) => refusal(StatusCode::UNPROCESSABLE_ENTITY, &problem),
        Err(refused) => refused,
    }
}

/// Take in a file, and say what is in it. Nothing is written yet.
async fn open_file(State(shared): State<Shared>, request: Request) -> Response {
    if !is_own_page(request.headers()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(models) = shared.models else {
        return refusal(StatusCode::CONFLICT, NO_MODELS);
    };
    let read = take_in(&shared.files, request, move |bytes| {
        let opened = files::open(bytes, &models)?;
        let previews: Vec<_> = opened.presets.iter().map(|p| p.preview(&models)).collect();
        Ok((opened, previews))
    });
    let read = match read.await {
        Ok(read) => read,
        Err(refused) => return refused,
    };
    match read {
        Ok((opened, previews)) => {
            let Opened {
                name,
                is_setlist,
                presets,
            } = opened;
            let id = shared.files.keep(is_setlist, presets);
            Json(serde_json::json!({
                "id": id, "name": name, "is_setlist": is_setlist, "presets": previews
            }))
            .into_response()
        }
        Err(problem) => refusal(StatusCode::UNPROCESSABLE_ENTITY, &problem),
    }
}
