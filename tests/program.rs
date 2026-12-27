//! Runs the program itself. Always with `--simulate` or an option that stops it
//! early, so that it never touches a pedal that happens to be plugged in.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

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
    let mut child = program(&[&["--simulate", "--listen", "127.0.0.1:0"], options].concat())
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

#[test]
fn it_serves_the_app() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap().to_string();
    drop(free);
    let mut child = program(&["--simulate", "--listen", &address])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let _running = Running(child);
    let ready = output
        .lines()
        .map_while(Result::ok)
        .find(|l| l.starts_with("Ready at"));
    assert!(ready.unwrap().contains(&address));
    let mut socket = TcpStream::connect(&address).unwrap();
    write!(
        socket,
        "GET / HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut page = String::new();
    socket.read_to_string(&mut page).unwrap();
    assert!(page.contains("<title>Firewalker</title>"));
}

#[tokio::test]
async fn a_pretend_pedal_can_be_there_only_to_be_looked_at() {
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = free.local_addr().unwrap().to_string();
    drop(free);
    let mut child = program(&["--simulate", "--view-only", "--listen", &address])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let _running = Running(child);
    let mut lines = output.lines().map_while(Result::ok);
    assert!(lines.any(|l| l.starts_with("Ready at")));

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
