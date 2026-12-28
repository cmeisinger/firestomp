//! Takes in Line 6's files from somebody's own HX Edit, while there are none here. A page in the browser of the
//! computer with HX Edit sends them, so that nobody needs a terminal for it. Nothing here is fetched from the internet.
//!
//! Everybody in the network can reach this. So it only takes files while the app cannot run without them, only the
//! kinds that are needed, and never puts them where the app looks before all of them are here and can be read.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::body::to_bytes;
use axum::extract::{self, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::log;
use crate::models::Models;
use crate::web::is_own_page;

/// The folder with them, beside `real-names.json`.
pub const FOLDER: &str = "line6-data";

/// The files with names of their own. Besides them, there are `*.models` and pictures.
const SINGLE: [&str; 3] = ["HX_ModelCatalog.json", "HelixControls.json", "Helix.sym"];
const PICTURES: &str = "icons_models/";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

/// HX Edit 3.8 has about 450 of them with 18 MB together, and the largest has 0.6 MB.
const MOST_FILES: usize = 2000;
const MOST_BYTES: u64 = 64 * 1024 * 1024;
/// The largest that HX Edit has is about half of it. nginx in front lets more through.
const LARGEST_FILE: u64 = 1024 * 1024;
const LONGEST_NAME: usize = 100;
/// The list of them, in bytes.
const LONGEST_LIST: usize = 512 * 1024;

/// How long one file may take on weak Wi-Fi, before the page sends it again.
const PATIENCE: Duration = Duration::from_secs(30);
/// How long somebody may send nothing before another one can begin.
const GIVEN_UP: Duration = Duration::from_secs(40);

const AGAIN: &str = "The copying was interrupted. Begin again.";
const BROKEN: &str = "The server could not do that. Try again.";

/// What came of asking.
#[derive(Debug, PartialEq)]
pub enum Came {
    /// The files are where they belong.
    Files,
    /// Somebody wants to look around with a pretend pedal first.
    Pretend,
}

/// One file that is about to come.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Announced {
    /// As it is in HX Edit's folder, such as `amp.models` or `icons_models/amp.png`.
    name: String,
    /// In bytes.
    size: u64,
}

/// What the page sends first.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    /// Somebody said yes to using them only for themselves.
    agreed: bool,
    /// The number of a copy that the same page gave up on. Nobody else's is in the way for long, and this not at all.
    #[serde(default)]
    instead_of: Option<u64>,
    files: Vec<Announced>,
}

/// Files that are on their way.
struct Copying {
    id: u64,
    files: Vec<Announced>,
    /// By their place in the list.
    arrived: HashSet<usize>,
    last_heard: Instant,
}

/// Where the files are handed in.
#[derive(Clone)]
pub struct Desk(Arc<Mutex<Inner>>);

struct Inner {
    folder: PathBuf,
    problem: Option<String>,
    copying: Option<Copying>,
    last: u64,
    /// Gone once there is an answer. Then nothing more is taken in.
    tell: Option<oneshot::Sender<Came>>,
}

impl Desk {
    /// The files will go to this `folder`. `problem` is what is wrong with the one that is there, if there is one.
    pub fn new(folder: PathBuf, problem: Option<String>) -> (Self, oneshot::Receiver<Came>) {
        let (tell, answer) = oneshot::channel();
        // From a copy that the power went out on.
        let _ = fs::remove_dir_all(partial(&folder));
        let inner = Inner {
            folder,
            problem,
            copying: None,
            // Not from 0: a page that is still open from before a restart must not have the number of another copy.
            last: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            tell: Some(tell),
        };
        (Self(Arc::new(Mutex::new(inner))), answer)
    }

    /// Do what takes a while without holding up everybody else.
    async fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Inner) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let inner = self.0.clone();
        let done = tokio::task::spawn_blocking(move || {
            work(&mut inner.lock().unwrap_or_else(PoisonError::into_inner))
        });
        done.await.unwrap_or_else(|_| Err(BROKEN.into()))
    }
}

/// Where the files wait until all of them are here. The app never looks there.
fn partial(folder: &Path) -> PathBuf {
    folder.with_extension("partial")
}

impl Inner {
    /// Get ready for these files. Gives the number of this copy.
    fn begin(&mut self, wanted: Wanted) -> Result<u64, String> {
        if self.tell.is_none() {
            return Err("The files are here already.".into());
        }
        if !wanted.agreed {
            return Err("This needs your yes to using the files only for yourself.".into());
        }
        check_list(&wanted.files)?;
        let is_busy = |other: &Copying| {
            Some(other.id) != wanted.instead_of && other.last_heard.elapsed() < GIVEN_UP
        };
        if self.copying.as_ref().is_some_and(is_busy) {
            return Err("Somebody is copying them already. Try again in a minute.".into());
        }
        let partial = partial(&self.folder);
        clear(&partial)
            .and_then(|()| fs::create_dir_all(partial.join(PICTURES)))
            .map_err(|error| cannot_write(&error))?;
        self.last += 1;
        self.copying = Some(Copying {
            id: self.last,
            files: wanted.files,
            arrived: HashSet::new(),
            last_heard: Instant::now(),
        });
        Ok(self.last)
    }

    /// The copy with this number, if it is still the one that counts.
    fn copying(&mut self, id: u64) -> Result<&mut Copying, String> {
        let copying = self.copying.as_mut().filter(|copying| copying.id == id);
        let copying = copying.ok_or(AGAIN)?;
        copying.last_heard = Instant::now();
        Ok(copying)
    }

    /// Keep one of the files. The same one can come twice, if the page did not hear that it arrived.
    fn take(&mut self, id: u64, number: usize, bytes: &[u8]) -> Result<(), String> {
        let partial = partial(&self.folder);
        let copying = self.copying(id)?;
        let Announced { name, size } = copying.files.get(number).ok_or(AGAIN)?;
        if bytes.len() as u64 != *size {
            return Err(format!("{name} did not arrive in full."));
        }
        if name.starts_with(PICTURES) && !is_whole_picture(bytes) {
            return Err(format!(
                "The picture {name} is damaged. Install HX Edit again, and copy the files from there."
            ));
        }
        fs::write(partial.join(name), bytes).map_err(|error| cannot_write(&error))?;
        copying.arrived.insert(number);
        Ok(())
    }

    /// Put the files where the app looks for them, if all of them are here and can be read.
    fn finish(&mut self, id: u64) -> Result<(), String> {
        if self.tell.is_none() {
            return Ok(()); // asked again, because the first answer got lost
        }
        let copying = self.copying(id)?;
        if copying.arrived.len() < copying.files.len() {
            return Err("Some of the files did not arrive. Begin again.".into());
        }
        // Whatever comes now, the next one begins anew.
        self.copying = None;
        let partial = partial(&self.folder);
        let put = check_whole(&partial).and_then(|()| {
            write_out(&partial)
                .and_then(|()| replace(&partial, &self.folder))
                .map_err(|error| cannot_write(&error))
        });
        if put.is_err() {
            let _ = fs::remove_dir_all(&partial);
        }
        put?;
        self.answer(Came::Files);
        Ok(())
    }

    fn answer(&mut self, came: Came) {
        if let Some(tell) = self.tell.take() {
            let _ = tell.send(came);
        }
    }
}

fn cannot_write(error: &io::Error) -> String {
    format!("The server could not keep the files: {error}")
}

/// Remove a folder, if it is there.
fn clear(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Whether these can be the files of an HX Edit, before any of them is sent.
fn check_list(files: &[Announced]) -> Result<(), String> {
    if let Some(other) = files.iter().find(|file| !is_needed(&file.name)) {
        return Err(format!("{} is not one of the files needed.", other.name));
    }
    let names: HashSet<_> = files.iter().map(|f| f.name.to_ascii_lowercase()).collect();
    if names.len() < files.len() {
        return Err("A file is in the list twice.".into());
    }
    let is_there = |name: &&str| files.iter().any(|file| file.name == *name);
    let mut needed = SINGLE.iter().chain(&["amp.models"]);
    if let Some(missing) = needed.find(|name| !is_there(name)) {
        return Err(format!(
            "{missing} is not in that folder. Choose the one from HX Edit."
        ));
    }
    if !files.iter().any(|file| file.name.starts_with(PICTURES)) {
        return Err("The folder icons_models with the pictures is missing.".into());
    }
    let sizes = || files.iter().map(|file| file.size);
    let is_sum_fine = sizes().try_fold(0, u64::checked_add) <= Some(MOST_BYTES);
    if files.len() > MOST_FILES || !is_sum_fine || sizes().any(|size| size > LARGEST_FILE) {
        return Err("That is more than HX Edit has.".into());
    }
    Ok(())
}

/// Whether the app uses a file of this name. The name is also safe: it leads to no other folder.
fn is_needed(name: &str) -> bool {
    let is_plain = |name: &str, ending: &str| {
        let is_fine = |byte| (b' '..=b'~').contains(&byte) && !br#"/\:*?"<>|"#.contains(&byte);
        name.len() <= LONGEST_NAME
            && name.len() > ending.len()
            && name.ends_with(ending)
            && !name.starts_with('.')
            && name.bytes().all(is_fine)
    };
    match name.strip_prefix(PICTURES) {
        Some(picture) => is_plain(picture, ".png"),
        None => SINGLE.contains(&name) || is_plain(name, ".models"),
    }
}

/// Whether a PNG goes on until its end mark. It is made of pieces, each with its length first, then its kind, its
/// contents and four more bytes.
fn is_whole_picture(bytes: &[u8]) -> bool {
    let mut rest = bytes.strip_prefix(PNG);
    while let Some((length, more)) = rest.and_then(<[u8]>::split_first_chunk) {
        let length = u32::from_be_bytes(*length) as usize;
        let after = more.get(4..).and_then(|more| more.get(length..)?.get(4..));
        if more.starts_with(b"IEND") {
            return after.is_some();
        }
        rest = after;
    }
    false
}

/// Read all of it, as the app will.
fn check_whole(folder: &Path) -> Result<(), String> {
    let models = Models::load(folder).map_err(|error| {
        log::warn(format_args!(
            "The files that were copied are no use: {error}"
        ));
        format!("The files are not used. {}", error.in_words())
    })?;
    if models.list().is_empty() {
        return Err("There are no amps and effects in these files, so they are not used.".into());
    }
    Ok(())
}

/// Get everything onto the card. Losing power right after this must not leave empty files under the right name.
/// One by one, hundreds of files would take a card very long.
fn write_out(folder: &Path) -> io::Result<()> {
    if Command::new("sync").status().is_ok_and(|s| s.success()) {
        return Ok(());
    }
    // Such as on Windows.
    for place in [folder.to_path_buf(), folder.join(PICTURES)] {
        for entry in fs::read_dir(place)? {
            let path = entry?.path();
            if path.is_file() {
                fs::OpenOptions::new().append(true).open(path)?.sync_all()?;
            }
        }
    }
    Ok(())
}

/// Put the new folder in the place of the other, which could not be used.
fn replace(new: &Path, folder: &Path) -> io::Result<()> {
    let old = folder.with_extension("old");
    // Also if it is a link that leads nowhere.
    if fs::symlink_metadata(folder).is_ok() {
        clear(&old)?;
        fs::rename(folder, &old)?;
    }
    fs::rename(new, folder)?;
    // What install.sh put there belongs to root. Then that removes it, too.
    let _ = fs::remove_dir_all(old);
    Ok(())
}

/// What the page asks and sends.
pub fn router(desk: Desk) -> Router {
    Router::new()
        .route("/line6", get(status).post(begin))
        .route("/line6/pretend", post(pretend))
        .route("/line6/{id}/{number}", post(take))
        .route("/line6/{id}/done", post(finish))
        .with_state(desk)
}

/// What the page has to know.
#[derive(Serialize)]
struct Status {
    /// What is wrong with the files that are there, if there are any.
    problem: Option<String>,
}

fn refusal(status: StatusCode, problem: &str) -> Response {
    (status, Json(serde_json::json!({ "problem": problem }))).into_response()
}

/// Nothing to say if it worked, or what went wrong.
fn answer(done: Result<(), String>) -> Response {
    match done {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(problem) => refusal(StatusCode::UNPROCESSABLE_ENTITY, &problem),
    }
}

async fn status(State(desk): State<Desk>) -> Response {
    let problem = desk.work(|inner| Ok(inner.problem.clone())).await;
    Json(Status {
        problem: problem.unwrap_or_default(),
    })
    .into_response()
}

async fn begin(State(desk): State<Desk>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if !is_own_page(&parts.headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let list = tokio::time::timeout(PATIENCE, to_bytes(body, LONGEST_LIST)).await;
    let wanted = match list {
        Ok(Ok(list)) => serde_json::from_slice(&list).ok(),
        _ => None,
    };
    let Some(wanted) = wanted else {
        return refusal(StatusCode::BAD_REQUEST, "That request was not understood.");
    };
    match desk.work(|inner| inner.begin(wanted)).await {
        Ok(id) => Json(serde_json::json!({ "id": id })).into_response(),
        Err(problem) => answer(Err(problem)),
    }
}

async fn take(
    State(desk): State<Desk>,
    extract::Path((id, number)): extract::Path<(u64, usize)>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    if !is_own_page(&parts.headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    // So that nobody can send megabytes before hearing that nobody wants them.
    if let Err(problem) = desk.work(move |inner| inner.copying(id).map(|_| ())).await {
        return answer(Err(problem));
    }
    let bytes = match tokio::time::timeout(PATIENCE, to_bytes(body, LARGEST_FILE as usize)).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => {
            let words = "A file did not arrive in full.";
            return refusal(StatusCode::PAYLOAD_TOO_LARGE, words);
        }
        // Without a problem in it, so the page tries again.
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    answer(desk.work(move |inner| inner.take(id, number, &bytes)).await)
}

async fn finish(
    State(desk): State<Desk>,
    extract::Path(id): extract::Path<u64>,
    headers: HeaderMap,
) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    answer(desk.work(move |inner| inner.finish(id)).await)
}

async fn pretend(State(desk): State<Desk>, headers: HeaderMap) -> Response {
    if !is_own_page(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let done = desk.work(|inner| {
        inner.answer(Came::Pretend);
        Ok(())
    });
    answer(done.await)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own, with what the app has beside Line 6's files. It is removed in the end.
    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let home =
                std::env::temp_dir().join(format!("firewalker-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&home);
            fs::create_dir_all(&home).unwrap();
            for file in ["real-names.json", "option-notes.json", "gear-notes.json"] {
                fs::copy(here().join(file), home.join(file)).unwrap();
            }
            Self(home)
        }

        fn files(&self) -> PathBuf {
            self.0.join(FOLDER)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn here() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
    }

    /// The practice set, as if it came from an HX Edit.
    fn sample() -> Vec<(String, Vec<u8>)> {
        let top = here().join("sample-data");
        let mut found = vec![];
        for (place, before) in [(top.clone(), ""), (top.join(PICTURES), PICTURES)] {
            for entry in fs::read_dir(place).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{before}{}", entry.file_name().to_str().unwrap());
                if is_needed(&name) {
                    found.push((name, fs::read(entry.path()).unwrap()));
                }
            }
        }
        found
    }

    fn announced(files: &[(String, Vec<u8>)]) -> Wanted {
        let files = files.iter().map(|(name, bytes)| Announced {
            name: name.clone(),
            size: bytes.len() as u64,
        });
        Wanted {
            agreed: true,
            instead_of: None,
            files: files.collect(),
        }
    }

    /// Send all of these, and say what came of it.
    fn send(desk: &Desk, files: &[(String, Vec<u8>)]) -> Result<(), String> {
        let mut inner = desk.0.lock().unwrap();
        let id = inner.begin(announced(files))?;
        for (number, (_, bytes)) in files.iter().enumerate() {
            inner.take(id, number, bytes)?;
        }
        inner.finish(id)
    }

    #[test]
    fn only_what_the_app_uses_is_taken() {
        for fine in [
            "HX_ModelCatalog.json",
            "Helix.sym",
            "pitch-synth.models",
            "icons_models/A_b-1 (2)%.png",
        ] {
            assert!(is_needed(fine), "{fine}");
        }
        for bad in [
            "",
            ".models",
            ".png",
            "amp.models/",
            "../amp.models",
            "x/amp.models",
            "x\\amp.models",
            "C:amp.models",
            "/amp.models",
            "amp.models\0",
            "amp\n.models",
            "icons_models/",
            "icons_models/.png",
            "icons_models/../amp.png",
            "icons_models/x/a.png",
            "icons_models/a.svg",
            "icons_models/amp.models",
            "PRACTICE-SET",
            "passcode.txt",
            "HX Edit.exe",
        ] {
            assert!(!is_needed(bad), "{bad}");
        }
        assert!(!is_needed(&format!("{}.models", "a".repeat(LONGEST_NAME))));
    }

    #[test]
    fn a_whole_set_is_put_in_its_place() {
        let home = Home::new("whole");
        let (desk, mut answer) = Desk::new(home.files(), None);
        send(&desk, &sample()).unwrap();
        assert_eq!(answer.try_recv(), Ok(Came::Files));
        for (name, bytes) in sample() {
            assert_eq!(fs::read(home.files().join(&name)).unwrap(), bytes, "{name}");
        }
        assert!(!partial(&home.files()).exists());
        let problem = send(&desk, &sample()).unwrap_err();
        assert!(problem.contains("already"), "and then no more: {problem}");
    }

    /// Why the app would not read these, which only the log says.
    fn reason(home: &Home, files: &[(String, Vec<u8>)]) -> String {
        let folder = home.0.join("looked-at");
        fs::create_dir_all(folder.join(PICTURES)).unwrap();
        for (name, bytes) in files {
            fs::write(folder.join(name), bytes).unwrap();
        }
        Models::load(&folder).err().unwrap().to_string()
    }

    #[test]
    fn a_picture_is_taken_only_if_its_end_is_there() {
        let pictures = sample().into_iter().filter(|f| f.0.starts_with(PICTURES));
        for (name, bytes) in pictures {
            assert!(is_whole_picture(&bytes), "{name}");
            for short in [0, 8, 20, bytes.len() / 2, bytes.len() - 1] {
                assert!(!is_whole_picture(&bytes[..short]), "{short} of {name}");
            }
        }
        let endless = [PNG, &[255, 255, 255, 255], b"IDATxxxx"].concat();
        assert!(!is_whole_picture(&endless));
    }

    #[test]
    fn half_a_copy_never_looks_whole() {
        let home = Home::new("half");
        let files = sample();
        let (desk, mut answer) = Desk::new(home.files(), None);
        {
            let mut inner = desk.0.lock().unwrap();
            let id = inner.begin(announced(&files)).unwrap();
            for (number, (_, bytes)) in files.iter().enumerate().skip(1) {
                inner.take(id, number, bytes).unwrap();
            }
            let short = &files[0].1[1..];
            assert!(inner.take(id, 0, short).unwrap_err().contains("in full"));
            assert!(inner.take(id, files.len(), &[]).is_err());
            assert!(inner.finish(id).unwrap_err().contains("did not arrive"));
            assert!(inner.take(id + 1, 0, &files[0].1).is_err());
            let busy = inner.begin(announced(&files)).unwrap_err();
            assert!(busy.contains("Somebody"), "{busy}");
            let again = Wanted {
                instead_of: Some(id),
                ..announced(&files)
            };
            assert_eq!(inner.begin(again), Ok(id + 1), "but not the same page");
        }
        assert!(!home.files().exists());
        assert!(partial(&home.files()).exists());
        // The power goes out, and what is left over goes, too.
        let (desk, _answer) = Desk::new(home.files(), None);
        assert!(!partial(&home.files()).exists());
        assert!(answer.try_recv().is_err());
        send(&desk, &files).unwrap();
    }

    #[test]
    fn somebody_who_went_away_keeps_nobody_out() {
        let home = Home::new("away");
        let (desk, _answer) = Desk::new(home.files(), None);
        let first = desk.0.lock().unwrap().begin(announced(&sample())).unwrap();
        let Some(long_ago) = Instant::now().checked_sub(GIVEN_UP) else {
            return; // this computer has only just been switched on
        };
        desk.0.lock().unwrap().copying.as_mut().unwrap().last_heard = long_ago;
        send(&desk, &sample()).unwrap();
        assert!(desk.0.lock().unwrap().take(first, 0, &[]).is_err());
    }

    #[test]
    fn files_that_cannot_be_read_are_refused() {
        let home = Home::new("unread");
        let (desk, mut answer) = Desk::new(home.files(), None);
        let with = |name: &str, bytes: &[u8]| {
            let mut files = sample();
            files.iter_mut().find(|f| f.0 == name).unwrap().1 = bytes.into();
            files
        };
        for (name, bytes) in [
            ("HX_ModelCatalog.json", "{".as_bytes()),
            ("Helix.sym", b""),
            ("amp.models", b"[1"),
            ("icons_models/amp.png", b"<svg>"),
        ] {
            let problem = send(&desk, &with(name, bytes)).unwrap_err();
            // In plain words, and what to do about it.
            assert!(
                problem.contains("damaged") && problem.contains("HX Edit"),
                "{problem}"
            );
            assert!(!problem.contains("pars") && !problem.contains("partial"));
            // As if somebody else tries, much later.
            desk.0.lock().unwrap().copying = None;
        }
        assert!(!home.files().exists());
        assert!(answer.try_recv().is_err());
        send(&desk, &sample()).unwrap();
    }

    #[test]
    fn files_that_lead_elsewhere_or_have_endless_lists_are_refused() {
        let home = Home::new("harmful");
        fs::write(home.0.join("secret.json"), "secret").unwrap();
        let (desk, _answer) = Desk::new(home.files(), None);
        let with = |name: &str, old: &str, new: &str| {
            let mut files = sample();
            let bytes = &mut files.iter_mut().find(|f| f.0 == name).unwrap().1;
            let text = String::from_utf8(bytes.clone()).unwrap();
            assert!(text.contains(old), "{old}");
            *bytes = text.replace(old, new).into();
            files
        };
        let absolute = home.0.join("secret.json");
        let absolute = absolute.to_str().unwrap().replace('\\', "/");
        for place in [
            "../../secret.json",
            "..\\\\..\\\\secret.json",
            "..",
            "",
            &absolute,
        ] {
            let image = format!("\"image\": \"{place}\"");
            let files = with("HX_ModelCatalog.json", "\"image\": \"drive.png\"", &image);
            assert!(send(&desk, &files).is_err(), "{place}");
            let problem = reason(&home, &files);
            assert!(problem.contains("not a file name"), "{place}: {problem}");
            desk.0.lock().unwrap().copying = None;
        }
        let long = format!("\"name\": \"{}\"", "x".repeat(201));
        let many = format!("\"{}\"", vec!["MidFreq"; 3000].join("\", \""));
        for (name, old, new, wanted) in [
            ("amp.models", "\"max\": 2,", "\"max\": 3000000,", "too much"),
            (
                "amp.models",
                "\"min\": 0,",
                "\"min\": -3000000,",
                "too much",
            ),
            ("Helix.sym", "\"MidFreq\"", &many, "more controls"),
            (
                "amp.models",
                "\"Mid Freq\"",
                &format!("\"{}\"", "x".repeat(201)),
                "too long",
            ),
            ("HelixControls.json", "%.1f", "%20000000d", "too long"),
            ("HelixControls.json", "%.1f", "%999d", "too long"),
            ("HelixControls.json", "%.1f", "%+.999f", "too long"),
            (
                "HX_ModelCatalog.json",
                "\"name\": \"Distortion\"",
                &long,
                "too long",
            ),
            (
                "HX_ModelCatalog.json",
                "\"name\": \"Mono\"",
                &long,
                "too long",
            ),
            (
                "distortion.models",
                "\"name\": \"Minotaur\"",
                &long,
                "too long",
            ),
            ("HelixControls.json", "%.1f", "%.70000f", "too long"),
            ("HelixControls.json", "%.1f", "\\u00259999999d", "too long"),
        ] {
            let files = with(name, old, new);
            assert!(send(&desk, &files).is_err(), "{name} {old}");
            let problem = reason(&home, &files);
            assert!(problem.contains(wanted), "{name} {old}: {problem}");
            desk.0.lock().unwrap().copying = None;
        }
        assert!(!home.files().exists());
    }

    #[test]
    fn files_that_would_make_every_start_slow_are_refused() {
        let home = Home::new("slow");
        let with = |name: &str, change: &dyn Fn(&mut serde_json::Value)| {
            let mut files = sample();
            let bytes = &mut files.iter_mut().find(|f| f.0 == name).unwrap().1;
            let mut all = serde_json::from_slice(bytes).unwrap();
            change(&mut all);
            *bytes = all.to_string().into();
            reason(&home, &files)
        };
        let fill = |list: &mut serde_json::Value, count: usize| {
            let list = list.as_array_mut().unwrap();
            let one = list[0].clone();
            list.resize(count, one);
        };
        let symbols = with("Helix.sym", &|all| fill(all, 3001));
        assert!(symbols.contains("more models"), "{symbols}");
        let entries = with("HX_ModelCatalog.json", &|all| {
            let shelves = &mut all["categories"][1]["subcategories"];
            fill(&mut shelves[0]["models"], 3001);
        });
        assert!(entries.contains("more models"), "{entries}");
        let models = with("amp.models", &|all| {
            fill(all, 3001);
            for (number, model) in all.as_array_mut().unwrap().iter_mut().enumerate() {
                model["symbolicID"] = format!("{number}").into();
            }
        });
        assert!(models.contains("more models"), "{models}");
        let categories = with("HX_ModelCatalog.json", &|all| {
            fill(&mut all["categories"], 101);
            for (number, category) in all["categories"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .enumerate()
            {
                category["id"] = number.into();
            }
        });
        assert!(categories.contains("more categories"), "{categories}");
        let controls = with("Helix.sym", &|all| {
            all[0]["parameters"] = vec!["Drive"; 201].into();
        });
        assert!(controls.contains("more controls"), "{controls}");
        let controls = with("amp.models", &|all| fill(&mut all[0]["params"], 201));
        assert!(controls.contains("more controls"), "{controls}");
        let list = with("HelixControls.json", &|all| {
            all["mic"]["display"] = vec!["57 Dynamic"; 1001].into();
        });
        assert!(list.contains("too long"), "{list}");
    }

    #[test]
    fn a_list_that_cannot_be_right_is_refused() {
        let home = Home::new("list");
        let (desk, _answer) = Desk::new(home.files(), None);
        let refused = |change: &dyn Fn(&mut Wanted)| {
            let mut wanted = announced(&sample());
            change(&mut wanted);
            desk.0.lock().unwrap().begin(wanted).unwrap_err()
        };
        let one = |name: &str, size| Announced {
            name: name.into(),
            size,
        };
        assert!(refused(&|w| w.agreed = false).contains("your yes"));
        assert!(refused(&|w| w.files.push(one("../x.models", 1))).contains("not one of"));
        assert!(refused(&|w| w.files.push(one("Amp.models", 1))).contains("twice"));
        for name in ["Helix.sym", "amp.models"] {
            assert!(refused(&|w| w.files.retain(|f| f.name != name)).contains(name));
        }
        let no_pictures = |w: &mut Wanted| w.files.retain(|f| !f.name.starts_with(PICTURES));
        assert!(refused(&no_pictures).contains("pictures"));
        for size in [LARGEST_FILE + 1, u64::MAX] {
            assert!(refused(&|w| w.files.push(one("x.models", size))).contains("more than"));
        }
        let many = |count: usize, size| {
            move |w: &mut Wanted| {
                let new = (0..count).map(|n| one(&format!("{n}.models"), size));
                w.files.extend(new);
            }
        };
        assert!(refused(&many(MOST_FILES, 1)).contains("more than"));
        assert!(refused(&many(65, LARGEST_FILE)).contains("more than"));
        assert!(!home.files().exists() && !partial(&home.files()).exists());
    }

    #[test]
    fn a_folder_that_cannot_be_used_is_replaced() {
        let home = Home::new("replaced");
        fs::create_dir(home.files()).unwrap();
        fs::write(home.files().join("mine"), "").unwrap();
        let (desk, _answer) = Desk::new(home.files(), Some("It is broken.".into()));
        send(&desk, &sample()).unwrap();
        assert!(!home.files().join("mine").exists());
        assert!(home.files().join("Helix.sym").exists());
        assert!(!home.files().with_extension("old").exists());
    }
}
