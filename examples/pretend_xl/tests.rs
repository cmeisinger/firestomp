//! The server as another program uses it, and the scenes as a test of that program does.

use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures_util::SinkExt;
use hx_proto::Preset;
use serde_json::{Value as Json, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use super::*;

/// Everything there is, each on any free port.
struct Running {
    stage: Arc<Stage>,
    address: SocketAddr,
    controls: SocketAddr,
}

impl Running {
    /// Start it, and wait until the server has found its pedal.
    async fn new(name: &'static str) -> Self {
        let stage = Stage::new(name).await;
        let (listener, address) = opened(0).await.unwrap();
        let (for_controls, at) = opened(0).await.unwrap();
        let served = axum::serve(for_controls, controls(stage.clone()));
        tokio::spawn(async move { served.await.unwrap() });
        let phones = stage.clone();
        tokio::spawn(async move { phones.phones.let_in(&listener).await });
        let running = Self {
            stage,
            address,
            controls: at,
        };
        running.found().await;
        running
    }

    /// Ask the server, as a phone does. `None` if the connection ends without an answer.
    async fn ask(&self, request: &str, body: &str) -> Option<(u16, String)> {
        asked(self.address, request, body).await
    }

    /// Wait until the server has the pedal.
    async fn found(&self) {
        until("the pedal is found", async || {
            matches!(self.ask("GET /presets/0", "").await, Some((200, _)))
        })
        .await;
    }

    /// Ask for a scene. Gives the status and what is wrong.
    async fn play(&self, scene: Json) -> (u16, String) {
        let body = scene.to_string();
        asked(self.controls, "POST /", &body).await.unwrap()
    }

    /// Play a scene that goes well.
    async fn done(&self, scene: Json) {
        assert_eq!(self.play(scene.clone()).await.0, 204, "{scene}");
    }

    /// What the pedal really has.
    async fn real(&self) -> Json {
        let (status, real) = asked(self.controls, "GET /", "").await.unwrap();
        assert_eq!(status, 200);
        serde_json::from_str(&real).unwrap()
    }

    /// The fingerprint that the pedal really has in a slot.
    async fn print(&self, slot: usize) -> Json {
        self.real().await["slots"][slot]["fingerprint"].clone()
    }

    /// Have the server import the preset of one slot into another one.
    async fn import(&self, from: usize, to: usize) {
        let (_, file) = self.ask(&format!("GET /presets/{from}"), "").await.unwrap();
        let (_, opened) = self.ask("POST /files", &file).await.unwrap();
        let opened: Json = serde_json::from_str(&opened).unwrap();
        assert_eq!(opened["presets"][0]["is_exact"], true);
        let import = json!({"type": "import", "file": opened["id"], "preset": 0, "slot": to});
        self.tell(import).await;
    }

    /// Send a command, as the app does.
    async fn tell(&self, command: Json) {
        let live = format!("ws://{}/live", self.address);
        let (mut phone, _) = tokio_tungstenite::connect_async(live).await.unwrap();
        phone.send(command.to_string().into()).await.unwrap();
        // Hanging up at once could be quicker than the command.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(phone);
        });
    }
}

/// Wait until this is so.
async fn until(what: &str, mut is_so: impl AsyncFnMut() -> bool) {
    let give_up = Instant::now() + Duration::from_secs(20);
    while !is_so().await {
        assert!(Instant::now() < give_up, "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The status and the body of the answer to `request`, such as `GET /setlist`.
async fn asked(address: SocketAddr, request: &str, body: &str) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect(address).await.ok()?;
    let length = body.len();
    let all = format!(
        "{request} HTTP/1.0\r\nHost: {address}\r\nX-Firewalker: 1\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\n\r\n{body}"
    );
    stream.write_all(all.as_bytes()).await.ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.ok()?;
    let (head, body) = answer.split_once("\r\n\r\n")?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some((status, body.trim_start().into()))
}

#[tokio::test(flavor = "multi_thread")]
async fn its_presets_go_out_as_they_are_stored_and_come_in_again() {
    let server = Running::new("served").await;
    let stored = || server.stage.xl().lock().unwrap().stored.clone();
    let before = stored();
    for (slot, name) in [
        (0, "Full Rig"),
        (1, "Bypassed"),
        (2, "More Drive"),
        (3, "Snapshots"),
        (9, "New Preset"),
        (10, "By Snapshot"),
    ] {
        let (status, file) = server
            .ask(&format!("GET /presets/{slot}"), "")
            .await
            .unwrap();
        assert_eq!(status, 200, "{file}");
        let preset: Json = serde_json::from_str(&file).unwrap();
        assert_eq!(preset["data"]["meta"]["name"], name);
        let bytes = preset["data"]["firewalker"].as_str().unwrap();
        let bytes = BASE64.decode(bytes).unwrap();
        assert_eq!(Some(&bytes), before[slot].1.as_ref(), "{name}");
        let sound = Preset::parse(&bytes).unwrap();
        assert_eq!(sound.snapshot_details().len(), 4, "{name}, as on an XL");
    }
    let (status, said) = server.ask("GET /presets/4", "").await.unwrap();
    assert!(
        status == 409 && said.contains("nothing in that slot"),
        "{said}"
    );
    let (status, setlist) = server.ask("GET /setlist", "").await.unwrap();
    let setlist: Json = serde_json::from_str(&setlist).unwrap();
    assert_eq!((status, &setlist["schema"]), (200, &json!("L6Setlist")));

    // Taken in again, in a blank slot.
    server.import(3, 4).await;
    until("it is stored", async || stored()[4] == before[3]).await;
    server.stage.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn presets_change_behind_its_back() {
    let server = Running::new("changed").await;
    let first = server.real().await;
    assert_eq!(first["slots"].as_array().unwrap().len(), 128);
    assert_eq!(
        (&first["playing"], &first["waiting"], &first["way"]),
        (&json!(0), &Json::Null, &json!("open"))
    );
    let was = |slot: usize| first["slots"][slot]["fingerprint"].clone();

    // Each time it is another one, whether it plays or not.
    let mut seen = vec![was(0), was(1)];
    for slot in [0, 0, 0, 1, 1] {
        server.done(json!({"do": "change", "slot": slot})).await;
        let now = server.print(slot).await;
        assert!(!seen.contains(&now), "slot {slot}");
        seen.push(now);
    }
    server
        .done(json!({"do": "rename", "slot": 2, "name": "Other"}))
        .await;
    assert_ne!(server.print(2).await, was(2));
    server
        .done(json!({"do": "swap", "slot": 3, "with": 20}))
        .await;
    assert_eq!(
        (server.print(3).await, server.print(20).await),
        (was(20), was(3))
    );
    server
        .done(json!({"do": "swap", "slot": 0, "with": 21}))
        .await;
    assert_eq!(server.real().await["playing"], 21, "it goes along");
    server.done(json!({"do": "clear", "slot": 20})).await;
    assert_eq!(server.print(20).await, was(20));
    server.done(json!({"do": "fill"})).await;
    let xl = server.stage.xl();
    assert!(xl.lock().unwrap().stored.iter().all(|(_, p)| p.is_some()));

    for (scene, problem) in [
        (json!({"do": "change", "slot": 128}), "no such slot"),
        (
            json!({"do": "swap", "slot": 1, "with": 128}),
            "no such slot",
        ),
    ] {
        let (status, said) = server.play(scene).await;
        assert!(status == 409 && said.contains(problem), "{said}");
    }
    assert_eq!(server.play(json!({"do": "dance"})).await.0, 422);

    // As at the start, and the server has the pedal again.
    server.done(json!({"do": "reset"})).await;
    server.found().await;
    assert_eq!(server.real().await, first);
    let (status, said) = server.play(json!({"do": "change", "slot": 5})).await;
    assert!(status == 409 && said.contains("blank"), "{said}");
    server.stage.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_edit_is_not_saved() {
    let server = Running::new("edited").await;
    let before = server.print(0).await;
    let live = format!("ws://{}/live", server.address);
    let (mut phone, _) = tokio_tungstenite::connect_async(live).await.unwrap();
    server.done(json!({"do": "edit"})).await;
    let edited = async {
        while let Some(Ok(message)) = futures_util::StreamExt::next(&mut phone).await {
            let message: Json =
                serde_json::from_str(message.to_text().unwrap()).unwrap_or_default();
            if message["edited"] == true {
                return;
            }
        }
        panic!("the connection ended");
    };
    timeout(Duration::from_secs(20), edited).await.unwrap();
    assert_eq!(server.print(0).await, before);
    server.stage.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn phones_are_cut_off() {
    let server = Running::new("cut").await;
    let live = format!("ws://{}/live", server.address);
    let (mut phone, _) = tokio_tungstenite::connect_async(live).await.unwrap();
    server.done(json!({"do": "cut"})).await;
    let ended =
        async { while let Some(Ok(_)) = futures_util::StreamExt::next(&mut phone).await {} };
    timeout(Duration::from_secs(5), ended).await.unwrap();
    assert_eq!(server.ask("GET /presets/0", "").await, None);
    server.done(json!({"do": "reconnect"})).await;
    assert_eq!(server.ask("GET /presets/0", "").await.unwrap().0, 200);

    // What is sent still arrives.
    let blank = server.print(4).await;
    let (_, file) = server.ask("GET /presets/3", "").await.unwrap();
    let (_, opened) = server.ask("POST /files", &file).await.unwrap();
    let opened: Json = serde_json::from_str(&opened).unwrap();
    let live = format!("ws://{}/live", server.address);
    let (mut phone, _) = tokio_tungstenite::connect_async(live).await.unwrap();
    server.done(json!({"do": "mute"})).await;
    let import = json!({"type": "import", "file": opened["id"], "preset": 0, "slot": 4});
    phone.send(import.to_string().into()).await.unwrap();
    until("it is stored", async || server.print(4).await != blank).await;
    server.done(json!({"do": "reconnect"})).await;
    server.found().await; // once the import is over

    // Silence is all there is, until a connection that missed something ends.
    let live = format!("ws://{}/live", server.address);
    let (mut phone, _) = tokio_tungstenite::connect_async(live).await.unwrap();
    server.done(json!({"do": "mute"})).await;
    let silent = Duration::from_millis(1500);
    let answer = server.ask("GET /presets/0", "");
    let heard = async {
        tokio::time::sleep(Duration::from_millis(300)).await; // what was on its way
        let mut soon =
            async || timeout(Duration::ZERO, futures_util::StreamExt::next(&mut phone)).await;
        while let Ok(Some(_)) = soon().await {}
        timeout(silent, futures_util::StreamExt::next(&mut phone)).await
    };
    let (answer, heard) = tokio::join!(timeout(silent, answer), heard);
    assert!(answer.is_err(), "{answer:?}");
    assert!(heard.is_err(), "{heard:?}");
    server.done(json!({"do": "reconnect"})).await;
    let next = timeout(
        Duration::from_secs(5),
        futures_util::StreamExt::next(&mut phone),
    )
    .await;
    assert!(!matches!(next.unwrap(), Some(Ok(_))), "it has to end");
    assert_eq!(server.ask("GET /presets/0", "").await.unwrap().0, 200);
    server.stage.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_leaves_the_pedal_and_the_backups() {
    let server = Running::new("restarted").await;
    server.tell(json!({"type": "back_up"})).await;
    let own = async || -> Json {
        let (_, own) = server.ask("GET /own-presets", "").await.unwrap();
        serde_json::from_str(&own).unwrap()
    };
    until("the backup is there", async || !own().await.is_null()).await;
    let backed_up = own().await;
    let real = server.real().await;
    for slot in [0, 4, 9, 127] {
        let print = &backed_up["fingerprints"][slot];
        assert_eq!(print, &real["slots"][slot]["fingerprint"], "slot {slot}");
    }
    server.done(json!({"do": "change", "slot": 1})).await;
    let changed = server.print(1).await;
    server.done(json!({"do": "restart"})).await;
    server.found().await;
    assert_eq!(own().await, backed_up);
    assert_eq!(server.print(1).await, changed);
    server.done(json!({"do": "reset"})).await;
    assert_eq!(own().await, Json::Null);
    server.stage.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_finds_what_was_cut_short() {
    let server = Running::new("cut-short").await;
    let folder = server.stage.rig.lock().unwrap().folder.clone();
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(".writing"), "Restoring was cut short.").unwrap();
    server.done(json!({"do": "restart"})).await;
    server.found().await;
    let live = format!("ws://{}/live", server.address);
    let (mut phone, _) = tokio_tungstenite::connect_async(live).await.unwrap();
    // At once, and not only after the next one.
    let told = async {
        while let Some(Ok(message)) = futures_util::StreamExt::next(&mut phone).await {
            if message.to_text().unwrap().contains("was cut short") {
                return;
            }
        }
        panic!("the connection ended");
    };
    timeout(Duration::from_secs(20), told).await.unwrap();
    server.stage.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn things_go_wrong_right_after_a_preset_is_written() {
    let server = Running::new("written").await;
    let happened = async || server.real().await["waiting"].is_null();
    let sent = server.print(3).await;
    let blank = server.print(4).await;

    for (slot, scene) in [
        (4, "unplug_while_writing"),
        (5, "cut_after_writing"),
        (6, "restart_after_writing"),
        (7, "rewrite"),
    ] {
        server.done(json!({"do": scene})).await;
        assert_eq!(server.real().await["waiting"], scene);
        assert_eq!(server.print(slot).await, blank);
        server.import(3, slot).await;
        until(scene, happened).await;
        let real = server.real().await;
        let print = &real["slots"][slot]["fingerprint"];
        assert_ne!(print, &blank, "{scene}");
        assert_eq!(print == &sent, scene != "rewrite", "{scene}");
        assert_eq!(real["is_plugged_in"], scene != "unplug_while_writing");
        let way = if scene == "cut_after_writing" {
            "cut"
        } else {
            "open"
        };
        assert_eq!(real["way"], way, "{scene}");
        server.done(json!({"do": "plug"})).await;
        server.done(json!({"do": "reconnect"})).await;
        until("the server runs", async || {
            server.real().await["is_running"] == true
        })
        .await;
        server.found().await;
    }

    server.done(json!({"do": "unplug"})).await;
    until("it is missed", async || {
        server.ask("GET /presets/0", "").await.unwrap().0 != 200
    })
    .await;
    server.done(json!({"do": "plug"})).await;
    server.found().await;
    server.stage.stop().await;
}

/// An edit that gives the preset of a slot another tempo, as an app that keeps edits sends it.
async fn edit_of(server: &Running, slot: usize, bpm: f32) -> Json {
    let (_, own) = server.ask("GET /own-presets", "").await.unwrap();
    let own: Json = serde_json::from_str(&own).unwrap();
    let mut stored = own["stored"][slot].clone();
    stored["tempo"] = json!(bpm);
    json!({
        "id": format!("{slot} at {bpm}"), "slot": slot, "what": "change",
        "fingerprint": own["fingerprints"][slot], "stored": stored,
    })
}

/// Send an edit until there is an answer other than to wait.
async fn sent(server: &Running, edit: &Json) -> Json {
    let mut answer = Json::Null;
    until("the edit is answered", async || {
        let said = server.ask("POST /offline-edits", &edit.to_string()).await;
        let Some((status, said)) = said else {
            return false;
        };
        assert_eq!(status, 200, "{said}");
        answer = serde_json::from_str(&said).unwrap();
        answer["answer"] != "wait"
    })
    .await;
    answer
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_edits_arrive_whatever_goes_wrong() {
    let server = Running::new("offline").await;
    let takes = server.ask("GET /offline-edits", "").await.unwrap();
    assert_eq!(takes, (200, r#"{"blocks":true,"takes":true}"#.into()));
    server.tell(json!({"type": "back_up"})).await;
    until("the backup is there", async || {
        server.ask("GET /own-presets", "").await.unwrap().1 != "null"
    })
    .await;
    for (bpm, scene) in [
        (90.0, None),
        (91.0, Some("unplug_while_writing")),
        (92.0, Some("cut_after_writing")),
        (93.0, Some("restart_after_writing")),
    ] {
        // Each begins from what the slot has by then.
        let mut edit = edit_of(&server, 1, bpm).await;
        edit["fingerprint"] = server.print(1).await;
        if let Some(scene) = scene {
            server.done(json!({"do": scene})).await;
            let body = edit.to_string();
            let first = server.ask("POST /offline-edits", &body);
            let _ = timeout(Duration::from_secs(5), first).await;
            until(scene, async || server.real().await["waiting"].is_null()).await;
            server.done(json!({"do": "plug"})).await;
            server.done(json!({"do": "reconnect"})).await;
            until("the server runs", async || {
                server.real().await["is_running"] == true
            })
            .await;
            server.found().await;
        }
        let answer = sent(&server, &edit).await;
        assert_eq!(answer["answer"], "done", "{scene:?}: {answer}");
        assert!(answer["at"].as_i64().unwrap() > 1_700_000_000, "{answer}");
        assert_eq!(answer["fingerprint"], server.print(1).await);
        let stored = server.stage.xl().lock().unwrap().stored[1].1.clone();
        let stored = Preset::parse(&stored.unwrap()).unwrap();
        assert_eq!(stored.tempo(), Some(bpm), "{scene:?}");
    }

    let before = server.print(1).await;
    let mut edit = edit_of(&server, 1, 94.0).await;
    edit["fingerprint"] = before.clone();
    server.done(json!({"do": "rewrite"})).await;
    assert_eq!(sent(&server, &edit).await["answer"], "failed");
    assert_eq!(server.print(1).await, before, "the old version is back");
    server.stage.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn old_versions_and_copies_come_out_of_the_backups() {
    let server = Running::new("versions").await;
    server.tell(json!({"type": "back_up"})).await;
    until("the backup is there", async || {
        server.ask("GET /own-presets", "").await.unwrap().1 != "null"
    })
    .await;
    let mut edit = edit_of(&server, 1, 90.0).await;
    server.done(json!({"do": "change", "slot": 1})).await;
    let answer = sent(&server, &edit).await;
    assert_eq!(
        (&answer["answer"], &answer["why"]),
        (&json!("ask"), &json!("changed"))
    );
    assert_eq!(answer["now"]["fingerprint"], server.print(1).await);

    // The phone's version, beside the one on the pedal and then instead of it.
    edit["slot"] = json!(4);
    edit["only_if_blank"] = json!(true);
    assert_eq!(sent(&server, &edit).await["answer"], "done");
    edit["slot"] = json!(1);
    edit["id"] = json!("instead");
    edit["only_if_blank"] = json!(false);
    edit["replace"] = answer["now"]["fingerprint"].clone();
    assert_eq!(sent(&server, &edit).await["answer"], "done");
    assert_eq!(server.print(1).await, server.print(4).await);

    // A copy that was made offline.
    let mut copy = edit_of(&server, 5, 120.0).await;
    let (_, own) = server.ask("GET /own-presets", "").await.unwrap();
    let own: Json = serde_json::from_str(&own).unwrap();
    copy["stored"] = own["stored"][3].clone();
    assert_eq!(sent(&server, &copy).await["answer"], "done");
    assert_eq!(server.print(5).await, server.print(3).await);

    // One that was changed as well. Without what it was made from, it is another preset.
    let mut changed = edit_of(&server, 6, 120.0).await;
    changed["stored"] = own["stored"][3].clone();
    changed["stored"]["name"] = json!("Faster");
    changed["stored"]["tempo"] = json!(133.0);
    assert_eq!(sent(&server, &changed).await["answer"], "refused");
    changed["copied_from"] = json!("of nothing");
    assert_eq!(sent(&server, &changed).await["answer"], "refused");
    changed["copied_from"] = own["fingerprints"][3].clone();
    assert_eq!(sent(&server, &changed).await["answer"], "done");
    let (_, bytes) = server.stage.xl().lock().unwrap().stored[6].clone();
    let made = Preset::parse(&bytes.unwrap()).unwrap();
    assert_eq!(made.tempo(), Some(133.0));
    assert_eq!(server.print(3).await, own["fingerprints"][3], "left alone");

    // Its snapshots keep their own values of a knob.
    let was = server.stage.xl().lock().unwrap().stored[10].1.clone();
    let by_snapshot = edit_of(&server, 10, 120.0).await;
    let mut moved = by_snapshot.clone();
    moved["stored"]["tempo"] = own["stored"][10]["tempo"].clone();
    moved["stored"]["blocks"][0]["params"][0]["value"] = json!(0.9);
    assert_eq!(sent(&server, &moved).await["answer"], "refused");
    assert_eq!(server.stage.xl().lock().unwrap().stored[10].1, was);
    assert_eq!(sent(&server, &by_snapshot).await["answer"], "done");
    let now = server.stage.xl().lock().unwrap().stored[10].1.clone();
    let list = |bytes: Option<Vec<u8>>| {
        let mut preset = Preset::parse(&bytes.unwrap()).unwrap();
        let all = preset.tone.at_mut(&[10, 10]).unwrap();
        let hx_proto::msgpack::Value::Array(all) = all else {
            panic!("a preset has snapshots")
        };
        let kept = |snapshot: &mut hx_proto::msgpack::Value| snapshot.at_mut(&[2]).cloned();
        all.iter_mut().map(kept).collect::<Vec<_>>()
    };
    assert_eq!(list(now), list(was));

    for (wrong, status) in [
        (json!({}), 422),
        (json!({"id": "", "slot": 1, "what": "delete"}), 400),
        (json!({"id": "a", "slot": 128, "what": "delete"}), 400),
    ] {
        let said = server.ask("POST /offline-edits", &wrong.to_string()).await;
        assert_eq!(said.unwrap().0, status, "{wrong}");
    }
    server.stage.stop().await;
}
