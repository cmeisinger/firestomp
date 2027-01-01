//! A server with the pretend XL of the tests, for trying out programs that talk to Firewalker. Presets go through the
//! same code as with a real pedal, so they can be exported and imported. `--simulate` cannot do that.
//!
//! Only this computer can reach it, and it never looks for a real pedal. It has no tuner, tracks, Wi-Fi or updates.

#[expect(dead_code, reason = "the tests of the USB side use the rest")]
#[path = "../tests/fake/mod.rs"]
mod fake;

use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use axum::Router;
use firewalker::backup::Library;
use firewalker::connections::Limits;
use firewalker::engine::Engine;
use firewalker::favorites::Favorites;
use firewalker::firmware::Newest;
use firewalker::remote::Remote;
use firewalker::s3::Access;
use firewalker::web;
use hx_proto::msgpack::Value;
use tokio::net::TcpListener;

use fake::{Rig, Xl, fixture, models};

/// Not the one that Firewalker uses itself, so that both can run.
const PORT: u16 = 8089;

/// As long as the pedal is asked at a time when it is a real one.
const BURST: Duration = Duration::from_millis(200);

#[tokio::main]
async fn main() -> ExitCode {
    let asked: Vec<_> = std::env::args().skip(1).collect();
    let port = match &asked[..] {
        [] => Some(PORT),
        [port] => port.parse().ok(),
        _ => None,
    };
    let Some(port) = port else {
        eprintln!(
            "Usage: pretend_xl [PORT]. Without a port it is {PORT}, and with 0 any free one."
        );
        return ExitCode::from(2);
    };
    let listener = match TcpListener::bind(("127.0.0.1", port)).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("Could not listen on port {port}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let address = listener.local_addr().expect("it was just opened");
    // Its backups are in a folder of their own, which goes away with it.
    let mut rig = Rig::unconnected("server", false, fill);
    let (app, engine) = server(&mut rig);
    println!("Ready at http://{address}, with a pretend pedal. Press Ctrl+C to stop.");
    let ended = tokio::select! {
        () = web::serve(listener, app, Limits::default()) => ExitCode::SUCCESS,
        () = asked_to_stop() => ExitCode::SUCCESS,
        () = engine.broken() => {
            eprintln!("The part that talks to the pretend pedal has stopped. The reason is above.");
            ExitCode::FAILURE
        }
    };
    engine.stop();
    ended
}

/// The app with the pretend pedal of this rig, and what talks to that pedal.
fn server(rig: &mut Rig) -> (Router, Engine) {
    let mut pedal = rig.take_pedal();
    pedal.burst = BURST;
    let engine = Engine::start(Box::new(pedal));
    let remote = Remote::start(
        None,
        Path::new("/"),
        Favorites::load(None),
        None,
        Access::default,
        || (),
    );
    let app = web::router(
        engine.clone(),
        Favorites::load(None),
        Some(models()),
        Some(Library::new(rig.folder.clone())),
        Newest::from(|| Err("There is no website here.".into())),
        remote,
        None,
    );
    (app, engine)
}

/// Some sample presets. The other slots are blank.
fn fill(xl: &mut Xl) {
    put(xl, 0, "Full Rig", "full-rig", |_| {});
    put(xl, 1, "Bypassed", "bypassed", |_| {});
    put(xl, 2, "More Drive", "full-rig", |xl| {
        xl.turn(1, false, 0, Value::F32(0.75));
    });
    put(xl, 3, "Snapshots", "full-rig", |xl| {
        // The fourth one never played.
        for (snapshot, slot) in [(1, 1), (2, 2)] {
            xl.choose_snapshot(snapshot);
            xl.switch(slot, false);
        }
        xl.choose_snapshot(0);
    });
    // Somebody built a sound and never gave it a name, so this slot only looks blank.
    put(xl, 9, "New Preset", "bypassed", |_| {});
    xl.load(0);
}

/// Store one of the sample presets with this change, as an XL keeps it.
fn put(xl: &mut Xl, slot: usize, name: &str, sample: &str, change: impl FnOnce(&mut Xl)) {
    xl.stored[slot] = (name.into(), Some(fixture(sample)));
    xl.load(slot);
    xl.like_an_xl();
    change(xl);
    xl.stored[slot].1 = Some(xl.buffer.clone());
}

/// Wait for Ctrl+C, or for another program to end this one.
async fn asked_to_stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut ended) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = ended.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::time::Instant;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use hx_proto::Preset;
    use serde_json::{Value as Json, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;

    /// The status and the body of the answer to `request`, such as `GET /setlist`.
    async fn asked(address: SocketAddr, request: &str, body: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(address).await.unwrap();
        let length = body.len();
        let all = format!(
            "{request} HTTP/1.0\r\nHost: {address}\r\nX-Firewalker: 1\r\nContent-Length: {length}\r\n\r\n{body}"
        );
        stream.write_all(all.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, body.trim_start().into())
    }

    /// Start the server on any free port, and wait until it has found its pedal.
    async fn started(rig: &mut Rig) -> (SocketAddr, Engine) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (app, engine) = server(rig);
        tokio::spawn(web::serve(listener, app, Limits::default()));
        let give_up = Instant::now() + Duration::from_secs(20);
        while asked(address, "GET /presets/0", "").await.0 != 200 {
            assert!(Instant::now() < give_up, "the pedal was never found");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        (address, engine)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn its_presets_go_out_as_they_are_stored_and_come_in_again() {
        let mut rig = Rig::unconnected("served", false, fill);
        let (address, engine) = started(&mut rig).await;
        let before = rig.xl().stored.clone();
        let mut files = vec![];
        for (slot, name) in [
            (0, "Full Rig"),
            (1, "Bypassed"),
            (2, "More Drive"),
            (3, "Snapshots"),
            (9, "New Preset"),
        ] {
            let (status, file) = asked(address, &format!("GET /presets/{slot}"), "").await;
            assert_eq!(status, 200, "{file}");
            let preset: Json = serde_json::from_str(&file).unwrap();
            assert_eq!(preset["data"]["meta"]["name"], name);
            let bytes = preset["data"]["firewalker"].as_str().unwrap();
            let bytes = BASE64.decode(bytes).unwrap();
            assert_eq!(Some(&bytes), before[slot].1.as_ref(), "{name}");
            let sound = Preset::parse(&bytes).unwrap();
            assert_eq!(sound.snapshot_details().len(), 4, "{name}, as on an XL");
            files.push(file);
        }
        let (status, said) = asked(address, "GET /presets/4", "").await;
        assert!(
            status == 409 && said.contains("nothing in that slot"),
            "{said}"
        );
        let (status, setlist) = asked(address, "GET /setlist", "").await;
        let setlist: Json = serde_json::from_str(&setlist).unwrap();
        assert_eq!((status, &setlist["schema"]), (200, &json!("L6Setlist")));

        // Taken in again, in a blank slot.
        let (_, opened) = asked(address, "POST /files", &files[3]).await;
        let opened: Json = serde_json::from_str(&opened).unwrap();
        assert_eq!(opened["presets"][0]["is_exact"], true);
        let import = json!({"type": "import", "file": opened["id"], "preset": 0, "slot": 4});
        let (mut phone, _) = tokio_tungstenite::connect_async(format!("ws://{address}/live"))
            .await
            .unwrap();
        futures_util::SinkExt::send(&mut phone, import.to_string().into())
            .await
            .unwrap();
        let give_up = Instant::now() + Duration::from_secs(20);
        while rig.xl().stored[4] != before[3] {
            assert!(Instant::now() < give_up, "it was never stored");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        engine.stop();
    }
}
