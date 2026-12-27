//! Keeps any one device from using up the server: there are only so many
//! connections, and one on which nothing moves is closed.

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::{Instant, Sleep};

/// How long a request may take to arrive.
const REQUEST: Duration = Duration::from_secs(10);
/// How long nothing may move on a connection. The live one hears from the server
/// every few seconds, so only a phone that is gone, or stops taking what it is
/// sent, is this quiet.
const QUIET: Duration = Duration::from_secs(10);
/// Far more than a house full of phones opens, and few enough for a Pi.
const ALL: usize = 512;
/// A browser opens about six at a time, and one more for each open tab.
const FROM_ONE: usize = 64;

/// How much of the server others may use.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// How long a request may take to arrive.
    pub request: Duration,
    /// How long a connection may go without a byte moving either way.
    pub quiet: Duration,
    /// The most connections at once.
    pub all: usize,
    /// The most from one address.
    pub from_one: usize,
    /// Count this computer's own connections too. They are not by default, as
    /// whoever is on it can stop the server anyway.
    pub local_too: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            request: REQUEST,
            quiet: QUIET,
            all: ALL,
            from_one: FROM_ONE,
            local_too: false,
        }
    }
}

/// How many connections there are, by where they come from.
#[derive(Clone)]
pub(crate) struct Seats {
    limits: Limits,
    taken: Arc<Mutex<HashMap<IpAddr, usize>>>,
}

/// One connection's place. Dropping it frees it.
pub(crate) struct Seat {
    from: Option<IpAddr>,
    seats: Seats,
}

impl Seats {
    pub(crate) fn new(limits: Limits) -> Self {
        Self {
            limits,
            taken: Arc::default(),
        }
    }

    /// A place for a connection from this address. `None` if there are too many.
    pub(crate) fn take(&self, from: IpAddr) -> Option<Seat> {
        let from = from.to_canonical();
        let counted = self.limits.local_too || !from.is_loopback();
        if counted {
            let mut taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
            let all: usize = taken.values().sum();
            let theirs = taken.get(&from).copied().unwrap_or(0);
            if all >= self.limits.all || theirs >= self.limits.from_one {
                return None;
            }
            taken.insert(from, theirs + 1);
        }
        Some(Seat {
            from: counted.then_some(from),
            seats: self.clone(),
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let Some(from) = self.from else { return };
        let mut taken = self.seats.taken.lock();
        let taken = taken.as_deref_mut().expect("nothing panics with it");
        if let Some(count) = taken.get_mut(&from) {
            *count -= 1;
            if *count == 0 {
                taken.remove(&from);
            }
        }
    }
}

/// A connection that fails once nothing has moved on it for too long.
pub(crate) struct Watched {
    socket: TcpStream,
    patience: Duration,
    quiet: Pin<Box<Sleep>>,
    _seat: Seat,
}

impl Watched {
    pub(crate) fn new(socket: TcpStream, patience: Duration, seat: Seat) -> Self {
        Self {
            socket,
            patience,
            quiet: Box::pin(tokio::time::sleep(patience)),
            _seat: seat,
        }
    }

    /// Start the wait again after something moved, or give up if it is over.
    fn watch<T>(
        &mut self,
        context: &mut Context<'_>,
        outcome: Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        if outcome.is_ready() {
            let next = Instant::now() + self.patience;
            self.quiet.as_mut().reset(next);
            return outcome;
        }
        match self.quiet.as_mut().poll(context) {
            Poll::Ready(()) => Poll::Ready(Err(io::ErrorKind::TimedOut.into())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl AsyncRead for Watched {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let outcome = Pin::new(&mut this.socket).poll_read(context, buffer);
        this.watch(context, outcome)
    }
}

impl AsyncWrite for Watched {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let outcome = Pin::new(&mut this.socket).poll_write(context, bytes);
        this.watch(context, outcome)
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().socket).poll_flush(context)
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().socket).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_address_cannot_take_every_place() {
        let seats = Seats::new(Limits {
            all: 3,
            from_one: 2,
            ..Limits::default()
        });
        let address = |last| IpAddr::from([192, 168, 1, last]);
        let first = seats.take(address(2)).unwrap();
        let _second = seats.take(address(2)).unwrap();
        assert!(seats.take(address(2)).is_none(), "its share is taken");
        let _third = seats.take(address(3)).unwrap();
        assert!(seats.take(address(4)).is_none(), "there are no more");
        // This computer is not counted.
        assert!(seats.take(IpAddr::from([127, 0, 0, 1])).is_some());
        drop(first);
        assert!(seats.take(address(4)).is_some());
    }
}
