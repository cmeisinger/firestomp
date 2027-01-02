//! What was said before something went wrong with the pedal, for the log.
//!
//! A real XL (firmware 3.80) was seen to send messages that end too early or have nothing in them. One also stopped
//! answering in the middle of loading a preset, until its power was pulled. Why is not known for either, so the log
//! shows what was said.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use hx_proto::frame::{ChannelHeader, MSG_DATA, MSG_KEEPALIVE};
use hx_proto::msgpack::Decoder;
use hx_proto::rpc::Message;
use hx_proto::{ChannelId, Frame};
use hx_usb::Error;
use hx_usb::replay::Dir;

use crate::xl::TUNER_OPEN;

/// More than this many, within `LATELY`, is a connection that has gone wrong.
const PUT_UP_WITH: usize = 3;
const LATELY: Duration = Duration::from_secs(10);

/// What comes before each message and says how long it is.
const HEADER: usize = 8;

/// How much of a message the log shows.
const SHOWN: usize = 128;

/// How many of the last things that were said the log shows, without those that are only about the connection.
const LAST: usize = 30;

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

/// Whether all that makes no sense is about the pedal's tuner.
pub(super) fn is_tuner<'a>(said: impl Iterator<Item = &'a (Dir, Vec<u8>)>) -> bool {
    let all = all(said);
    let is_it = |(channel, message): &(u16, Vec<u8>)| {
        *channel == ChannelId::EVENTS.device
            && message.len() == HEADER + TUNER_OPEN.len() + 2
            && message[HEADER..].starts_with(&TUNER_OPEN)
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
    let channel = name_of(channel);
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

/// What a channel is called in the log.
fn name_of(channel: u16) -> &'static str {
    match channel {
        c if c == ChannelId::EVENTS.device => "announcements",
        c if c == ChannelId::DATA.device => "data",
        _ => "control",
    }
}

/// One thing that was said, or several pieces in a row of something long, such as a preset.
struct Said {
    by: String,
    what: Option<String>,
    pieces: usize,
    size: usize,
}

impl Said {
    /// Whether the next one is another piece of the same. Otherwise one long answer would push out what it was for.
    fn goes_on_in(&self, next: &Self) -> bool {
        self.by == next.by && self.what.is_none() && next.what.is_none()
    }

    fn in_words(&self) -> String {
        let Self { by, size, .. } = self;
        match &self.what {
            Some(what) => format!("{by}: {what} ({size} bytes)"),
            None if self.pieces > 1 => format!("{by}: {} pieces ({size} bytes)", self.pieces),
            None => format!("{by}: a piece ({size} bytes)"),
        }
    }
}

/// The last things that were said, in order, each in a few words. What was in them stays out, as it can be somebody's
/// preset.
pub(super) fn last_words<'a>(said: impl Iterator<Item = &'a (Dir, Vec<u8>)>) -> String {
    let mut words: VecDeque<Said> = VecDeque::new();
    let (mut greetings, mut receipts) = (0, 0);
    for (from, transfer) in said {
        for frame in Frame::decode_transfer(transfer).unwrap_or_default() {
            let Some((header, data)) = ChannelHeader::decode(&frame.payload) else {
                continue;
            };
            if header.msg_type & MSG_DATA == 0 {
                match header.msg_type {
                    MSG_KEEPALIVE => greetings += 1,
                    _ => receipts += 1,
                }
                continue;
            }
            let (who, channel) = match from {
                Dir::Out => ("server", frame.dst),
                Dir::In => ("pedal", frame.src),
            };
            let one = Said {
                by: format!("{who}, {}", name_of(channel)),
                what: what_is_in(data),
                pieces: 1,
                size: data.len(),
            };
            if let Some(last) = words.back_mut()
                && last.goes_on_in(&one)
            {
                last.pieces += 1;
                last.size += one.size;
                continue;
            }
            words.push_back(one);
            if words.len() > LAST {
                words.pop_front();
            }
        }
    }
    let words: Vec<String> = words.iter().map(Said::in_words).collect();
    let words = words.join("; ");
    format!("Last said: {words}. Besides, {greetings} greetings and {receipts} receipts.")
}

/// Which request, answer or announcement begins here, if one does and is whole.
fn what_is_in(data: &[u8]) -> Option<String> {
    let body = Decoder::new(data.get(HEADER..)?).value().ok()?;
    match Message::try_from_value(body).ok()? {
        Message::Request { txn, opcode, .. } => Some(format!("request {opcode}, number {txn}")),
        Message::Response { txn, status, .. } => Some(format!("answer {status} to number {txn}")),
        Message::Notification { event, .. } => Some(format!("news {event}")),
        Message::Other(_) => None,
    }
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
            msg_type: MSG_DATA,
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
    fn the_last_words_say_what_it_was_about_and_not_what_was_in_it() {
        let request = Message::Request {
            txn: 1657,
            opcode: 27,
            args: Value::Str("My preset".into()),
        };
        let (_, asked) = transfer(ChannelId::DATA, &[&Encoder::encode(&request.to_value())]);
        let mut frame = Frame::decode_transfer(&asked).unwrap().remove(0);
        std::mem::swap(&mut frame.src, &mut frame.dst);
        let mut payload = vec![];
        let greeting = ChannelHeader {
            seq: 1,
            msg_type: MSG_KEEPALIVE,
            ack: 0,
        };
        greeting.encode_into(&mut payload);
        let greeting = Frame::new(ChannelId::DATA.device, ChannelId::DATA.host, payload);
        let mut said = vec![transfer(ChannelId::EVENTS, &[&announcement()]); LAST + 5];
        said.push((Dir::Out, greeting.encode().unwrap()));
        said.push((Dir::Out, frame.encode().unwrap()));
        let words = last_words(said.iter());
        assert!(
            words.contains("server, data: request 27, number 1657 ("),
            "{words}"
        );
        assert_eq!(
            words.matches("pedal, announcements: news 30").count(),
            LAST - 1
        );
        assert!(
            words.ends_with("Besides, 1 greetings and 0 receipts."),
            "{words}"
        );
        assert!(!words.contains("My preset"), "{words}");
    }

    #[test]
    fn a_long_answer_does_not_push_out_what_it_is_for() {
        let mut said = vec![transfer(ChannelId::EVENTS, &[&announcement()])];
        said.extend(vec![transfer(ChannelId::DATA, &[&[0xc1; 92]]); LAST * 2]);
        let words = last_words(said.iter());
        assert!(
            words.contains("announcements: news 30")
                && words.contains("data: 60 pieces (6000 bytes)"),
            "{words}"
        );
    }

    #[test]
    fn what_it_says_about_its_tuner_is_known() {
        let said = |number: u8| [&TUNER_OPEN[..], &[number, 0x6a]].concat();
        let is_it = |channel, bodies: &[&[u8]]| is_tuner([transfer(channel, bodies)].iter());
        for number in [0x1c, 0x20] {
            assert!(is_it(ChannelId::EVENTS, &[&announcement(), &said(number)]));
        }
        assert!(!is_it(ChannelId::DATA, &[&said(0x1c)]));
        assert!(!is_it(ChannelId::EVENTS, &[&[], &said(0x1c)]));
        assert!(!is_it(ChannelId::EVENTS, &[&said(0x1c), &[]]));
        assert!(!is_it(ChannelId::EVENTS, &[&TUNER_OPEN]));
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
