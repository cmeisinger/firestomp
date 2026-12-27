//! Takes in songs from phones, in pieces: a whole one would be too much at once for what is in front of this server.

use std::fs::OpenOptions;
use std::path::PathBuf;
use std::time::Duration;

use axum::body::{Bytes, to_bytes};
use axum::extract::{Path, Request};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use serde::Deserialize;

use crate::web::is_own_page;

use super::{Piece, Tracks, lock, sound};

/// The largest piece, in bytes. The app sends pieces of this size.
const LARGEST_PIECE: usize = 1024 * 1024;
/// How long one may take on weak Wi-Fi, before the app sends it again.
const PATIENCE: Duration = Duration::from_secs(30);
/// How often to look whether a song has been checked.
const LOOK: Duration = Duration::from_millis(100);
/// How many times, before the app has to ask again.
const LOOKS: usize = 20;

const BROKEN: &str = "The server could not do that. Try again.";

pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/tracks", post(begin))
        .route("/tracks/{id}/{at}", post(take))
}

/// What to answer when something cannot be done.
fn refusal(status: StatusCode, problem: &str) -> Response {
    (status, Json(serde_json::json!({ "problem": problem }))).into_response()
}

fn cannot(problem: &str) -> Response {
    refusal(StatusCode::UNPROCESSABLE_ENTITY, problem)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Announced {
    name: String,
    /// In bytes.
    size: u64,
}

/// A song is about to come. Answers with its ID.
async fn begin(
    tracks: Option<Extension<Tracks>>,
    headers: HeaderMap,
    Json(song): Json<Announced>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(Extension(tracks)) = tracks else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let begun = in_the_back(move || lock(&tracks.inner.shelf).begin(&song.name, song.size));
    match begun.await {
        Ok(id) => Json(serde_json::json!({ "id": id })).into_response(),
        Err(problem) => cannot(&problem),
    }
}

/// Take in a piece that belongs at this place. Answers with the place of the next one, or that it is done.
async fn take(
    tracks: Option<Extension<Tracks>>,
    Path((id, at)): Path<(String, u64)>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    if !is_own_page(&parts.headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(Extension(tracks)) = tracks else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let bytes = match tokio::time::timeout(PATIENCE, to_bytes(body, LARGEST_PIECE)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            let words = "A part of the track did not arrive in full.";
            return refusal(StatusCode::PAYLOAD_TOO_LARGE, words);
        }
        // Without a problem in it, so the app tries again.
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    let mut taken = put(&tracks, &id, at, bytes.clone()).await;
    for _ in 0..LOOKS {
        if taken != Ok(Piece::Checking) {
            break;
        }
        tokio::time::sleep(LOOK).await;
        taken = put(&tracks, &id, at, bytes.clone()).await;
    }
    match taken {
        Ok(Piece::Done) => Json(serde_json::json!({ "is_done": true })).into_response(),
        // The app asks again. Waiting here for a long song would look as if the phone was gone.
        Ok(Piece::Checking | Piece::Last(_)) => {
            Json(serde_json::json!({ "is_checking": true })).into_response()
        }
        Ok(Piece::More(at)) => Json(serde_json::json!({ "at": at })).into_response(),
        Err(problem) => cannot(&problem),
    }
}

/// Put a piece where it belongs, and begin to check the song if that was the last one. This goes on if the
/// phone hangs up, or the song would wait forever for somebody to check it.
async fn put(tracks: &Tracks, id: &str, at: u64, bytes: Bytes) -> Result<Piece, String> {
    let (tracks, id) = (tracks.clone(), id.to_string());
    let work = tokio::spawn(async move {
        let (inner, name) = (tracks.inner.clone(), id.clone());
        let taken = in_the_back(move || lock(&inner.shelf).take(&name, at, &bytes)).await?;
        Ok(match taken {
            Piece::Last(file) => {
                tokio::spawn(finish(tracks, id, file));
                Piece::Checking
            }
            other => other,
        })
    });
    work.await.unwrap_or_else(|_| Err(BROKEN.into()))
}

/// Check a whole song, and put it in the list or refuse it.
async fn finish(tracks: Tracks, id: String, file: PathBuf) {
    let inner = tracks.inner.clone();
    let Ok(_turn) = inner.checking.acquire().await else {
        return;
    };
    let (checked, name) = (inner.clone(), id.clone());
    let result = in_the_back(move || {
        // All of it is listened to, to know whether it can be played and how long it is.
        let reader = checked.reader.as_deref();
        let samples = sound::length(reader, &file, &checked.is_stopping)?;
        // Losing power must not leave a song in the list of which only a part was written.
        let _ = OpenOptions::new()
            .append(true)
            .open(&file)
            .and_then(|file| file.sync_all());
        lock(&checked.shelf).finish(&name, samples)
    });
    match result.await {
        Ok(()) => inner.tell_list(),
        Err(problem) => lock(&inner.shelf).refuse(&id, &problem),
    }
}

/// Do what takes a while without holding up every phone.
async fn in_the_back<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or_else(|_| Err(BROKEN.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::Turn;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_is_checked_even_if_the_phone_is_gone() {
        let tracks = Tracks::pretend(Turn::default(), true, None).unwrap();
        let song = Bytes::from(sound::tests::tone(48_000, 1.0, 440.0));
        let size = song.len() as u64;
        let id = lock(&tracks.inner.shelf).begin("Blues", size).unwrap();
        // It hangs up while the server is busy with something else.
        let (shelf, wait) = (tracks.inner.clone(), Duration::from_millis(300));
        let busy = std::thread::spawn(move || {
            let _shelf = lock(&shelf.shelf);
            std::thread::sleep(wait);
        });
        tokio::time::sleep(wait / 6).await;
        let sent = tokio::time::timeout(wait / 6, put(&tracks, &id, 0, song.clone())).await;
        assert!(sent.is_err());
        busy.join().unwrap();
        let mut taken = Ok(Piece::Checking);
        for _ in 0..100 {
            tokio::time::sleep(LOOK).await;
            taken = put(&tracks, &id, size, Bytes::new()).await;
            if taken != Ok(Piece::Checking) && taken != Ok(Piece::More(0)) {
                break;
            }
        }
        assert_eq!(taken, Ok(Piece::Done));
        tracks.stop();
    }
}
