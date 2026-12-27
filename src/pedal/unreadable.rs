//! What the pedal says that makes no sense. A real XL (firmware 3.80) was seen to send
//! messages that end too early or have nothing in them. Why is not known, so the log
//! shows what they were.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use hx_proto::frame::ChannelHeader;
use hx_proto::msgpack::Decoder;
use hx_proto::rpc::Message;
use hx_proto::{ChannelId, Frame};
use hx_usb::Error;
use hx_usb::replay::Dir;

/// More than this many, within `LATELY`, is a connection that has gone wrong.
const PUT_UP_WITH: usize = 3;
const LATELY: Duration = Duration::from_secs(10);

/// What comes before each message and says how long it is.
const HEADER: usize = 8;

/// How much of a message the log shows.
const SHOWN: usize = 128;

/// When there was one lately.
#[derive(Default)]
pub(super) struct Unreadable(VecDeque<Instant>);

impl Unreadable {
    /// Count one more. False if there have been too many.
    pub(super) fn bear(&mut self, now: Instant) -> bool {
        self.0.retain(|then| now.duration_since(*then) < LATELY);
        self.0.push_back(now);
        self.0.len() <= PUT_UP_WITH
    }
}

/// Whether one message made no sense, and those after it can still be read. How long each
/// is comes before it, so the USB library steps over it. It only gives a sentence.
pub(super) fn is_one_message(error: &Error) -> bool {
    matches!(error, Error::Protocol(problem)
        if problem.starts_with("stream message is not MessagePack")
            || problem.starts_with("malformed RPC message"))
}

/// What an XL announces while its tuner is open, without the 8 bytes before it. The value at the end is
/// missing, which makes it unreadable. The number before that changes.
const TUNER: [u8; 10] = [0x82, 0x69, 0x16, 0x6a, 0x84, 0x52, 0x00, 0x44, 0x0b, 0x79];

/// Whether all that makes no sense is about the pedal's tuner.
pub(super) fn is_tuner<'a>(said: impl Iterator<Item = &'a (Dir, Vec<u8>)>) -> bool {
    let all = all(said);
    let is_it = |(channel, message): &(u16, Vec<u8>)| {
        *channel == ChannelId::EVENTS.device
            && message.len() == HEADER + TUNER.len() + 2
            && message[HEADER..].starts_with(&TUNER)
    };
    !all.is_empty() && all.iter().all(is_it)
}

/// The messages that make no sense, each with its channel. Finds none on a channel if one began before `said`.
fn all<'a>(said: impl Iterator<Item = &'a (Dir, Vec<u8>)>) -> Vec<(u16, Vec<u8>)> {
    let mut streams: BTreeMap<u16, Vec<u8>> = BTreeMap::new();
    for (_, transfer) in said.filter(|(from, _)| *from == Dir::In) {
        for frame in Frame::decode_transfer(transfer).unwrap_or_default() {
            if let Some((header, data)) = ChannelHeader::decode(&frame.payload)
                && header.has_data()
            {
                streams.entry(frame.src).or_default().extend(data);
            }
        }
    }
    let mut found = vec![];
    for (channel, stream) in &streams {
        found.extend(all_in(stream).map(|message| (*channel, message.to_vec())));
    }
    found
}

/// The first message that makes no sense, for the log. Finds nothing if it began before `said`.
pub(super) fn describe<'a>(said: impl Iterator<Item = &'a (Dir, Vec<u8>)>) -> String {
    let Some((channel, message)) = all(said).into_iter().next() else {
        return "What it was is not known.".into();
    };
    let channel = match channel {
        c if c == ChannelId::EVENTS.device => "announcements",
        c if c == ChannelId::DATA.device => "data",
        _ => "control",
    };
    let bytes: Vec<String> = message
        .iter()
        .take(SHOWN)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let more = if message.len() > SHOWN { " …" } else { "" };
    format!(
        "{} bytes on the {channel} channel: {}{more}",
        message.len(),
        bytes.join(" ")
    )
}

/// The messages in a stream that make no sense, each with the 8 bytes before it that
/// say how long it is.
fn all_in(mut stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let messages = std::iter::from_fn(move || {
        let length = stream.get(4..HEADER)?.try_into().ok()?;
        let end = HEADER.checked_add(u32::from_le_bytes(length) as usize)?;
        let message = stream.get(..end)?;
        stream = &stream[end..];
        Some(message)
    });
    messages.filter(|message| {
        let body = Decoder::new(&message[HEADER..]).value().ok();
        body.and_then(|body| Message::try_from_value(body).ok())
            .is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hx_proto::msgpack::{Encoder, Value};

    /// A transfer with these messages on a channel, as the pedal sends it.
    fn transfer(channel: ChannelId, bodies: &[&[u8]]) -> (Dir, Vec<u8>) {
        let mut payload = vec![];
        let header = ChannelHeader {
            seq: 1,
            msg_type: hx_proto::frame::MSG_DATA,
            ack: 0,
        };
        header.encode_into(&mut payload);
        for body in bodies {
            payload.extend([0; 4]);
            payload.extend((body.len() as u32).to_le_bytes());
            payload.extend(*body);
        }
        let frame = Frame::new(channel.host, channel.device, payload);
        (Dir::In, frame.encode().unwrap())
    }

    fn announcement() -> Vec<u8> {
        let message = Message::Notification {
            event: 30,
            args: Value::Nil,
        };
        Encoder::encode(&message.to_value())
    }

    #[test]
    fn a_message_that_makes_no_sense_is_shown() {
        let whole = announcement();
        let said = [
            transfer(ChannelId::DATA, &[&whole]),
            transfer(ChannelId::EVENTS, &[&whole, &[], &whole]),
        ];
        assert_eq!(
            describe(said.iter()),
            "8 bytes on the announcements channel: 00 00 00 00 00 00 00 00"
        );
        let short = &whole[..whole.len() - 1];
        let said = [transfer(ChannelId::DATA, &[short])];
        let shown = describe(said.iter());
        assert!(shown.contains("on the data channel"), "{shown}");
        let long = [0xc1; 200];
        let said = [transfer(ChannelId::CONTROL, &[&long])];
        let shown = describe(said.iter());
        assert!(
            shown.starts_with("208 bytes on the control") && shown.ends_with("c1 …"),
            "{shown}"
        );
    }

    #[test]
    fn what_it_says_about_its_tuner_is_known() {
        let said = |number: u8| [&TUNER[..], &[number, 0x6a]].concat();
        let is_it = |channel, bodies: &[&[u8]]| is_tuner([transfer(channel, bodies)].iter());
        for number in [0x1c, 0x20] {
            assert!(is_it(ChannelId::EVENTS, &[&announcement(), &said(number)]));
        }
        assert!(!is_it(ChannelId::DATA, &[&said(0x1c)]));
        assert!(!is_it(ChannelId::EVENTS, &[&[], &said(0x1c)]));
        assert!(!is_it(ChannelId::EVENTS, &[&said(0x1c), &[]]));
        assert!(!is_it(ChannelId::EVENTS, &[&TUNER]));
        assert!(!is_it(ChannelId::EVENTS, &[&announcement()]));
    }

    #[test]
    fn nothing_is_shown_if_all_of_it_makes_sense() {
        let said = [
            transfer(ChannelId::EVENTS, &[&announcement()]),
            (Dir::In, vec![1, 2]),
            (Dir::Out, transfer(ChannelId::EVENTS, &[&[]]).1),
        ];
        assert_eq!(describe(said.iter()), "What it was is not known.");
    }

    #[test]
    fn too_many_at_once_are_too_many() {
        let start = Instant::now();
        let mut unreadable = Unreadable::default();
        for _ in 0..PUT_UP_WITH {
            assert!(unreadable.bear(start));
        }
        assert!(!unreadable.bear(start));
        assert!(unreadable.bear(start + LATELY), "that was a while ago");
    }

    #[test]
    fn only_a_message_that_can_be_stepped_over_is_one() {
        let protocol = |problem: &str| Error::Protocol(problem.into());
        assert!(is_one_message(&protocol(
            "stream message is not MessagePack: unexpected end of buffer"
        )));
        assert!(is_one_message(&protocol("malformed RPC message: no type")));
        assert!(!is_one_message(&protocol(
            "stream message declares 9999999 bytes"
        )));
        assert!(!is_one_message(&Error::Timeout(1000)));
    }
}
