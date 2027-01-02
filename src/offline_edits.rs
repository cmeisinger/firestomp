//! Edits that a phone made without the server, on their way into the pedal's slots, one at a time.
//!
//! docs/api-offline.md says what is asked and answered. `pedal/sending.rs` does the work on the pedal.

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};

use crate::backup::Library;
use crate::device::Result;
use crate::engine::Engine;
use crate::fingerprint::fingerprint;
use crate::models::Models;
use crate::pedal::{Description, from_phone, like, may_be_another};
use crate::web::{in_the_back, is_own_page};
use crate::xl::PRESETS;

/// More than two descriptions of the largest preset, in bytes.
const LARGEST: usize = 1024 * 1024;
/// How long the name that a phone gives an edit can be.
const LONGEST_ID: usize = 100;

/// An edit that a phone sends.
#[derive(Debug, Clone, Deserialize)]
pub struct Edit {
    /// The phone's own name for this version of it, by which a repetition is known.
    pub id: String,
    pub slot: usize,
    pub what: What,
    /// Of what the slot had when the edit began. `None` if nobody knows.
    #[serde(default)]
    pub fingerprint: Option<String>,
    /// What the slot had then. Only needed without a fingerprint.
    #[serde(default, deserialize_with = "from_phone")]
    pub base: Option<Description>,
    /// Of the preset that it is a copy of, if it is one.
    #[serde(default)]
    pub copied_from: Option<String>,
    /// What it is to have. Not needed to delete.
    #[serde(default, deserialize_with = "from_phone")]
    pub stored: Option<Description>,
    /// The fingerprint of what somebody agreed to replace.
    #[serde(default)]
    pub replace: Option<String>,
    /// Somebody agreed that the preset that plays is loaded again.
    #[serde(default)]
    pub even_playing: bool,
    /// It is to go into a blank slot, and nowhere else.
    #[serde(default)]
    pub only_if_blank: bool,
    /// Somebody agreed that the pedal builds it, which can be heard.
    #[serde(default)]
    pub even_building: bool,
    /// Nothing is to be built or written. Somebody only wants to know whether it could be.
    #[serde(default)]
    pub only_check: bool,
    /// The pedal may build it, as no backup has such a preset. Only this server says so.
    #[serde(skip)]
    pub may_build: bool,
}

impl Edit {
    /// What it is remembered by once it is done. A phone that gives another edit the same name must not hear that this
    /// one is done.
    pub fn mark(&self) -> String {
        let all = format!(
            "{} {:?} {:?} {:?}",
            self.slot, self.what, self.copied_from, self.stored
        );
        fingerprint(&self.id, Some(all.as_bytes()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Change,
    Delete,
}

/// What became of an edit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    /// The slot has it. Only then may a phone forget it.
    Done {
        fingerprint: String,
        /// When, by this computer's clock, in seconds since 1970. A backup that began later has it.
        at: i64,
        words: String,
    },
    /// Nothing speaks against it. Only if it was to be checked.
    Ready { words: String },
    /// Nothing was written, and somebody has to decide.
    Ask { why: Why, now: There, words: String },
    /// Not now. The same can be sent again later.
    Wait { words: String },
    /// Nothing was written, and sending it again does not help.
    Refused { words: String },
    /// It was written, but did not come out right.
    Failed { words: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The slot does not have what the edit began from.
    Changed,
    /// The edit does not say what it began from.
    Unknown,
    /// The preset is playing, and would be loaded again.
    Playing,
    /// The slot was to be blank.
    Taken,
    /// The pedal has to build it, as it has other blocks.
    Building,
}

/// What a slot has now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct There {
    pub name: String,
    pub fingerprint: String,
    pub is_blank: bool,
    /// The one other slot that has what the edit began from, if there is exactly one.
    pub moved_to: Option<usize>,
}

/// What came of trying it with the bytes at hand.
#[derive(Debug)]
pub enum Tried {
    Answered(Answer),
    /// Nothing was written, as other blocks are wanted than there are. It may be a copy of another preset.
    OtherBlocks(Answer),
}

/// The bytes that a slot had. The inner `None` is an empty slot.
pub type Held = Option<Vec<u8>>;

/// Somebody started the server with the option to take offline edits. It is not switched on for everybody yet.
#[derive(Debug, Clone, Copy)]
pub struct Allowed {
    /// Also those with other blocks, which the pedal has to build.
    pub blocks: bool,
}

#[derive(Clone)]
struct Shared {
    engine: Engine,
    models: Option<Arc<Models>>,
    library: Option<Library>,
}

pub fn router(engine: Engine, models: Option<Arc<Models>>, library: Option<Library>) -> Router {
    Router::new()
        .route("/offline-edits", get(takes).post(send))
        .route("/offline-edits/values", post(as_text))
        .layer(DefaultBodyLimit::max(LARGEST))
        .with_state(Shared {
            engine,
            models,
            library,
        })
}

/// Say whether edits are taken at all, so that the page does not offer it in vain.
async fn takes(
    State(shared): State<Shared>,
    allowed: Option<Extension<Allowed>>,
) -> Json<serde_json::Value> {
    let can = shared.models.is_some() && shared.library.is_some();
    let allowed = allowed.filter(|_| can);
    let blocks = allowed.as_ref().is_some_and(|allowed| allowed.blocks);
    Json(serde_json::json!({ "takes": allowed.is_some(), "blocks": blocks }))
}

/// A value of a knob, by Line 6's id of the model and the number of the knob.
type Turned = (String, u32, f32);

/// How the pedal writes these values. Only the server knows that, and a phone can set them without it.
/// `null` stands for what nobody knows.
async fn as_text(
    State(shared): State<Shared>,
    headers: HeaderMap,
    Json(turned): Json<Vec<Turned>>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let models = shared.models.as_deref();
    let text = |(model, param, value): Turned| models?.text(&model, param, value);
    Json(turned.into_iter().map(text).collect::<Vec<_>>()).into_response()
}

/// Take one edit, and say what became of it.
async fn send(
    State(shared): State<Shared>,
    allowed: Option<Extension<Allowed>>,
    headers: HeaderMap,
    Json(edit): Json<Edit>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if edit.slot >= PRESETS || edit.id.is_empty() || edit.id.len() > LONGEST_ID {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let Some(Extension(Allowed { blocks })) = allowed else {
        let words = "Changes that were made offline cannot be sent to the pedal yet.".into();
        return Json(Answer::Refused { words }).into_response();
    };
    let answer = put(shared, edit, blocks).await;
    Json(answer.unwrap_or_else(|words| Answer::Wait { words })).into_response()
}

/// Put it in its slot. Old versions are looked up here, so that the pedal does not wait for the disk.
async fn put(shared: Shared, mut edit: Edit, blocks: bool) -> Result<Answer> {
    let Shared {
        engine,
        models,
        library,
    } = shared;
    let (Some(models), Some(library)) = (models, library) else {
        let words = "This server cannot take changes that were made offline.".into();
        return Ok(Answer::Refused { words });
    };
    if edit.what == What::Change && edit.copied_from.is_none() {
        let (library, edit, models) = (library.clone(), edit.clone(), models.clone());
        let is_unsure = move || {
            // What is done stays done, whatever the backups have by now.
            let is_sent = library.sent(&edit.mark()).is_some();
            Ok(!is_sent && may_be_another(&library, &edit, &models))
        };
        if in_the_back(is_unsure).await? {
            let words =
                "This may be a copy of another preset, and the phone did not say so.".into();
            return Ok(Answer::Refused { words });
        }
    }
    // The slot may not have what the edit began from any more, and somebody agreed to that.
    let is_elsewhere = edit.replace.is_some() || edit.only_if_blank;
    let began = edit.fingerprint.as_ref().filter(|_| is_elsewhere);
    let began = match edit.copied_from.as_ref().or(began) {
        Some(wanted) if edit.what == What::Change => {
            let (library, wanted, slot) = (library.clone(), wanted.clone(), edit.slot);
            in_the_back(move || Ok(library.with_fingerprint(&wanted, slot))).await?
        }
        _ => None,
    };
    let answer = match engine.send_edit(edit.clone(), began.clone()).await? {
        Tried::Answered(answer) => return Ok(answer),
        Tried::OtherBlocks(answer) => answer,
    };
    let Some(stored) = edit.stored.clone() else {
        return Ok(answer);
    };
    let found = in_the_back(move || Ok(like(&library, &stored, &models))).await?;
    let bytes = match found {
        Some(copied) => Some(Some(copied)),
        None if blocks => {
            edit.may_build = true;
            began
        }
        None => return Ok(answer),
    };
    match engine.send_edit(edit, bytes).await? {
        Tried::Answered(answer) | Tried::OtherBlocks(answer) => Ok(answer),
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;

    use super::*;
    use crate::sim::SimulatedPedal;

    /// A real pedal gets nothing by accident, before somebody has tried it on purpose.
    #[tokio::test]
    async fn it_is_off_unless_somebody_wants_it() {
        let ask = async |allowed| {
            let shared = Shared {
                engine: Engine::start(Box::new(SimulatedPedal::new())),
                models: None,
                library: None,
            };
            let edit = serde_json::json!({ "id": "a", "slot": 1, "what": "delete" });
            let edit = Json(serde_json::from_value(edit).unwrap());
            let headers = [("x-firewalker".parse().unwrap(), "1".parse().unwrap())];
            let headers = headers.into_iter().collect();
            let answer = send(State(shared), allowed, headers, edit).await;
            let words = to_bytes(answer.into_body(), LARGEST).await.unwrap();
            String::from_utf8(words.to_vec()).unwrap()
        };
        assert!(ask(None).await.contains("to the pedal yet"));
        assert!(
            ask(Some(Extension(Allowed { blocks: false })))
                .await
                .contains("This server")
        );
    }

    /// The same words as in a preset that the server describes.
    #[tokio::test]
    async fn values_are_written_as_on_the_pedal() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data");
        let models = Arc::new(Models::load(&folder).unwrap());
        let ask = async |models, mark: &[(&str, &str)]| {
            let shared = Shared {
                engine: Engine::start(Box::new(SimulatedPedal::new())),
                models,
                library: None,
            };
            let turned = serde_json::json!([
                ["HD2_AmpWhoWatt100", 0, 0.75],
                ["HD2_AmpWhoWatt100", 999, 0.75],
                ["Nobody knows it", 0, 1e30],
            ]);
            let turned = Json(serde_json::from_value(turned).unwrap());
            let headers = mark
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()));
            let answer = as_text(State(shared), headers.collect(), turned).await;
            let status = answer.status();
            let words = to_bytes(answer.into_body(), LARGEST).await.unwrap();
            (status, String::from_utf8(words.to_vec()).unwrap())
        };
        let own = [("x-firewalker", "1")];
        let (_, words) = ask(Some(models.clone()), &own).await;
        assert_eq!(words, r#"["7.5",null,null]"#);
        assert_eq!(ask(None, &own).await.1, "[null,null,null]");
        let elsewhere = [("origin", "http://evil.example")];
        let (status, _) = ask(Some(models), &elsewhere).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
}
