//! Which Wi-Fi the Raspberry Pi is on: the one at home, or its own for playing somewhere else. On its own, it can
//! also join another one, for the internet.
//!
//! The app may not change any of that itself. It only leaves a wish in a file. `pi/wifi.sh`, which runs beside it as
//! root, does the rest and writes down how things are.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::Extension;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, routing::get};
use serde::{Deserialize, Serialize};

use crate::web::is_own_page;

/// Where `pi/wifi.sh` writes how things are and what is near, and where it looks for a wish.
const STATUS: &str = "/run/firewalker-wifi/status";
const NEAR: &str = "/run/firewalker-wifi/networks";
const WISH: &str = "/run/firewalker/wifi";

const CANNOT: &str = "This server cannot change its Wi-Fi.";

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    Home,
    Own,
}

/// What phones ask for.
#[derive(Clone, Deserialize)]
#[serde(tag = "to", rename_all = "snake_case")]
pub enum Wish {
    Home,
    Own,
    /// Join this one too, while on its own.
    Join {
        name: String,
        #[serde(default)]
        password: String,
    },
    Leave,
    /// Look again which networks are near.
    Look,
}

/// How to get into a network.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Lock {
    Open,
    Password,
    /// Something that this cannot do, such as a name and a password.
    Other,
}

/// A network that the Pi can hear.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Near {
    name: String,
    /// From 0 to 100.
    signal: u8,
    lock: Lock,
}

/// How things are, for the phones.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    /// `None` while it changes, or if it is on neither.
    now: Option<Network>,
    /// What the two are called. Without a name for its own, it has none, or is no Pi.
    home: Option<String>,
    own: Option<String>,
    /// It is doing what it was asked.
    busy: bool,
    /// It was told to go home, but could not.
    no_home: bool,
    /// What it joined besides its own, and what it could not join.
    joined: Option<String>,
    /// Its address in the network that it joined.
    address: Option<String>,
    failed: Option<String>,
    /// Only told while it is on its own.
    near: Vec<Near>,
}

#[derive(Clone)]
pub enum Wifi {
    OfThePi {
        status: PathBuf,
        near: PathBuf,
        wish: PathBuf,
    },
    /// Changes nothing, for trying out the app.
    Pretend(Arc<Mutex<Status>>),
}

impl Wifi {
    pub fn of_the_pi() -> Self {
        Self::OfThePi {
            status: STATUS.into(),
            near: NEAR.into(),
            wish: WISH.into(),
        }
    }

    pub fn pretend() -> Self {
        Self::Pretend(Arc::new(Mutex::new(Status {
            now: Some(Network::Home),
            home: Some("Home".into()),
            own: Some("Firewalker".into()),
            near: read_near("82\tpsk\tThe Rehearsal Room\n55\topen\tCafe\n30\tother\tOffice\n"),
            ..Status::default()
        })))
    }

    fn status(&self) -> Status {
        let mut now = match self {
            Self::OfThePi { status, near, .. } => {
                let text = |path| std::fs::read_to_string(path).unwrap_or_default();
                Status {
                    near: read_near(&text(near)),
                    ..read(&text(status))
                }
            }
            Self::Pretend(now) => now.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        };
        if now.now != Some(Network::Own) {
            now.near.clear();
        }
        now
    }

    /// Ask for something. It takes some seconds, and phones may be cut off by it.
    fn ask(&self, wish: &Wish) -> Result<(), String> {
        let now = self.status();
        if now.own.is_none() {
            return Err(CANNOT.into());
        }
        if let Wish::Join { name, password } = wish {
            check(&now, name, password)?;
        }
        match self {
            Self::OfThePi { wish: path, .. } => leave_wish(path, wish)
                .map_err(|error| format!("The Pi could not be told to change its Wi-Fi: {error}")),
            Self::Pretend(now) => {
                pretend(
                    &mut now.lock().unwrap_or_else(PoisonError::into_inner),
                    wish,
                );
                Ok(())
            }
        }
    }
}

/// Whether the Pi can try to join it. What is wrong is said without the password.
fn check(now: &Status, name: &str, password: &str) -> Result<(), String> {
    if now.now != Some(Network::Own) {
        return Err("The Pi has to be on its own Wi-Fi for that.".into());
    }
    let Some(near) = now.near.iter().find(|near| near.name == name) else {
        return Err(format!("{name} is not there any more. Look again."));
    };
    let is_plain = password.bytes().all(|byte| (b' '..=b'~').contains(&byte));
    match near.lock {
        Lock::Open => Ok(()),
        Lock::Password if is_plain && (8..=63).contains(&password.len()) => Ok(()),
        Lock::Password => {
            Err("A Wi-Fi password has 8 to 63 letters, numbers and signs, without accents.".into())
        }
        Lock::Other => Err(format!(
            "{name} needs more than a password, which the Pi cannot give."
        )),
    }
}

/// Do as if it was done. This password is wrong everywhere.
fn pretend(now: &mut Status, wish: &Wish) {
    match wish {
        Wish::Home => (now.now, now.joined, now.address) = (Some(Network::Home), None, None),
        Wish::Own => now.now = Some(Network::Own),
        Wish::Join { name, password } if password == "password" => now.failed = Some(name.clone()),
        Wish::Join { name, .. } => {
            (now.joined, now.failed) = (Some(name.clone()), None);
            now.address = Some("192.0.2.17".into());
        }
        Wish::Leave => (now.joined, now.address) = (None, None),
        Wish::Look => {}
    }
}

/// Take in what `pi/wifi.sh` wrote: one thing in each line, such as `home=Our network`.
fn read(text: &str) -> Status {
    let value = |name: &str| {
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        lines
            .find(|(key, value)| *key == name && !value.is_empty())
            .map(|(_, value)| value.to_owned())
    };
    Status {
        now: match value("now").as_deref() {
            Some("home") => Some(Network::Home),
            Some("own") => Some(Network::Own),
            _ => None,
        },
        home: value("home"),
        own: value("own"),
        busy: value("busy").is_some(),
        no_home: value("no_home").is_some(),
        joined: value("joined"),
        address: value("address"),
        failed: value("failed"),
        near: vec![],
    }
}

/// The networks near: signal, lock and name, with a tab between them. Leaves out what it cannot write as a wish.
fn read_near(text: &str) -> Vec<Near> {
    let networks = text.lines().filter_map(|line| {
        let mut parts = line.splitn(3, '\t');
        let (signal, lock, name) = (parts.next()?, parts.next()?, parts.next()?);
        let is_plain = !name.is_empty() && !name.chars().any(char::is_control);
        is_plain.then_some(Near {
            name: name.into(),
            signal: signal.parse().ok()?,
            lock: match lock {
                "open" => Lock::Open,
                "psk" | "sae" => Lock::Password,
                _ => Lock::Other,
            },
        })
    });
    networks.collect()
}

/// The time makes it another wish than the last one, even for the same network.
fn leave_wish(path: &Path, wish: &Wish) -> io::Result<()> {
    let (word, more) = match wish {
        Wish::Home => ("home", String::new()),
        Wish::Own => ("own", String::new()),
        Wish::Join { name, password } => ("join", format!("{name}\n{password}\n")),
        Wish::Leave => ("leave", String::new()),
        Wish::Look => ("look", String::new()),
    };
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = time.unwrap_or_default().as_millis();
    let new = path.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // Nobody else on the computer should read a password there.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(&new)?
        .write_all(format!("{word} {time}\n{more}").as_bytes())?;
    std::fs::rename(new, path)
}

/// What phones ask and tell. Without a `Wifi` in the app, as in most tests, it cannot be changed.
pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new().route("/wifi", get(status).post(change))
}

async fn status(wifi: Option<Extension<Wifi>>) -> Json<Status> {
    Json(wifi.map_or_else(Status::default, |Extension(wifi)| wifi.status()))
}

async fn change(
    wifi: Option<Extension<Wifi>>,
    headers: HeaderMap,
    Json(wish): Json<Wish>,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let done = match wifi {
        Some(Extension(wifi)) => wifi.ask(&wish),
        None => Err(CANNOT.into()),
    };
    match done {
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

    #[test]
    fn what_the_pi_wrote_is_understood() {
        let status = read(
            "now=own\nhome=a=b c\nown=Firewalker\nno_home=yes\njoined=X\naddress=10.0.0.9\nfailed=Y\n",
        );
        assert_eq!(status.now, Some(Network::Own));
        assert_eq!(status.home.as_deref(), Some("a=b c"));
        assert_eq!(status.own.as_deref(), Some("Firewalker"));
        assert_eq!(status.joined.as_deref(), Some("X"));
        assert_eq!(status.address.as_deref(), Some("10.0.0.9"));
        assert_eq!(status.failed.as_deref(), Some("Y"));
        assert!(status.no_home && !status.busy);
        assert!(read("now=own\nbusy=yes\n").busy);
        assert_eq!(read("now=changing\nhome=\nnonsense"), Status::default());
        assert_eq!(read("now=home\n").now, Some(Network::Home));
    }

    #[test]
    fn networks_near_are_understood() {
        let near =
            read_near("82\tpsk\tA b\n40\tsae\tC\n7\topen\tD\n9\teap\tE\nx\topen\tF\n9\topen\t\nG");
        let found: Vec<_> = near
            .iter()
            .map(|n| (n.name.as_str(), n.signal, n.lock))
            .collect();
        let wanted = [
            ("A b", 82, Lock::Password),
            ("C", 40, Lock::Password),
            ("D", 7, Lock::Open),
            ("E", 9, Lock::Other),
        ];
        assert_eq!(found, wanted);
    }

    #[test]
    fn only_what_can_work_is_tried() {
        let wifi = Wifi::pretend();
        let join = |name: &str, password: &str| {
            let (name, password) = (name.into(), password.into());
            wifi.ask(&Wish::Join { name, password })
        };
        assert!(join("Cafe", "").is_err(), "it is at home");
        wifi.ask(&Wish::Own).unwrap();
        assert!(join("Somewhere else", "12345678").is_err());
        assert!(join("Office", "12345678").is_err());
        for wrong in [
            "",
            "1234567",
            "12345678\nown 5",
            "pässwörter",
            &"x".repeat(64),
        ] {
            let problem = join("The Rehearsal Room", wrong).unwrap_err();
            assert!(wrong.is_empty() || !problem.contains(wrong));
        }
        join("The Rehearsal Room", "password").unwrap();
        assert_eq!(wifi.status().failed.as_deref(), Some("The Rehearsal Room"));
        join("The Rehearsal Room", "12345678").unwrap();
        join("Cafe", "").unwrap();
        assert_eq!(wifi.status().joined.as_deref(), Some("Cafe"));
        wifi.ask(&Wish::Leave).unwrap();
        assert_eq!(wifi.status().joined, None);
    }

    #[test]
    fn a_wish_is_left_where_the_pi_looks() {
        let folder = std::env::temp_dir().join(format!("firewalker-wifi-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let [status, near, wish] = ["status", "networks", "wifi"].map(|name| folder.join(name));
        let wifi = Wifi::OfThePi {
            status: status.clone(),
            near: near.clone(),
            wish: wish.clone(),
        };
        assert_eq!(wifi.ask(&Wish::Own), Err(CANNOT.into()));
        assert!(!wish.exists());
        std::fs::write(&status, "now=own\nown=Firewalker\n").unwrap();
        std::fs::write(&near, "50\tpsk\tCafe\n").unwrap();
        let join = Wish::Join {
            name: "Cafe".into(),
            password: "12345678".into(),
        };
        let wishes = [
            (Wish::Own, "own ", 1),
            (Wish::Home, "home ", 1),
            (Wish::Leave, "leave ", 1),
            (Wish::Look, "look ", 1),
            (join, "join ", 3),
        ];
        for (what, word, lines) in wishes {
            wifi.ask(&what).unwrap();
            let left = std::fs::read_to_string(&wish).unwrap();
            assert!(
                left.starts_with(word) && left.lines().count() == lines,
                "{word}"
            );
        }
        assert!(
            std::fs::read_to_string(&wish)
                .unwrap()
                .ends_with("\nCafe\n12345678\n")
        );
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(wifi.ask(&Wish::Own).is_err());
    }
}
