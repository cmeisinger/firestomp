//! Impulse responses on the pedal: which there are, and renaming and deleting them.

use std::time::{Duration, Instant};

use super::link::Link;
use crate::backup::{Kind, Library};
use crate::device::Result;
use crate::responses::{NOT_THAT_RESPONSE, Response};

/// How long the pedal gets to delete one.
const PATIENCE: Duration = Duration::from_secs(5);
/// How often to look whether it did.
const LOOK: Duration = Duration::from_millis(300);

/// Which there are, by slot.
pub(super) fn read(link: &mut Link) -> hx_usb::Result<Vec<Response>> {
    let listed = link.responses()?.into_iter();
    let mut responses: Vec<Response> = listed
        .filter_map(|(slot, name)| {
            let slot = u8::try_from(slot).ok()?;
            Some(Response { slot, name })
        })
        .collect();
    responses.sort_by_key(|response| response.slot);
    Ok(responses)
}

/// Whether a slot has one of this name.
fn holds(link: &mut Link, slot: u8, name: &str) -> hx_usb::Result<bool> {
    let there = read(link)?;
    Ok(there.iter().any(|r| r.slot == slot && r.name == name))
}

/// Give one another name, if it is still called what it `was`.
pub(super) fn rename(
    link: &mut Link,
    slot: u8,
    was: &str,
    name: &str,
) -> hx_usb::Result<Result<()>> {
    if !holds(link, slot, was)? {
        return Ok(Err(NOT_THAT_RESPONSE.into()));
    }
    link.rename_response(slot.into(), name)?;
    Ok(if holds(link, slot, name)? {
        Ok(())
    } else {
        Err("The pedal did not take that name.".into())
    })
}

/// Empty a slot, if it still holds the one of this `name`, once a copy of that is
/// among the backups. Then see that it happened.
pub(super) fn delete(
    link: &mut Link,
    library: &Library,
    device: &str,
    slot: u8,
    name: &str,
) -> hx_usb::Result<Result<()>> {
    if !holds(link, slot, name)? {
        return Ok(Err(NOT_THAT_RESPONSE.into()));
    }
    let samples = link.response(slot.into())?;
    let copy = || {
        let mut copy = library.begin(device, Kind::Replaced)?;
        copy.add_response(slot.into(), name, &samples)?;
        copy.finish()
    };
    if let Err(problem) = copy() {
        return Ok(Err(format!(
            "Not deleted, because it could not be copied first. {problem}"
        )));
    }
    link.clear_response(slot.into())?;
    let give_up = Instant::now() + PATIENCE;
    while read(link)?.iter().any(|response| response.slot == slot) {
        if Instant::now() > give_up {
            return Ok(Err("The pedal did not delete that IR.".into()));
        }
        std::thread::sleep(LOOK);
    }
    Ok(Ok(()))
}
