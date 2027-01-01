//! The way between the phones and the server. Each connection goes through here, so that the way can be cut, or
//! swallow the answers, without the server knowing.

use std::net::SocketAddr;

use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// What the way is like for every phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    Open,
    /// What phones send arrives, but nothing comes back.
    Mute,
    /// Every connection is closed, new ones too.
    Cut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Now {
    way: Way,
    /// Where the server is. `None` while it is not running.
    server: Option<SocketAddr>,
}

pub struct Phones(watch::Sender<Now>);

impl Phones {
    pub fn new() -> Self {
        let now = Now {
            way: Way::Open,
            server: None,
        };
        Self(watch::Sender::new(now))
    }

    pub fn way(&self) -> Way {
        self.0.borrow().way
    }

    pub fn has_server(&self) -> bool {
        self.0.borrow().server.is_some()
    }

    /// From when this returns, nothing that the way does not allow gets to a phone.
    pub fn set_way(&self, way: Way) {
        self.0.send_modify(|now| now.way = way);
    }

    /// Lead to another server, or to none. Connections to the one before are closed.
    pub fn lead_to(&self, server: Option<SocketAddr>) {
        self.0.send_modify(|now| now.server = server);
    }

    /// Connect whoever calls, until this is dropped.
    pub async fn let_in(&self, listener: &TcpListener) {
        loop {
            if let Ok((phone, _)) = listener.accept().await {
                tokio::spawn(connect(phone, self.0.subscribe()));
            }
        }
    }
}

/// Pass on what a phone and the server say, for as long as the way is there.
async fn connect(phone: TcpStream, mut now: watch::Receiver<Now>) {
    let Now { way, server } = *now.borrow_and_update();
    let Some(address) = server.filter(|_| way != Way::Cut) else {
        return;
    };
    let Ok(server) = TcpStream::connect(address).await else {
        return;
    };
    // Small messages, that are of no use late.
    let _ = (phone.set_nodelay(true), server.set_nodelay(true));
    let (mut from_phone, to_phone) = phone.into_split();
    let (from_server, mut to_server) = server.into_split();
    let asking = async {
        let _ = copy(&mut from_phone, &mut to_server).await;
        // The phone is done, but may still wait for the answer.
        let _ = to_server.shutdown().await;
        std::future::pending::<()>().await;
    };
    let watched = now.clone();
    tokio::select! {
        () = asking => {}
        () = answer(from_server, to_phone, watched) => {}
        _ = now.wait_for(|now| now.way == Way::Cut || now.server != Some(address)) => {}
    }
}

/// Pass on what the server says, unless the way swallows it.
async fn answer(mut server: OwnedReadHalf, mut phone: OwnedWriteHalf, now: watch::Receiver<Now>) {
    let from = server.peer_addr().ok();
    let mut part = vec![0; 16 * 1024];
    while let Ok(length @ 1..) = server.read(&mut part).await {
        // Looked at for each part, as the way may have changed while it was on its way here.
        let Now { way, server } = *now.borrow();
        if way == Way::Cut || server != from {
            return;
        }
        if way == Way::Open && phone.write_all(&part[..length]).await.is_err() {
            return;
        }
    }
}
