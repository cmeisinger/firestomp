//! Mutes the pedal while somebody tunes, by opening its own tuner.
//!
//! The pedal has one command for that, and it only switches: the same one opens and closes the tuner, whatever
//! comes with it, and nothing says which of the two it was. But with its tuner open, what the pedal sends over USB is
//! completely silent, and otherwise there is always a little noise. So this listens for what became of it, and
//! sends nothing to a pedal that is silent already: its tuner may be open, and would close.

use serde::Serialize;

/// How many pieces of sound the pedal gets for opening or closing its tuner. There are 50 a second.
const SETTLE: usize = 35;
/// So many pieces in a row are no accident.
const SURE: usize = 10;
/// How long to wait after a command that may have opened the tuner again, as the pedal can miss one that comes soon.
const REOPENED: usize = 100;
/// How often to tell the tuner to close, at most, while nothing is heard. The pedal can miss the command. Has to be
/// odd: if the pedal got every one of them, and is silent for another reason, its tuner is closed in the end.
const CLOSINGS: usize = 3;

/// Whether the pedal is muted, for the phones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mute {
    #[default]
    Off,
    On,
    /// It was silent before, so nothing was done.
    Silent,
    /// The command did not silence it, or did not get there.
    Failed,
}

/// Decides when to send the command.
#[derive(Default)]
pub struct Muting {
    pub now: Mute,
    /// Whether it did go silent after it was muted.
    is_sure: bool,
    /// Whether the command to open it was sent a second time.
    is_second: bool,
    /// How often its tuner was told to close since it was opened.
    closing: usize,
    /// How many more pieces to wait for before listening to what came of the command.
    wait: usize,
    /// How many pieces in a row were silent, and how many were not.
    silent: usize,
    loud: usize,
}

impl Muting {
    /// Take in whether the newest piece was silent, and whether people want it muted.
    /// Says whether to send the command now.
    pub fn step(&mut self, is_silent: bool, is_wanted: bool) -> bool {
        if is_silent {
            (self.silent, self.loud) = (self.silent + 1, 0);
        } else {
            (self.silent, self.loud) = (0, self.loud + 1);
        }
        if self.wait > 0 {
            self.wait -= 1;
            // There was sound before the command, so silence comes from the tuner.
            self.is_sure |= self.now == Mute::On && self.closing == 0 && is_silent;
            if self.wait == 0 && (self.closing > 0 || !self.is_sure) {
                (self.silent, self.loud) = (0, 0);
            }
            return false;
        }
        match (self.now, is_wanted) {
            // It was told to close. It counts as muted until it is heard again.
            (Mute::On, _) if self.closing > 0 => self.has_closed(),
            (Mute::On, false) if self.silent >= SURE => self.close(),
            (Mute::On, true) if self.silent >= SURE => {
                self.is_sure = true;
                false
            }
            // Somebody closed it on the pedal.
            (Mute::On, _) if self.loud >= SURE && self.is_sure => {
                self.now = Mute::Off;
                false
            }
            // The pedal missed the command, or its tuner lets the sound through. A second one opens it, or closes
            // it again. What is heard then says which.
            (Mute::On, _) if self.loud >= SURE && !self.is_second => {
                self.is_second = true;
                self.send()
            }
            (Mute::On, _) if self.loud >= SURE => {
                self.now = if is_wanted { Mute::Failed } else { Mute::Off };
                false
            }
            (Mute::Off | Mute::Silent | Mute::Failed, true) if self.loud >= SURE => {
                self.now = Mute::On;
                (self.is_sure, self.is_second) = (false, false);
                self.send()
            }
            (Mute::Off | Mute::Failed, true) if self.silent >= SURE => {
                self.now = Mute::Silent;
                false
            }
            (Mute::Silent, false) if self.loud >= SURE => {
                self.now = Mute::Off;
                false
            }
            _ => false,
        }
    }

    /// Listen for what became of closing the tuner. Says whether to send the command again.
    fn has_closed(&mut self) -> bool {
        if self.loud >= SURE {
            (self.now, self.closing) = (Mute::Off, 0);
        } else if self.silent >= SURE {
            if self.closing < CLOSINGS {
                return self.close();
            }
            (self.now, self.closing) = (Mute::Silent, 0);
        }
        false
    }

    fn close(&mut self) -> bool {
        self.closing += 1;
        self.send();
        if self.closing == 2 {
            self.wait = REOPENED;
        }
        true
    }

    /// Whether the pedal's tuner is open because of this, and nothing was sent to close it.
    pub fn is_ours(&self) -> bool {
        // The first sound after the silence means that somebody closed it on the pedal.
        self.now == Mute::On && self.closing == 0 && !(self.is_sure && self.loud > 0)
    }

    /// The command could not be sent.
    pub fn not_sent(&mut self) {
        match self.now {
            // It is still muted, and tries again after the wait.
            Mute::On if self.closing > 0 => self.closing -= 1,
            Mute::On => {
                self.now = Mute::Failed;
                self.wait = 0;
            }
            // Its tuner is still open, but lets the sound through.
            Mute::Off => self.now = Mute::On,
            Mute::Silent | Mute::Failed => {}
        }
    }

    fn send(&mut self) -> bool {
        (self.wait, self.silent, self.loud) = (SETTLE, 0, 0);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pedal whose tuner is open or not, and mutes or not.
    struct Pedal {
        muting: Muting,
        is_wanted: bool,
        is_open: bool,
        does_mute: bool,
        /// Without the tuner, too.
        is_silent: bool,
        is_deaf: bool,
        /// Which of the commands it misses, though they were sent.
        misses: Vec<usize>,
        tries: usize,
        sent: usize,
    }

    impl Pedal {
        fn new() -> Self {
            Self {
                muting: Muting::default(),
                is_wanted: false,
                is_open: false,
                does_mute: true,
                is_silent: false,
                is_deaf: false,
                misses: vec![],
                tries: 0,
                sent: 0,
            }
        }

        /// Let so many pieces go by, as the server does.
        fn run(&mut self, pieces: usize) -> Mute {
            for _ in 0..pieces {
                let before = self.muting.now;
                let is_silent = self.is_silent || self.is_open && self.does_mute;
                if self.muting.step(is_silent, self.is_wanted) {
                    if self.is_deaf {
                        self.muting.not_sent();
                    } else {
                        self.tries += 1;
                        if !self.misses.contains(&self.tries) {
                            self.is_open = !self.is_open;
                            self.sent += 1;
                        }
                    }
                }
                self.is_wanted &= self.muting.now == before || self.muting.now == Mute::On;
            }
            self.muting.now
        }

        fn mute(&mut self) -> Mute {
            self.is_wanted = true;
            self.run(100)
        }

        /// Everybody goes away. Says whether the tuner is open afterwards.
        fn leave(&mut self) -> bool {
            self.is_wanted = false;
            for _ in 0..300 {
                self.run(1);
                if self.muting.now != Mute::On {
                    break;
                }
            }
            assert!(!self.muting.is_ours());
            self.is_open
        }
    }

    #[test]
    fn it_is_muted_and_heard_again() {
        let mut pedal = Pedal::new();
        assert_eq!(pedal.run(100), Mute::Off);
        assert_eq!(pedal.sent, 0);
        assert_eq!(pedal.mute(), Mute::On);
        assert!(pedal.is_open && pedal.sent == 1);
        pedal.is_wanted = false;
        assert_eq!(pedal.run(100), Mute::Off);
        assert!(!pedal.is_open && pedal.sent == 2);
    }

    #[test]
    fn leaving_at_any_moment_leaves_its_tuner_closed() {
        for does_mute in [true, false] {
            for pieces in 0..200 {
                let mut pedal = Pedal::new();
                pedal.does_mute = does_mute;
                pedal.is_wanted = true;
                pedal.run(pieces);
                assert!(!pedal.leave(), "after {pieces}, {does_mute}");
                pedal.is_wanted = false;
                pedal.run(pieces);
                assert!(!pedal.leave(), "after {pieces} and {pieces}, {does_mute}");
            }
        }
    }

    #[test]
    fn a_pedal_that_misses_the_command_gets_it_again() {
        for misses in [&[][..], &[1], &[2], &[3], &[1, 3], &[2, 3]] {
            for pieces in 0..150 {
                let mut pedal = Pedal::new();
                (pedal.misses, pedal.is_wanted) = (misses.to_vec(), true);
                pedal.run(pieces);
                assert!(!pedal.leave(), "after {pieces}, missed {misses:?}");
            }
        }
        let mut pedal = Pedal::new();
        pedal.misses = vec![1];
        assert_eq!(pedal.mute(), Mute::On, "the second one opens it");
    }

    #[test]
    fn the_tuner_is_closed_if_the_sound_stays_away_for_another_reason() {
        let mut pedal = Pedal::new();
        pedal.mute();
        pedal.is_silent = true;
        assert!(!pedal.leave());
        assert_eq!(pedal.muting.now, Mute::Silent);
        assert_eq!(pedal.sent, 4);
    }

    #[test]
    fn it_is_not_told_to_close_before_it_had_time_to_open() {
        let mut pedal = Pedal::new();
        pedal.is_wanted = true;
        pedal.run(SURE);
        assert_eq!(pedal.sent, 1);
        pedal.is_wanted = false;
        pedal.run(SETTLE);
        assert_eq!(pedal.sent, 1);
        assert_eq!(pedal.run(100), Mute::Off);
        assert_eq!(pedal.sent, 2);
    }

    #[test]
    fn a_pedal_that_is_silent_already_is_left_alone() {
        for (is_open, is_silent) in [(true, false), (false, true)] {
            let mut pedal = Pedal::new();
            (pedal.is_open, pedal.is_silent) = (is_open, is_silent);
            assert_eq!(pedal.mute(), Mute::Silent);
            assert_eq!(pedal.leave(), is_open);
            (pedal.is_open, pedal.is_silent) = (false, false);
            assert_eq!(pedal.run(100), Mute::Off, "it was closed there");
            assert_eq!(pedal.sent, 0);
            assert_eq!(pedal.mute(), Mute::On);
        }
    }

    #[test]
    fn somebody_who_closes_it_on_the_pedal_is_not_muted_again() {
        for pieces in 1..100 {
            let mut pedal = Pedal::new();
            pedal.mute();
            pedal.is_open = false;
            pedal.run(pieces);
            assert!(!pedal.leave(), "after {pieces}");
            pedal.is_wanted = false;
            assert_eq!(pedal.run(100), Mute::Off);
            assert!(!pedal.is_open && pedal.sent == 1);
        }
    }

    #[test]
    fn it_can_be_closed_on_the_pedal_right_after_it_opened() {
        // One piece after the command it is heard to be open. The moment itself cannot be told apart.
        for pieces in SURE + 1..100 {
            let mut pedal = Pedal::new();
            pedal.is_wanted = true;
            pedal.run(pieces);
            assert!(pedal.is_open);
            pedal.is_open = false;
            assert_eq!(pedal.run(100), Mute::Off, "after {pieces}");
            assert!(!pedal.is_open && !pedal.leave(), "after {pieces}");
        }
    }

    #[test]
    fn a_tuner_that_lets_the_sound_through_is_closed_again() {
        let mut pedal = Pedal::new();
        pedal.does_mute = false;
        assert_eq!(pedal.mute(), Mute::Failed);
        assert!(!pedal.is_open && pedal.sent == 2);
        assert_eq!(pedal.run(100), Mute::Failed, "it is not tried unasked");
        assert_eq!(pedal.sent, 2);
        pedal.does_mute = true;
        assert_eq!(pedal.mute(), Mute::On);
    }

    #[test]
    fn a_command_that_does_not_get_there_is_no_mute_and_is_sent_again_to_end_one() {
        let mut pedal = Pedal::new();
        pedal.is_deaf = true;
        assert_eq!(pedal.mute(), Mute::Failed);
        pedal.is_deaf = false;
        assert_eq!(pedal.mute(), Mute::On);
        pedal.is_deaf = true;
        pedal.is_wanted = false;
        assert_eq!(pedal.run(100), Mute::On, "nobody is told that it is heard");
        pedal.is_deaf = false;
        assert_eq!(pedal.run(100), Mute::Off);
        assert!(!pedal.is_open);
    }
}
