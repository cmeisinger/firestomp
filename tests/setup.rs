//! The page that asks for Line 6's files, as browsers and strangers in the network reach it. The files are those of
//! the practice set.

use std::fmt::Write;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use firewalker::connections::Limits;
use firewalker::line6::{self, Came, Desk};
use firewalker::passcode::Passcode;
use firewalker::web;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot::Receiver;
use tokio::task::JoinHandle;

/// A server that has no files yet, in a folder of its own.
struct Server {
    home: PathBuf,
    address: SocketAddr,
    came: Receiver<Came>,
    serving: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

impl Server {
    async fn start(name: &str, has_passcode: bool) -> Self {
        let home = std::env::temp_dir().join(format!("firewalker-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        for file in ["real-names.json", "option-notes.json", "gear-notes.json"] {
            fs::copy(here().join(file), home.join(file)).unwrap();
        }
        let passcode =
            has_passcode.then(|| Passcode::load_or_create(&home.join("passcode.txt")).unwrap());
        let (desk, came) = Desk::new(home.join(line6::FOLDER), None);
        let page = web::setup(line6::router(desk), passcode);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let serving = tokio::spawn(web::serve(listener, page, Limits::default()));
        Self {
            home,
            address,
            came,
            serving,
        }
    }

    /// Ask for something, with more headers if there are any. Gives the status and all of the answer. The status
    /// is 0 if the server hung up before it heard everything, and the answer got lost by that.
    async fn ask(&self, asked: &str, more: &[&str], body: &[u8]) -> (u16, String) {
        let mut socket = TcpStream::connect(self.address).await.unwrap();
        let mut request = format!("{asked} HTTP/1.1\r\nContent-Length: {}\r\n", body.len());
        if !more.iter().any(|header| header.starts_with("Host:")) {
            let _ = write!(request, "Host: {}\r\n", self.address);
        }
        for header in more {
            let _ = write!(request, "{header}\r\n");
        }
        let request = [request.as_bytes(), b"\r\n", body].concat();
        // A refusal can come before all of it is sent.
        let _ = socket.write_all(&request).await;
        let mut answer = vec![];
        // This ends only when the server hangs up, as it should after every answer.
        let read = socket.read_to_end(&mut answer);
        let read = tokio::time::timeout(Duration::from_secs(5), read).await;
        assert!(read.is_ok(), "the connection stays open after {asked}");
        let answer = String::from_utf8_lossy(&answer).into_owned();
        let status = answer.split(' ').nth(1).map_or(0, |s| s.parse().unwrap());
        (status, answer)
    }

    async fn post(&self, path: &str, body: &[u8]) -> (u16, String) {
        self.ask(&format!("POST {path}"), &[], body).await
    }
}

fn here() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn sample() -> Vec<(String, Vec<u8>)> {
    let top = here().join("sample-data");
    let mut found = vec![];
    for (place, before) in [
        (top.clone(), ""),
        (top.join("icons_models"), "icons_models/"),
    ] {
        for entry in fs::read_dir(place).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if entry.path().is_file() && name != "PRACTICE-SET" && name != "README.md" {
                found.push((format!("{before}{name}"), fs::read(entry.path()).unwrap()));
            }
        }
    }
    found
}

/// The number of the copy that this answer begins.
fn number(answer: &str) -> u64 {
    let body = answer.lines().last().unwrap();
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    body["id"].as_u64().unwrap()
}

fn list(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let files: Vec<_> = files
        .iter()
        .map(|(name, bytes)| json!({ "name": name, "size": bytes.len() }))
        .collect();
    json!({ "agreed": true, "files": files })
        .to_string()
        .into_bytes()
}

#[tokio::test]
async fn a_browser_sends_the_files_and_the_app_can_begin() {
    let mut server = Server::start("sent", false).await;
    let (status, page) = server.ask("GET /", &[], &[]).await;
    assert_eq!(status, 200);
    assert!(page.contains("<h1>One thing is missing</h1>"));
    assert!(page.contains("content-security-policy"));
    for file in [
        "/setup.js",
        "/app.css",
        "/icon-180.png",
        "/build",
        "/api",
        "/line6",
    ] {
        let (status, _) = server.ask(&format!("GET {file}"), &[], &[]).await;
        assert_eq!(status, 200, "{file}");
    }
    // An app that is still open somewhere sees by this that it has to go.
    assert_eq!(server.ask("GET /models", &[], &[]).await.0, 404);

    let files = sample();
    let (status, answer) = server.post("/line6", &list(&files)).await;
    assert_eq!(status, 200, "{answer}");
    let id = number(&answer);
    for (number, (name, bytes)) in files.iter().enumerate() {
        assert!(!server.home.join(line6::FOLDER).exists());
        let (status, answer) = server.post(&format!("/line6/{id}/{number}"), bytes).await;
        assert_eq!(status, 204, "{name}: {answer}");
    }
    assert!(server.came.try_recv().is_err());
    let done = format!("/line6/{id}/done");
    assert_eq!(server.post(&done, &[]).await.0, 204);
    assert_eq!((&mut server.came).await, Ok(Came::Files));
    assert!(server.home.join(line6::FOLDER).join("Helix.sym").exists());
    assert_eq!(server.post(&done, &[]).await.0, 204, "asked again");
    assert_eq!(server.post("/line6", &list(&files)).await.0, 422, "no more");
}

#[tokio::test]
async fn other_websites_cannot_send_any() {
    let mut server = Server::start("others", false).await;
    let elsewhere = ["Origin: http://evil.example"];
    let posts = ["/line6", "/line6/1/0", "/line6/1/done", "/line6/pretend"];
    for path in posts {
        let asked = format!("POST {path}");
        assert_eq!(server.ask(&asked, &elsewhere, b"{}").await.0, 403, "{path}");
        // One whose own name leads here.
        let renamed = ["Host: evil.example", "Origin: http://evil.example"];
        assert_eq!(server.ask(&asked, &renamed, b"{}").await.0, 403, "{path}");
    }
    assert!(server.came.try_recv().is_err());
    let own = format!("Origin: http://{}", server.address);
    let (status, _) = server.ask("POST /line6/pretend", &[&own], &[]).await;
    assert_eq!(status, 204);
    assert_eq!((&mut server.came).await, Ok(Came::Pretend));
}

#[tokio::test]
async fn nonsense_and_too_much_are_refused() {
    let server = Server::start("nonsense", false).await;
    for bad in [
        "",
        "[]",
        r#"{"files":[]}"#,
        r#"{"agreed":true,"files":[],"more":1}"#,
    ] {
        assert_eq!(server.post("/line6", bad.as_bytes()).await.0, 400, "{bad}");
    }
    let endless = vec![b' '; 600 * 1024];
    assert!([0, 400].contains(&server.post("/line6", &endless).await.0));
    assert_eq!(server.post("/line6/1/0", b"x").await.0, 422, "never begun");
    let id = number(&server.post("/line6", &list(&sample())).await.1);
    let first = format!("/line6/{id}/0");
    let huge = vec![0; 5 * 1024 * 1024];
    assert!([0, 413].contains(&server.post(&first, &huge).await.0));
    assert_eq!(server.post(&first, b"x").await.0, 422, "another size");
    for path in ["/line6/1/-1", "/line6/1/..%2f..%2fx", "/line6/x/0"] {
        assert_eq!(server.post(path, b"x").await.0, 400, "{path}");
    }
}

#[tokio::test]
async fn with_a_passcode_nobody_sends_anything_before_giving_it() {
    let server = Server::start("passcode", true).await;
    // As nginx on this computer says it for a phone.
    let phone = "X-Real-IP: 192.0.2.7";
    assert_eq!(server.ask("GET /", &[phone], &[]).await.0, 200);
    for asked in [
        "GET /line6",
        "POST /line6",
        "POST /line6/pretend",
        "POST /line6/1/done",
    ] {
        assert_eq!(server.ask(asked, &[phone], &[]).await.0, 401, "{asked}");
    }
    let code = fs::read_to_string(server.home.join("passcode.txt")).unwrap();
    let code = code.lines().next().unwrap().as_bytes();
    let (status, answer) = server.ask("POST /passcode", &[phone], code).await;
    assert_eq!(status, 204);
    let cookie = answer.lines().find_map(|l| l.strip_prefix("set-cookie: "));
    let cookie = format!("Cookie: {}", cookie.unwrap().split(';').next().unwrap());
    assert_eq!(
        server.ask("GET /line6", &[phone, &cookie], &[]).await.0,
        200
    );
}

/// Browsers open some in advance. The first question on one would still get this page, whose script is gone by then.
#[tokio::test]
async fn connections_nobody_has_used_end_when_the_app_takes_over() {
    let server = Server::start("early", false).await;
    let mut early = TcpStream::connect(server.address).await.unwrap();
    // This one is accepted after the first, so both are the page's.
    assert_eq!(server.ask("GET /line6", &[], &[]).await.0, 200);
    server.serving.abort();
    let mut answer = vec![];
    let read = tokio::time::timeout(Duration::from_secs(5), early.read_to_end(&mut answer)).await;
    assert!(read.is_ok(), "it stays open");
    assert_eq!(answer, b"");
}
