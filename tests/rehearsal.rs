//! Rehearses the tests for the real pedal against the pretend XL at the end of a pretend cable,
//! so that they are known to work before anybody runs them on a real one.

#[expect(dead_code, reason = "the tests of the USB side use the rest")]
mod fake;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use firewalker::backup::Library;
use firewalker::calm::Calm;
use firewalker::device::Device;
use firewalker::engine::Engine;
use firewalker::favorites::Favorites;
use firewalker::firmware::Newest;
use firewalker::offline_edits::Allowed;
use firewalker::remote::{Remote, Sounds};
use firewalker::s3::Access;
use firewalker::sim::SimulatedPedal;
use firewalker::web;
use hx_proto::Preset;
use hx_proto::msgpack::Value;
use hx_proto::rpc::key;
use tokio::net::TcpListener;

use axum::{Extension, Router};
use fake::{Rig, fixture, models};

/// Run the tests against this address, with these options.
async fn battery(address: String, options: &[&str]) -> (bool, String) {
    node(&[&["tests/real/run.mjs", &address], options].concat()).await
}

/// Run a script with Node, and give whether it went well and what it said.
async fn node(args: &[&str]) -> (bool, String) {
    let mut command = Command::new("node");
    command.current_dir(env!("CARGO_MANIFEST_DIR")).args(args);
    let ran = tokio::task::spawn_blocking(move || command.output());
    let Output {
        status,
        stdout,
        stderr,
    } = ran.await.unwrap().expect("Node is needed for this");
    let said = [stdout, stderr].map(|text| String::from_utf8_lossy(&text).into_owned());
    (status.success(), said.concat())
}

/// A server with the pretend XL.
async fn serve(rig: &mut Rig) -> String {
    let (pedal, library) = (calm(rig), Library::new(rig.folder.clone()));
    serve_device(pedal, Some(library), Favorites::load(None)).await
}

/// The pretend XL, for a server.
fn calm(rig: &mut Rig) -> Box<dyn Device> {
    let mut pedal = rig.take_pedal();
    pedal.burst = Duration::from_millis(200);
    Box::new(pedal)
}

/// A server with this pedal, which takes offline edits.
async fn serve_device(
    device: Box<dyn Device>,
    library: Option<Library>,
    favorites: Favorites,
) -> String {
    serve_app(app_with(device, library, favorites).layer(Extension(Allowed { blocks: true }))).await
}

/// The app with this pedal, which takes no offline edits by itself.
fn app_with(device: Box<dyn Device>, library: Option<Library>, favorites: Favorites) -> Router {
    web::router(
        Engine::start(device),
        favorites,
        Some(models()),
        library,
        Newest::from(|| Err("There is no website here.".into())),
        Remote::start(
            None,
            Path::new("/"),
            Favorites::load(None),
            Sounds::default(),
            Access::default,
            || (),
            Calm::default(),
        ),
        None,
    )
}

/// Serve this app, and say where.
async fn serve_app(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

/// The code at the end of the plan.
fn code_in(plan: &str) -> &str {
    let code = plan.split("--go ").nth(1).expect(plan);
    code.split_whitespace().next().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes a few minutes, so GitHub runs it by itself"]
async fn the_real_pedals_tests_leave_it_as_it_was() {
    let mut rig = Rig::unconnected("battery", false, |xl| {
        // Somebody built a sound in 03B and never gave it a name.
        xl.stored[9].1 = Some(fixture("bypassed"));
        // A blank slot can also have a preset without blocks.
        xl.stored[3].1 = Some(fixture("empty"));
        xl.strength = 3;
    });
    let before = rig.xl().stored.clone();
    let settings = rig.xl().settings.clone();
    let address = serve(&mut rig).await;

    let groups = ["--also", "settings,irs,offline"];
    let (went_well, plan) = battery(address.clone(), &groups).await;
    assert!(went_well, "{plan}");
    assert!(plan.contains("only to 01C and 01D"), "{plan}");
    assert_eq!(rig.xl().stored, before, "a plan changes nothing");
    assert!(!rig.folder.exists(), "not even a backup is made");

    let code = code_in(&plan).to_string();
    let (went_well, said) = battery(address.clone(), &["--go", &code]).await;
    assert!(
        !went_well && said.contains("not for this plan"),
        "with other groups: {said}"
    );
    let all = [&groups[..], &["--go", &code]].concat();
    let (went_well, said) = battery(address, &all).await;
    assert!(went_well, "{said}");
    assert!(said.contains("exactly as before"), "{said}");
    for (kind, at_least) in [
        ("Load one with a sound", 1),
        ("Switch a block", 15),
        ("Turn a knob", 15),
        ("Change snapshot", 15),
        ("Move a block", 15),
        ("Undo a move", 15),
        ("After quick taps on a block", 6),
        ("After quick snapshots", 6),
        ("Send an offline edit", 6),
        ("Build and send an edit", 5),
    ] {
        let line = said.lines().find(|line| line.trim().starts_with(kind));
        let often = line.and_then(|line| line.split_whitespace().last()?.parse().ok());
        assert!(
            often >= Some(at_least),
            "{kind} was measured {often:?} times: {said}"
        );
    }
    println!("{said}");
    assert_eq!(rig.xl().stored, before);
    assert_eq!(rig.xl().settings, settings);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes a few minutes, so GitHub runs it by itself"]
async fn sending_offline_edits_is_not_tried_where_it_is_switched_off() {
    let mut rig = Rig::unconnected("switched-off", false, |_| {});
    let before = rig.xl().stored.clone();
    let library = Library::new(rig.folder.clone());
    let address = serve_app(app_with(
        calm(&mut rig),
        Some(library),
        Favorites::load(None),
    ))
    .await;
    let groups = ["--only", "offline"];
    let (went_well, said) = battery(address, &groups).await;
    assert!(!went_well && said.contains("--try-offline-edits"), "{said}");
    assert_eq!(rig.xl().stored, before);
    assert!(!rig.folder.exists(), "not even a backup is made");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes a few minutes, so GitHub runs it by itself"]
async fn no_old_backup_makes_room_for_those_of_a_test() {
    let mut rig = Rig::unconnected("few-backups", false, |_| {});
    let address = serve(&mut rig).await;
    let library = Library::new(rig.folder.clone());
    library.keep_at_most(Some(20)).unwrap();
    let (went_well, said) = battery(address.clone(), &["--only", "offline"]).await;
    assert!(
        !went_well && said.contains("only keeps 20 backups"),
        "{said}"
    );
    let (went_well, plan) = battery(address, &["--only", "look"]).await;
    assert!(went_well && plan.contains("--go "), "{plan}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes a few minutes, so GitHub runs it by itself"]
async fn without_anybody_at_the_phone_nothing_is_wrong_but_nothing_tested() {
    let mut rig = Rig::unconnected("hand", false, |_| {});
    let before = rig.xl().stored.clone();
    let address = serve(&mut rig).await;
    let groups = ["--only", "hand"];
    let (went_well, plan) = battery(address.clone(), &groups).await;
    assert!(
        went_well && plan.contains("do what it asks, and only that"),
        "{plan}"
    );
    let all = [&groups[..], &["--go", code_in(&plan)]].concat();
    let (went_well, said) = battery(address, &all).await;
    assert!(went_well, "{said}");
    assert!(said.contains("Not tested: the app opens"), "{said}");
    assert!(said.contains("exactly as before"), "{said}");
    assert_eq!(rig.xl().stored, before);
}

/// What the real pedal answered, if somebody recorded that: the file in the environment, or the one
/// that is kept with the tests.
fn real_answers() -> Option<PathBuf> {
    let kept = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/real-xl.json");
    let given = std::env::var_os("FIREWALKER_REAL").map(PathBuf::from);
    given.or_else(|| kept.exists().then_some(kept))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes a few minutes, so GitHub runs it by itself"]
async fn the_pretend_pedals_answer_alike() {
    let folder = std::env::temp_dir().join(format!("firewalker-{}-alike", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let file = |name: &str| folder.join(name).to_str().unwrap().to_string();
    let (simulated, pretend) = (file("simulate.json"), file("pretend-xl.json"));

    let mut rig = Rig::unconnected("alike", false, |xl| {
        // Blank, but somebody named its snapshots.
        let mut sound = Preset::parse(&fixture("empty")).unwrap();
        assert!(sound.set_snapshot_name(0, "Private"));
        xl.stored[2].1 = Some(sound.encode());
    });
    let before = rig.xl().stored.clone();
    // Deleting a preset takes its note away, so a slot with one is left alone.
    let favorites = Favorites::load(None);
    favorites.notes.set(9, "Mine").unwrap();
    let mut pedal = rig.take_pedal();
    pedal.burst = Duration::from_millis(200);
    let library = Library::new(rig.folder.clone());
    let real = serve_device(Box::new(pedal), Some(library), favorites).await;
    let simulator = SimulatedPedal::with_models(models());
    let simulator = Box::new(simulator);
    let simulator = serve_device(simulator, None, Favorites::load(None)).await;

    let options = ["--only", "alike", "--keep", &pretend];
    let (went_well, plan) = battery(real.clone(), &options).await;
    assert!(went_well && plan.contains("only to 01C and 01D"), "{plan}");
    let go = [&options[..], &["--go", code_in(&plan)]].concat();
    let script = "tests/real/compare.mjs";
    let record = [script, "--record", &simulator, &simulated];
    let ((went_well, said), (recorded, problem)) =
        tokio::join!(battery(real.clone(), &go), node(&record));
    assert!(went_well && said.contains("exactly as before"), "{said}");
    assert!(recorded, "{problem}");
    assert_eq!(rig.xl().stored, before);

    // Everything refused was refused by the app. Nobody knows what a real one makes of a number it does not have.
    for (_, args) in &rig.xl().requests {
        for (key, most) in [
            (key::PRESET_INDEX, 127),
            (key::BLOCK, 19),
            (key::SNAPSHOT, 3),
            (key::SWITCH, 7),
            (key::MODEL, 5000),
            (key::CC, 127),
        ] {
            let asked = args.get(key).and_then(Value::as_i64);
            assert!(asked.is_none_or(|n| n <= most), "{key} in {args:?}");
        }
    }

    // Nothing of what was in the pedal before is in the recording.
    let text = std::fs::read_to_string(&pretend).unwrap();
    for private in [
        "Full Rig",
        "Bypassed",
        "Private",
        "Mine",
        "Best/IR",
        "12345",
        "127.0.0.1",
        "firewalker",
    ] {
        assert!(!text.contains(private), "{private} is in the recording");
    }
    let (_, refused) = node(&[script, "--record", &real, &file("no.json")]).await;
    assert!(refused.contains("only for --simulate"), "{refused}");

    // All of them are run before any fails, as each says what is different.
    let mut pairs = vec![vec!["--pretend", &pretend, &simulated]];
    let real = real_answers();
    if let Some(real) = &real {
        pairs.push(vec![real.to_str().unwrap(), &pretend, &simulated]);
    }
    let mut are_alike = true;
    for pair in pairs {
        let (is_alike, said) = node(&[&[script][..], &pair].concat()).await;
        println!("{said}");
        are_alike &= is_alike;
    }
    let _ = std::fs::remove_dir_all(&folder);
    assert!(are_alike, "see above for what is different");
}
