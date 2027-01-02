//! The pretend pedal, the server that has it, and the way to it for the phones. The server can start again while the
//! pedal stays as it is.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use firewalker::backup::Library;
use firewalker::calm::Calm;
use firewalker::connections::Limits;
use firewalker::engine::Engine;
use firewalker::favorites::Favorites;
use firewalker::firmware::Newest;
use firewalker::remote::{Remote, Sounds};
use firewalker::s3::Access;
use firewalker::web;
use hx_proto::msgpack::Value;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::fake::{Rig, Xl, fixture, models};
use crate::phones::Phones;

/// As long as the pedal is asked at a time when it is a real one.
const BURST: Duration = Duration::from_millis(200);

pub struct Stage {
    /// Its backups are in a folder of their own, which goes away with it.
    pub(super) rig: Mutex<Rig>,
    /// What to call the folder.
    name: &'static str,
    pub phones: Phones,
    server: tokio::sync::Mutex<Option<Server>>,
    /// Told once the part that talks to the pedal has panicked.
    broken: Arc<Notify>,
}

/// A server that runs.
struct Server {
    engine: Engine,
    tasks: [JoinHandle<()>; 2],
}

impl Stage {
    /// Everything set up, with the server running.
    pub async fn new(name: &'static str) -> Arc<Self> {
        let stage = Self {
            rig: Mutex::new(Rig::unconnected(name, false, fill)),
            name,
            phones: Phones::new(),
            server: tokio::sync::Mutex::new(None),
            broken: Arc::default(),
        };
        stage.restart().await;
        Arc::new(stage)
    }

    /// The pedal.
    pub fn xl(&self) -> Arc<Mutex<Xl>> {
        self.rig.lock().unwrap().xl.clone()
    }

    /// Start the server, after stopping the one that runs. Its backups stay, and so does the way for the phones.
    pub async fn restart(&self) {
        self.start_again(|_| ()).await;
    }

    /// Have everything as it was at the start, without any backups.
    pub async fn reset(&self) {
        self.start_again(|rig| *rig = Rig::unconnected(self.name, false, fill))
            .await;
        self.phones.set_way(crate::phones::Way::Open);
    }

    /// Stop the server. Nobody has the pedal then.
    pub async fn stop(&self) {
        self.stop_this(&mut *self.server.lock().await).await;
    }

    async fn stop_this(&self, running: &mut Option<Server>) {
        self.phones.lead_to(None);
        let Some(Server { engine, tasks }) = running.take() else {
            return;
        };
        for task in tasks {
            task.abort();
        }
        let stopped = tokio::task::spawn_blocking(move || engine.stop()).await;
        stopped.expect("stopping does not panic");
    }

    /// Stop the server, do this while nothing has the pedal, and start another one.
    async fn start_again(&self, between: impl FnOnce(&mut Rig)) {
        let mut running = self.server.lock().await;
        self.stop_this(&mut running).await;
        let (app, engine) = {
            let mut rig = self.rig.lock().unwrap();
            between(&mut rig);
            server(&mut rig)
        };
        let listener = TcpListener::bind("127.0.0.1:0").await;
        let listener = listener.expect("this computer can reach itself");
        let address = listener.local_addr().expect("it was just opened");
        let (pedal, broken) = (engine.clone(), self.broken.clone());
        let tasks = [
            tokio::spawn(web::serve(listener, app, Limits::default())),
            tokio::spawn(async move {
                pedal.broken().await;
                broken.notify_one();
            }),
        ];
        *running = Some(Server { engine, tasks });
        self.phones.lead_to(Some(address));
    }

    /// Wait until the part that talks to the pedal has panicked.
    pub async fn broken(&self) {
        self.broken.notified().await;
    }
}

/// The app with the pretend pedal of this rig, and what talks to that pedal.
fn server(rig: &mut Rig) -> (Router, Engine) {
    let mut pedal = rig.fresh_pedal();
    pedal.burst = BURST;
    let engine = Engine::start(Box::new(pedal));
    let remote = Remote::start(
        None,
        Path::new("/"),
        Favorites::load(None),
        Sounds::default(),
        Access::default,
        || (),
        Calm::default(),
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
    (web::with_offline_edits(app, true), engine)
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
    put(xl, 10, "By Snapshot", "full-rig", |xl| {
        xl.let_snapshots_move(1, 0);
        for (snapshot, value) in [(2, 0.75), (1, 0.25), (0, 0.5)] {
            xl.choose_snapshot(snapshot);
            xl.turn(1, false, 0, Value::F32(value));
        }
    });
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
