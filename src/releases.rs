//! Newer versions of the app itself, and whether what is installed is as it should be.
//!
//! The app may not change its own program. On a Raspberry Pi it only leaves a wish in a file. `pi/update.py`, which
//! runs beside it as root, decides for itself what may be installed and writes down what came of it.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::Extension;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::engine::Engine;
use crate::web::is_own_page;

/// By the number of the project on GitHub, which stays the same if the project gets another name.
const NEWEST: &str = "https://api.github.com/repositories/1514092640/releases/latest";
/// What `pi/install.sh` puts there. Without it, this is no Pi or an older installation.
const HELPER: &str = "/usr/local/lib/firewalker/update.py";
/// Where `pi/update.py` writes what came of a wish, and where it looks for one.
const TOLD: &str = "/run/firewalker-update";
const WISH: &str = "/run/firewalker/update";

/// How long an answer is good for. GitHub answers only so often in an hour.
const FRESH: Duration = Duration::from_hours(1);
/// The same if somebody tapped to look now. Often enough for them, and not too often for GitHub.
const ASKED: Duration = Duration::from_mins(5);
/// The same for a failure, so that trying again soon makes sense.
const FAILED: Duration = Duration::from_mins(1);
/// More of what is new than anybody reads on a phone.
const LONGEST_NOTES: usize = 6000;
/// The helper gives up by then, in seconds.
const TOO_LONG: u64 = 55 * 60;
/// So long after a check nobody needs another one, and a wish is taken much sooner.
const PAUSE: u64 = 10;

/// A version that was published.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Release {
    /// Such as `1.2.0`.
    version: String,
    /// What is new, as its page has it.
    notes: String,
    page: String,
    is_newer: bool,
}

/// What phones ask for.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
enum Wish {
    /// Look now whether there is a newer version.
    Look,
    Install {
        version: String,
    },
    /// Compare the installed files with their checksums.
    Check,
}

/// Gets GitHub's answer about the newest release, or says what is wrong.
type Fetch = Arc<dyn Fn() -> Result<String, String> + Send + Sync>;
/// What came of looking, for as long as that is worth knowing.
type Known = Option<(Instant, Result<Release, String>)>;

/// Where things are on this computer.
#[derive(Clone)]
pub struct Places {
    pub helper: PathBuf,
    pub told: PathBuf,
    pub wish: PathBuf,
}

#[derive(Clone)]
pub struct Releases {
    fetch: Fetch,
    known: Arc<Mutex<Known>>,
    places: Places,
    engine: Engine,
    /// Whether opening the settings is enough to look for a newer version.
    looks_by_itself: bool,
    may_install: bool,
}

impl Releases {
    /// As GitHub has them, for the installation on this computer.
    pub fn online(engine: Engine, looks_by_itself: bool, may_install: bool) -> Self {
        let places = Places {
            helper: HELPER.into(),
            told: TOLD.into(),
            wish: WISH.into(),
        };
        Self {
            looks_by_itself,
            may_install,
            ..Self::from(engine, places, download)
        }
    }

    /// The same, with all of that somewhere else. Tests have their own.
    pub fn from(
        engine: Engine,
        places: Places,
        fetch: impl Fn() -> Result<String, String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            fetch: Arc::new(fetch),
            known: Arc::default(),
            places,
            engine,
            looks_by_itself: true,
            may_install: true,
        }
    }

    /// The newest release. However many phones ask, GitHub is asked once. What is known already is good for so long,
    /// and a failure for `failed`.
    async fn look(&self, good: Duration, failed: Duration) -> Result<Release, String> {
        let mut known = self.known.lock().await;
        if let Some((when, answer)) = &*known
            && when.elapsed() < if answer.is_ok() { good } else { failed }
        {
            return answer.clone();
        }
        let fetch = self.fetch.clone();
        let answer = tokio::task::spawn_blocking(move || fetch()).await;
        let answer = answer.unwrap_or_else(|_| Err("Looking for a newer version failed.".into()));
        let answer = answer.and_then(|text| {
            read(&text, env!("CARGO_PKG_VERSION"))
                .ok_or_else(|| "GitHub's answer makes no sense to this version.".into())
        });
        *known = Some((Instant::now(), answer.clone()));
        answer
    }

    /// What is known without waiting for GitHub.
    fn status(&self) -> Value {
        // Somebody else may be looking right now.
        let newest = self.known.try_lock().ok();
        let newest = newest.and_then(|known| known.as_ref()?.1.clone().ok());
        let mut work = self.told("status");
        let began = work["at"].as_u64().unwrap_or_default();
        if work["state"] == "working" && now().saturating_sub(began) > TOO_LONG {
            work["state"] = "failed".into();
            work["words"] = "The update was cut off. Try again.".into();
        }
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "build": env!("FIREWALKER_BUILD"),
            "newest": newest,
            "can_check": self.places.helper.exists(),
            "can_install": self.may_install && self.places.helper.exists(),
            "work": work,
            "check": self.told("check"),
        })
    }

    /// What the helper wrote there, or `null`.
    fn told(&self, name: &str) -> Value {
        let text = std::fs::read_to_string(self.places.told.join(name)).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Whether the helper wrote this a moment ago. A Raspberry Pi's clock can be wrong until the network corrects it,
    /// so a time that is still far ahead is not a moment ago either.
    fn is_just_done(&self, name: &str) -> bool {
        let at = self.told(name)["at"].as_u64().unwrap_or_default();
        now().abs_diff(at) < PAUSE
    }

    /// Do what a phone wants, or have it done. Installing takes a minute or two, and phones are cut off by it.
    async fn ask(&self, wish: Wish) -> Result<(), String> {
        let words = match wish {
            Wish::Look => return self.look(ASKED, FAILED).await.map(|_| ()),
            _ if !self.places.helper.exists() => {
                return Err(
                    "This only works on a Raspberry Pi with the ready-made package.".into(),
                );
            }
            Wish::Check => "check".to_owned(),
            Wish::Install { .. } if !self.may_install => {
                return Err("This server only lets you look.".into());
            }
            Wish::Install { version } => {
                if self.look(FRESH, FAILED).await?.version != version {
                    return Err("There is a newer version by now. Look again.".into());
                }
                let backups = &self.engine.told()["backups"];
                if !backups["running"].is_null() || !backups["restoring"].is_null() {
                    return Err("Presets are being copied. Wait until that is done.".into());
                }
                format!("update {version}")
            }
        };
        if self.status()["work"]["state"] == "working" {
            return Err("An update is being installed.".into());
        }
        if words == "check" && self.is_just_done("check") {
            return Err("The files were checked just now.".into());
        }
        // Too many wishes in a row, and systemd would no longer look for one.
        if self.is_just_done("status") {
            return Err("The last update has only just ended. Try again in a moment.".into());
        }
        // One must not take the place of another. If nobody took it for long, it is worth another try.
        let waiting = std::fs::symlink_metadata(&self.places.wish).and_then(|wish| wish.modified());
        let age = waiting.ok().and_then(|since| since.elapsed().ok());
        if age.is_some_and(|age| age.as_secs() < PAUSE) {
            return Err("The Pi is still busy with the last thing. Try again.".into());
        }
        leave(&self.places.wish, &words)
            .map_err(|error| format!("The Pi could not be asked for that: {error}"))
    }
}

/// Seconds since 1970, as the helper writes them.
fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs()
}

/// All of it is there at once, as the helper looks as soon as there is something.
fn leave(path: &Path, words: &str) -> std::io::Result<()> {
    let new = path.with_extension("new");
    std::fs::write(&new, format!("{words}\n"))?;
    std::fs::rename(new, path)
}

/// A version to compare, such as `[1, 10, 0]`.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Result<Vec<u32>, _> = version.split('.').map(str::parse).collect();
    parts.ok()?.try_into().ok()
}

/// What GitHub says about its newest release, compared with the version that this is.
fn read(answer: &str, ours: &str) -> Option<Release> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let tag = answer["tag_name"].as_str()?;
    let version = tag.strip_prefix('v')?;
    let is_newer = numbers(version)? > numbers(ours)?;
    let notes = answer["body"].as_str().unwrap_or_default();
    Some(Release {
        version: version.into(),
        notes: notes.chars().take(LONGEST_NOTES).collect(),
        page: format!("https://github.com/cmeisinger/firewalker/releases/tag/{tag}"),
        is_newer,
    })
}

/// Ask GitHub with curl, which Windows and Raspberry Pi OS come with.
fn download() -> Result<String, String> {
    let output = Command::new("curl")
        .args(["-q", "--silent", "--fail", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-time", "20", "--max-filesize", "4000000", NEWEST])
        .output()
        .map_err(|_| "The server needs the program curl to look for a newer version.")?;
    if !output.status.success() {
        return Err(
            "GitHub could not be reached. Is the server online? Try again in a minute.".into(),
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What phones ask and tell.
pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new().route("/update", get(status).post(change))
}

async fn status(releases: Option<Extension<Releases>>) -> Response {
    let Some(Extension(releases)) = releases else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if releases.looks_by_itself {
        let to_look = releases.clone();
        // The next time somebody asks, it is known.
        tokio::spawn(async move { to_look.look(FRESH, FRESH).await });
    }
    Json(releases.status()).into_response()
}

async fn change(
    releases: Option<Extension<Releases>>,
    headers: HeaderMap,
    Json(wish): Json<Wish>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(Extension(releases)) = releases else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match releases.ask(wish).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(problem) => {
            let problem = Json(serde_json::json!({ "problem": problem }));
            (StatusCode::UNPROCESSABLE_ENTITY, problem).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_tap_asks_again_after_five_minutes_and_the_page_after_an_hour() {
        let engine = Engine::start(Box::new(crate::sim::SimulatedPedal::new()));
        let nowhere = Places {
            helper: "nowhere".into(),
            told: "nowhere".into(),
            wish: "nowhere".into(),
        };
        let asked = Arc::new(std::sync::atomic::AtomicU32::new(1));
        let count = asked.clone();
        let releases = Releases::from(engine, nowhere, move || {
            let number = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            Ok(format!(r#"{{"tag_name": "v99.0.{number}"}}"#))
        });
        let known = releases.known.clone();
        let later = async |minutes| {
            let mut known = known.lock().await;
            let time = &mut known.as_mut().unwrap().0;
            *time = time.checked_sub(Duration::from_mins(minutes)).unwrap();
        };
        let version = async |good, failed| releases.look(good, failed).await.unwrap().version;
        assert_eq!(version(ASKED, FAILED).await, "99.0.1");
        assert_eq!(version(ASKED, FAILED).await, "99.0.1", "just now");
        later(6).await;
        assert_eq!(version(FRESH, FRESH).await, "99.0.1", "nobody tapped");
        assert!(releases.ask(Wish::Look).await.is_ok());
        assert_eq!(version(FRESH, FRESH).await, "99.0.2");
        later(61).await;
        assert_eq!(version(FRESH, FRESH).await, "99.0.3");
    }

    #[test]
    fn a_release_is_compared_by_its_numbers() {
        let newest = |tag: &str| {
            let answer = serde_json::json!({ "tag_name": tag, "body": "New", "html_url": "http://evil.example" });
            read(&answer.to_string(), "1.9.0")
        };
        let release = newest("v1.10.0").unwrap();
        assert!(release.is_newer && release.notes == "New");
        assert!(
            release.page.ends_with("/firewalker/releases/tag/v1.10.0"),
            "{}",
            release.page
        );
        assert!(!newest("v1.9.0").unwrap().is_newer);
        assert!(!newest("v1.8.9").unwrap().is_newer);
        for wrong in [
            "1.10.0",
            "v1.10",
            "v1.10.0.1",
            "v1.10.0-beta",
            "v1.10.0/../x",
            "",
        ] {
            assert_eq!(newest(wrong), None, "{wrong}");
        }
        assert_eq!(read("<html>Sorry</html>", "1.0.0"), None);
    }
}
