//! The bytes to and from a pedal on USB.
//!
//! The USB library does this as well, but always leaves a read open. The computer then asks the pedal for news all the
//! time, many thousand times a second. While a track plays, that costs a Raspberry Pi 3 bits of the sound. So this one
//! stops asking then, whenever nobody waits for an answer.
//!
//! Written after hx-usb of tonepush (<https://github.com/crmne/tonepush>), Copyright (c) 2026 Carmine Paolino, MIT
//! License. See NOTICE.

use std::time::Duration;

use hx_proto::{DeviceProfile, EP_IN, EP_OUT, INTERFACE, VENDOR_ID, profile_for};
use hx_usb::replay::{Log, RecordingWire};
use hx_usb::{Error, Result, Session, Wire};
use nusb::transfer::{Buffer, Bulk, In, Out, TransferError};
use nusb::{Endpoint, ErrorKind, Interface, MaybeFuture};

use crate::calm::Calm;

/// The most that comes at once.
const LARGEST: usize = 512;
/// How long a write may take, and how long something that was called off may take to come back.
const WRITE: Duration = Duration::from_secs(2);
const CALL_OFF: Duration = Duration::from_millis(500);
/// Another program may have let go of the pedal only just now.
const CLAIMS: usize = 7;

/// The library knows this text, and takes it for silence.
const SILENCE: &str = "read timed out";

/// One end of a cable.
trait Plug: Send {
    fn send(&mut self, bytes: &[u8]) -> Result<()>;
    /// Ask for what comes next.
    fn ask(&mut self);
    /// What came, if it did in this time. Goes on asking if not.
    fn wait(&mut self, patience: Duration) -> Option<Result<Vec<u8>>>;
    /// Ask no longer. What came of it is there for `wait`.
    fn call_off(&mut self);
}

/// Asks all the time, or only while somebody waits.
struct Listener<P> {
    plug: P,
    calm: Calm,
    is_asking: bool,
}

impl<P: Plug> Listener<P> {
    fn new(plug: P, calm: Calm) -> Self {
        Self {
            plug,
            calm,
            is_asking: false,
        }
    }

    fn silence() -> Result<Vec<u8>> {
        Err(Error::Usb(SILENCE.into()))
    }
}

impl<P: Plug> Wire for Listener<P> {
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        self.plug.send(bytes)
    }

    fn recv(&mut self, patience: Duration) -> Result<Vec<u8>> {
        if !self.is_asking {
            self.plug.ask();
            self.is_asking = true;
        }
        if let Some(came) = self.plug.wait(patience) {
            self.is_asking = false;
            return came;
        }
        if self.calm.is_on() {
            self.plug.call_off();
            // It may have come at the last moment.
            if let Some(came) = self.plug.wait(CALL_OFF) {
                self.is_asking = false;
                if matches!(&came, Ok(bytes) if !bytes.is_empty()) {
                    return came;
                }
            }
        }
        Self::silence()
    }
}

/// A pedal on USB.
struct Usb {
    to: Endpoint<Bulk, Out>,
    from: Endpoint<Bulk, In>,
    /// Nobody else can talk to the pedal while this is there.
    _claim: Interface,
}

impl Plug for Usb {
    fn send(&mut self, bytes: &[u8]) -> Result<()> {
        // One that never came back would be taken for this one.
        if self.to.pending() > 0 {
            return Err(Error::Usb("an earlier write never completed".into()));
        }
        self.to.submit(bytes.to_vec().into());
        let Some(done) = self.to.wait_next_complete(WRITE) else {
            self.to.cancel_all();
            self.to.wait_next_complete(CALL_OFF);
            return Err(Error::Usb("write timed out".into()));
        };
        done.status.map_err(usb)
    }

    fn ask(&mut self) {
        self.from.submit(Buffer::new(LARGEST));
    }

    fn wait(&mut self, patience: Duration) -> Option<Result<Vec<u8>>> {
        let done = self.from.wait_next_complete(patience)?;
        Some(match done.status {
            // What came before it was called off counts as well.
            Ok(()) | Err(TransferError::Cancelled) => Ok(done.buffer.to_vec()),
            Err(error) => Err(usb(error)),
        })
    }

    fn call_off(&mut self) {
        self.from.cancel_all();
    }
}

fn usb(error: impl std::fmt::Display) -> Error {
    Error::Usb(error.to_string())
}

/// Talk to the first pedal on USB, and copy all of it into `said`. `None` if there is no pedal.
pub(super) fn open(
    limit: fn(DeviceProfile) -> DeviceProfile,
    calm: &Calm,
    said: &Log,
) -> Result<Option<Session>> {
    let found = nusb::list_devices().wait().map_err(usb)?;
    let mut pedals = found
        .filter(|device| device.vendor_id() == VENDOR_ID)
        .filter_map(|device| profile_for(device.product_id()).map(|profile| (device, *profile)));
    let Some((device, profile)) = pedals.next() else {
        return Ok(None);
    };
    let begin = || {
        let listener = Listener::new(claim(&device)?, calm.clone());
        let wire = RecordingWire::new(Box::new(listener), said.clone());
        Session::replaying(Box::new(wire), limit(profile))
    };
    match begin() {
        // The pedal does not hear every other beginning.
        Err(Error::Timeout(_) | Error::Protocol(_)) => {
            if let Ok(mut said) = said.lock() {
                said.clear();
            }
            begin().map(Some)
        }
        other => other.map(Some),
    }
}

/// Take hold of the pedal, as HX Edit does: twice, which clears what was said before.
fn claim(device: &nusb::DeviceInfo) -> Result<Usb> {
    let device = device.open().wait().map_err(usb)?;
    drop(claim_once(&device)?);
    let claim = claim_once(&device)?;
    let mut to = claim.endpoint::<Bulk, Out>(EP_OUT).map_err(usb)?;
    let mut from = claim.endpoint::<Bulk, In>(EP_IN).map_err(usb)?;
    // Nothing to clear is fine.
    let _ = to.clear_halt().wait();
    let _ = from.clear_halt().wait();
    Ok(Usb {
        to,
        from,
        _claim: claim,
    })
}

fn claim_once(device: &nusb::Device) -> Result<Interface> {
    let mut tries = 1..CLAIMS;
    loop {
        match device.claim_interface(INTERFACE).wait() {
            Err(error) if error.kind() == ErrorKind::Busy && tries.next().is_some() => {
                std::thread::sleep(Duration::from_millis(50));
            }
            done => return done.map_err(|error| Error::Claim(error.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    const LOOK: Duration = Duration::from_millis(20);

    /// Says what it was told to, one for each `wait`, and counts how often it was asked and called off.
    #[derive(Default)]
    struct Script {
        says: VecDeque<Option<Vec<u8>>>,
        asked: usize,
        called_off: usize,
    }

    impl Plug for Script {
        fn send(&mut self, _: &[u8]) -> Result<()> {
            Ok(())
        }

        fn ask(&mut self) {
            self.asked += 1;
        }

        fn wait(&mut self, _: Duration) -> Option<Result<Vec<u8>>> {
            self.says.pop_front().unwrap_or_default().map(Ok)
        }

        fn call_off(&mut self) {
            self.called_off += 1;
        }
    }

    fn listener(says: &[Option<&[u8]>]) -> Listener<Script> {
        let says = says.iter().map(|said| said.map(<[u8]>::to_vec)).collect();
        let script = Script {
            says,
            ..Script::default()
        };
        Listener::new(script, Calm::default())
    }

    fn is_silent(heard: &Result<Vec<u8>>) -> bool {
        matches!(heard, Err(Error::Usb(text)) if text == SILENCE)
    }

    #[test]
    fn it_goes_on_asking_when_nothing_plays() {
        let mut wire = listener(&[None, None, Some(b"news")]);
        assert!(is_silent(&wire.recv(LOOK)));
        assert!(is_silent(&wire.recv(LOOK)));
        assert_eq!(wire.recv(LOOK).unwrap(), b"news");
        assert_eq!((wire.plug.asked, wire.plug.called_off), (1, 0));
    }

    #[test]
    fn it_stops_asking_after_each_wait_while_something_plays() {
        // Nothing, and nothing came of calling that off.
        let mut wire = listener(&[None, Some(b""), Some(b"news"), None, Some(b"")]);
        let _kept = wire.calm.keep();
        assert!(is_silent(&wire.recv(LOOK)));
        assert_eq!((wire.plug.asked, wire.plug.called_off), (1, 1));
        // It never says so without asking.
        assert_eq!(wire.recv(LOOK).unwrap(), b"news");
        assert!(is_silent(&wire.recv(LOOK)));
        assert_eq!((wire.plug.asked, wire.plug.called_off), (3, 2));
    }

    #[test]
    fn what_comes_at_the_last_moment_is_not_lost() {
        let mut wire = listener(&[None, Some(b"late")]);
        let _kept = wire.calm.keep();
        assert_eq!(wire.recv(LOOK).unwrap(), b"late");
        assert!(!wire.is_asking);
    }

    #[test]
    fn a_read_that_does_not_come_back_is_still_waited_for() {
        let mut wire = listener(&[None, None, Some(b"late")]);
        let _kept = wire.calm.keep();
        assert!(is_silent(&wire.recv(LOOK)));
        assert_eq!(wire.recv(LOOK).unwrap(), b"late");
        assert_eq!(wire.plug.asked, 1);
    }
}
