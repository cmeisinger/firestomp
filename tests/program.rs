//! Runs the program itself. Always with `--simulate` or an option that stops it
//! early, so that it never touches a pedal that happens to be plugged in.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

/// The system chooses a free port. If a test looked for one, another could take it first.
const ANY_PORT: &str = "127.0.0.1:0";

/// Where the program says that it is, in the line that begins with "Ready at".
fn address_in(ready: &str) -> String {
    let address = ready.split_once("http://").unwrap().1;
    let end = address.find([' ', ',']).unwrap();
    address[..end].trim_end_matches('.').into()
}

fn program(options: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_firewalker"));
    command.args(options).stdin(Stdio::null());
    // Whoever runs the tests may have it set.
    command.env_remove("FIREWALKER_LOG");
    command
}

fn run(options: &[&str]) -> (Output, String) {
    let output = program(options).output().unwrap();
    let said = [output.stdout.as_slice(), &output.stderr].concat();
    (output, String::from_utf8(said).unwrap())
}

/// Stops the program however the test ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn help_and_mistakes_are_answered() {
    let (output, said) = run(&["--help"]);
    assert!(output.status.success());
    for option in [
        "--listen",
        "--no-passcode",
        "--view-only",
        "--simulate",
        "--no-practice-set",
        "--log-level",
        "--try-restore",
        "FIREWALKER_LOG",
    ] {
        assert!(said.contains(option), "{option}");
    }
    let (output, said) = run(&["--simulate", "--sideways"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(said.contains("Unknown option --sideways"), "{said}");
}

/// All it prints to the normal output until it is ready.
fn said_while_starting(options: &[&str], setting: &str) -> String {
    let mut child = program(&[&["--simulate", "--listen", ANY_PORT], options].concat())
        .env("FIREWALKER_LOG", setting)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let _running = Running(child);
    let lines = output.lines().map_while(Result::ok);
    let before: Vec<_> = lines.take_while(|l| !l.starts_with("Ready at")).collect();
    before.join("\n")
}

#[test]
fn the_log_level_decides_what_is_printed() {
    let detail = "Keeping files in";
    assert!(said_while_starting(&[], "debug").contains(detail));
    assert!(said_while_starting(&["--log-level", "debug"], "error").contains(detail));
    assert!(!said_while_starting(&[], "").contains(detail));
    assert_eq!(said_while_starting(&["--log-level", "error"], "debug"), "");
}

#[test]
fn an_address_in_use_is_explained() {
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = other.local_addr().unwrap().to_string();
    let (output, said) = run(&["--simulate", "--listen", &address]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        said.contains(&format!("Could not listen on {address}")),
        "{said}"
    );
}

#[tokio::test]
async fn a_pretend_pedal_can_be_there_only_to_be_looked_at() {
    let mut child = program(&[
        "--simulate",
        "--view-only",
        "--try-offline-edits",
        "--listen",
        ANY_PORT,
    ])
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let _running = Running(child);
    let mut lines = output.lines().map_while(Result::ok);
    let address = address_in(&lines.find(|l| l.starts_with("Ready at")).unwrap());

    let url = format!("ws://{address}/live");
    let (mut phone, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    phone
        .send(Message::Text(
            r#"{"type":"select_preset","index":1}"#.into(),
        ))
        .await
        .unwrap();
    let mut said = vec![];
    let answered = async {
        while let Some(Ok(message)) = phone.next().await {
            let text = message.into_text().unwrap().to_string();
            let is_error = text.contains(r#""type":"error""#);
            said.push(text);
            if is_error {
                return;
            }
        }
    };
    let in_time = tokio::time::timeout(Duration::from_secs(10), answered).await;
    assert!(in_time.is_ok(), "it was not refused");
    assert!(said.iter().any(|m| m.contains(r#""read_only":true"#)));
    let refused = said.last().unwrap();
    assert!(refused.contains("look at the pedal"), "{refused}");
}

/// The answer to `asked`, such as `GET /`.
fn answer(address: &str, asked: &str) -> std::io::Result<String> {
    let mut socket = TcpStream::connect(address)?;
    write!(
        socket,
        "{asked} HTTP/1.1\r\nHost: {address}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = String::new();
    socket.read_to_string(&mut answer)?;
    Ok(answer)
}

#[test]
fn without_line_6_files_it_asks_for_them_and_then_becomes_the_app() {
    // Away from any files that are beside this project.
    let home = std::env::temp_dir().join(format!("firewalker-asks-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let copy = home.join(if cfg!(windows) {
        "firewalker.exe"
    } else {
        "firewalker"
    });
    std::fs::copy(env!("CARGO_BIN_EXE_firewalker"), &copy).unwrap();
    // The files that are there are damaged.
    let files = home.join("line6-data");
    std::fs::create_dir_all(&files).unwrap();
    for file in std::fs::read_dir("sample-data").unwrap() {
        let file = file.unwrap();
        if file.path().is_file() {
            std::fs::copy(file.path(), files.join(file.file_name())).unwrap();
        }
    }
    std::fs::write(files.join("amp.models"), "[{").unwrap();
    let mut child = Command::new(&copy)
        .args(["--simulate", "--no-practice-set", "--listen", ANY_PORT])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let running = Running(child);
    let mut lines = output.lines().map_while(Result::ok);
    let ready = lines.find(|l| l.starts_with("Ready at")).unwrap();
    assert!(ready.contains("Line 6's files"), "{ready}");
    let address = address_in(&ready);
    let page = answer(&address, "GET /").unwrap();
    assert!(page.contains("One thing is missing"));
    let status = answer(&address, "GET /line6").unwrap();
    assert!(status.contains("Copy them again from HX Edit."), "{status}");
    assert!(!status.contains("amp.models"), "{status}");
    let chosen = answer(&address, "POST /line6/pretend").unwrap();
    assert!(chosen.starts_with("HTTP/1.1 204"), "{chosen}");
    let ready = lines.find(|l| l.starts_with("Ready at")).unwrap();
    assert!(ready.contains("Ctrl+C"), "{ready}");
    assert_eq!(address_in(&ready), address);
    let page = answer(&address, "GET /").unwrap();
    assert!(page.contains("<title>Firewalker</title>"));
    // Whoever still has the page from before gets the app.
    let script = answer(&address, "GET /setup.js").unwrap();
    assert!(script.contains("no-store") && script.contains("location.reload()"));
    drop(running);
    // Windows can hold on to the program for a moment.
    for _ in 0..50 {
        if std::fs::remove_dir_all(&home).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
