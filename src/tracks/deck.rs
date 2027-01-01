//! What plays at the moment, and what comes out of it, a piece at a time.

use std::sync::Arc;

use super::shelf::{Track, Trainer};
use super::sound::{RATE, Sound};
use super::tempo::{AHEAD, Stretch};

/// Whether there was more of a song.
#[derive(PartialEq)]
enum More {
    Yes,
    NotYet,
    Never,
}

/// How many samples go out at once.
pub(super) const PIECE: usize = RATE / 50;
/// How long the sound takes to fade at each end of a loop, in samples. Without that, it clicks.
const EDGE: usize = RATE / 200;
/// How long it takes from here to the speaker, in samples. Pausing takes as long.
pub(super) const DELAY: usize = RATE * 3 / 10;
/// How fast the volume follows the slider, for each sample.
const FOLLOW: f32 = 0.002;

/// A song that is on.
pub(super) struct Loaded {
    pub id: String,
    /// `None` after it was paused for long, to have the memory for something else.
    pub sound: Option<Arc<Sound>>,
    /// The next sample to take from it.
    pub at: usize,
    length: usize,
    /// From 0 to 1, as the ear hears it.
    volume: f32,
    /// How fast it plays, where 1 is as it was recorded.
    tempo: f64,
    repeat: Option<(usize, usize)>,
    trainer: Option<Trainer>,
    /// How often it went round, for the trainer.
    rounds: usize,
    /// Whether left and right stay apart in any case, as with what the pedal itself played.
    pub is_as_recorded: bool,
}

impl Loaded {
    pub fn new(track: &Track, sound: Arc<Sound>) -> Self {
        let mut loaded = Self {
            id: track.id.clone(),
            sound: Some(sound),
            at: 0,
            length: samples(track.seconds),
            volume: 0.0,
            tempo: 1.0,
            repeat: None,
            trainer: None,
            rounds: 0,
            is_as_recorded: false,
        };
        loaded.follow(track);
        loaded.at = loaded.repeat.map_or(0, |(from, _)| from);
        loaded
    }

    /// Take over what was changed about it.
    pub fn follow(&mut self, track: &Track) {
        // Half way is about half as loud to the ear, which is far less than half of the signal.
        self.volume = (f32::from(track.volume) / 100.0).powi(3);
        self.tempo = f64::from(track.tempo) / 100.0;
        let repeat = track.repeat.map(|[from, to]| (samples(from), samples(to)));
        if (repeat, track.trainer) != (self.repeat, self.trainer) {
            self.rounds = 0;
        }
        (self.repeat, self.trainer) = (repeat, track.trainer);
    }

    /// How fast it plays here, with the trainer.
    pub fn pace(&self) -> f64 {
        let is_in_loop = self.repeat.is_some_and(|(_, to)| self.at < to);
        let Some(Trainer { from, step }) = self.trainer.filter(|_| is_in_loop) else {
            return self.tempo;
        };
        let percent = usize::from(from) + usize::from(step).saturating_mul(self.rounds);
        self.tempo.min(percent as f64 / 100.0)
    }

    /// Whoever goes to the start of the loop, or before it, begins slowly again.
    fn begin_anew(&mut self, at: usize) {
        if self.repeat.is_some_and(|(from, _)| at <= from) {
            self.rounds = 0;
        }
    }

    /// The end of the loop leads to its start.
    fn go_round(&mut self, from: usize) {
        self.at = from;
        self.rounds += 1;
    }
}

fn samples(seconds: f64) -> usize {
    (seconds * RATE as f64).round() as usize
}

#[derive(Default)]
pub(super) struct Deck {
    pub now: Option<Loaded>,
    /// What to change to, once what plays has faded away.
    pub next: Option<Loaded>,
    /// Where to go on in it, the same way.
    jump: Option<usize>,
    pub wants_to_play: bool,
    pub stereo: bool,
    /// Whether sound goes out at the moment.
    pub is_running: bool,
    pub problem: Option<String>,
    pub is_stopping: bool,
    /// How many samples there were since it began, or went on somewhere else.
    since: usize,
    level: f32,
    /// What was taken from the song and did not go out yet.
    stretch: Stretch,
    /// Whether that ends with the silence after the song.
    is_at_end: bool,
}

impl Deck {
    /// The song that is on, or will be in a moment.
    pub fn song(&mut self) -> Option<&mut Loaded> {
        self.next.as_mut().or(self.now.as_mut())
    }

    /// Where the song is by the ear, in seconds.
    pub fn place(&self) -> f64 {
        let at = match (&self.next, &self.now, self.jump) {
            (Some(next), ..) => next.at,
            (None, _, Some(jump)) => jump,
            (None, Some(now), None) if self.is_running => {
                let delay = (DELAY as f64 * now.pace()) as usize + self.stretch.ahead();
                now.at.saturating_sub(self.since.min(delay))
            }
            (None, Some(now), None) => now.at,
            (None, None, None) => 0,
        };
        at as f64 / RATE as f64
    }

    pub fn go_to(&mut self, seconds: f64) {
        let to = samples(seconds.max(0.0));
        if let Some(song) = self.song() {
            song.begin_anew(to);
        }
        if let Some(next) = &mut self.next {
            next.at = to.min(next.length);
        } else if let Some(now) = &mut self.now {
            let to = to.min(now.length);
            if self.is_running {
                self.jump = Some(to);
            } else {
                now.at = to;
            }
        }
    }

    /// Whoever ends a loop here means what is heard now, and by then the song is past that. So go round.
    pub fn go_round(&mut self) {
        let Some((from, to)) = self.song().and_then(|song| song.repeat) else {
            return;
        };
        let at = self.jump.or(self.song().map(|song| song.at));
        if at >= Some(to) {
            self.go_to(from as f64 / RATE as f64);
        }
    }

    /// Get ready to begin, so nothing has to fade away.
    pub fn begin(&mut self) {
        self.is_running = true;
        self.restart();
        self.change();
        self.level = self.now.as_ref().map_or(0.0, |now| now.volume);
    }

    /// Nothing goes out any more.
    pub fn end(&mut self) {
        self.is_running = false;
        self.change();
    }

    /// Forget what was taken and did not go out, as the sound goes on somewhere else.
    fn restart(&mut self) {
        self.stretch = Stretch::default();
        self.is_at_end = false;
        self.since = 0;
    }

    /// Go where it was asked to.
    fn change(&mut self) {
        if let Some(next) = self.next.take() {
            self.level = next.volume; // else it would begin as loud as the one before
            self.now = Some(next);
            self.jump = None;
        }
        if let (Some(to), Some(now)) = (self.jump.take(), &mut self.now) {
            now.at = to;
        }
    }

    /// The next piece, and whether it is the last one.
    pub fn play(&mut self) -> (Vec<[f32; 2]>, bool) {
        let is_last = !self.wants_to_play || self.is_stopping;
        let fades = is_last || self.next.is_some() || self.jump.is_some();
        let mut piece = Vec::with_capacity(PIECE);
        let is_over = self.fill(&mut piece);
        if fades {
            for (at, frame) in piece.iter_mut().enumerate() {
                let rest = (PIECE - at) as f32 / PIECE as f32;
                *frame = frame.map(|sample| sample * rest);
            }
            if let Some(now) = &mut self.now {
                now.at -= self.stretch.ahead().min(self.since); // to go on from here
            }
            self.change();
            self.restart();
            return (piece, is_last);
        }
        if is_over {
            self.wants_to_play = false;
            if let Some(now) = &mut self.now {
                now.at = 0;
            }
        }
        (piece, is_over)
    }

    /// Fill a piece. Says whether the song is over.
    fn fill(&mut self, piece: &mut Vec<[f32; 2]>) -> bool {
        let pace = |now: &Option<Loaded>| now.as_ref().map_or(1.0, Loaded::pace);
        let mut tempo = pace(&self.now);
        let mut more = More::Yes;
        while piece.len() < PIECE && more == More::Yes {
            if let Some(frame) = self.stretch.next(tempo) {
                piece.push(frame);
                continue;
            }
            more = self.take();
            tempo = pace(&self.now); // it may have gone round
        }
        piece.resize(PIECE, [0.0; 2]);
        more == More::Never
    }

    /// Take some more of the song, as loud as it should be.
    fn take(&mut self) -> More {
        let Some(now) = &mut self.now else {
            return More::NotYet;
        };
        let Some(sound) = &now.sound else {
            return More::NotYet;
        };
        // Past the loop, the song goes on to its end.
        let repeat = now.repeat.filter(|(_, to)| now.at < *to);
        let end = repeat.map_or(usize::MAX, |(_, to)| to);
        let some = sound.part(now.at, PIECE.min(end - now.at));
        if some.is_empty() {
            if !sound.is_over(now.at) {
                return More::NotYet; // the rest has not been read
            }
            if let Some((from, _)) = repeat.filter(|(from, _)| *from < now.at) {
                now.go_round(from);
                self.since = 0;
                return More::Yes;
            }
            if self.is_at_end {
                return More::Never;
            }
            // So much is always kept back, and this brings out the last of the song.
            for _ in 0..AHEAD {
                self.stretch.push([0.0; 2]);
            }
            self.is_at_end = true;
            return More::Yes;
        }
        for [left, right] in some {
            self.level += (now.volume - self.level) * FOLLOW;
            let edge = self.since.min(end - now.at).min(EDGE);
            let gain = self.level * edge as f32 / EDGE as f32 / 32768.0;
            let [left, right] = [f32::from(left) * gain, f32::from(right) * gain];
            self.stretch.push(if self.stereo || now.is_as_recorded {
                [left, right]
            } else {
                [f32::midpoint(left, right); 2]
            });
            now.at += 1;
            self.since += 1;
        }
        if let Some((from, to)) = repeat
            && now.at >= to
        {
            now.go_round(from);
            self.since = 0;
        }
        More::Yes
    }
}

#[cfg(test)]
mod tests {
    use super::super::sound::tests::tone;
    use super::*;

    /// A song of one tone on the left, as loud as this.
    fn song(name: &str, seconds: f64, volume: u8, repeat: Option<[f64; 2]>) -> Loaded {
        let file = format!("firewalker-deck-{name}-{}", std::process::id());
        let file = std::env::temp_dir().join(file);
        std::fs::write(&file, tone(48_000, seconds, 1000.0)).unwrap();
        let sound = Arc::new(Sound::default());
        sound.fill(None, &file).unwrap();
        std::fs::remove_file(&file).unwrap();
        let track = Track {
            id: name.into(),
            name: name.into(),
            seconds,
            bytes: 1,
            volume,
            tempo: 100,
            repeat,
            preset: None,
            trainer: None,
        };
        Loaded::new(&track, sound)
    }

    fn playing(song: Loaded) -> Deck {
        let mut deck = Deck {
            now: Some(song),
            wants_to_play: true,
            ..Deck::default()
        };
        deck.begin();
        deck
    }

    fn loudest(piece: &[[f32; 2]], side: usize) -> f32 {
        piece.iter().map(|f| f[side].abs()).fold(0.0, f32::max)
    }

    /// The largest step from one sample to the next. A tone of 1000 Hz has small ones only.
    fn largest_step(sound: &[[f32; 2]]) -> f32 {
        let steps = sound.windows(2).map(|w| (w[1][0] - w[0][0]).abs());
        steps.fold(0.0, f32::max)
    }

    #[test]
    fn a_song_plays_to_its_end_and_begins_anew() {
        let mut deck = playing(song("end", 1.0, 100, None));
        let mut count = 0;
        let mut is_last = false;
        while !is_last {
            let piece;
            (piece, is_last) = deck.play();
            assert_eq!(piece.len(), PIECE);
            count += 1;
        }
        assert_eq!(count, 51, "50 pieces, and one that finds nothing");
        deck.end();
        assert!(!deck.wants_to_play);
        assert_eq!(deck.place(), 0.0);
    }

    #[test]
    fn one_speaker_gets_both_sides_and_headphones_each_its_own() {
        let mut deck = playing(song("sides", 1.0, 100, None));
        deck.play();
        let (mono, _) = deck.play();
        assert!((loudest(&mono, 0) - 0.244).abs() < 0.01);
        assert_eq!(loudest(&mono, 0), loudest(&mono, 1));
        deck.stereo = true;
        for _ in 0..5 {
            deck.play(); // what was taken before is still on its way
        }
        let (stereo, _) = deck.play();
        assert!((loudest(&stereo, 0) - 0.488).abs() < 0.01);
        assert_eq!(loudest(&stereo, 1), 0.0);
    }

    #[test]
    fn the_volume_follows_without_a_step() {
        let mut deck = playing(song("volume", 2.0, 30, None));
        deck.play();
        let quiet = loudest(&deck.play().0, 0);
        assert!(quiet < 0.01, "a new song is quiet: {quiet}");
        deck.now.as_mut().unwrap().volume = 1.0;
        let sound: Vec<_> = (0..10).flat_map(|_| deck.play().0).collect();
        assert!(loudest(&sound[8 * PIECE..], 0) > 0.2);
        assert!(largest_step(&sound) < 0.05);
    }

    #[test]
    fn another_tempo_takes_as_long_as_it_should() {
        for (tempo, pieces) in [(0.5, 200), (0.8, 125), (1.2, 83)] {
            let mut deck = playing(song(&format!("tempo-{tempo}"), 2.0, 100, None));
            deck.now.as_mut().unwrap().tempo = tempo;
            for _ in 0..50 {
                deck.play();
            }
            let place = 0.7 * tempo; // a second went out, and 0.3 of it are still on their way to the ear
            assert!((deck.place() - place).abs() < 0.03, "{}", deck.place());
            let mut count = 50_usize;
            while !deck.play().1 {
                count += 1;
            }
            assert!(count.abs_diff(pieces) < 5, "{tempo}: {count}");
        }
        // It goes on where it was paused, and in a loop.
        let mut deck = playing(song("tempo-pause", 5.0, 100, Some([1.0, 2.0])));
        deck.now.as_mut().unwrap().tempo = 0.5;
        let mut sound: Vec<_> = (0..75).flat_map(|_| deck.play().0).collect();
        deck.wants_to_play = false;
        sound.extend(deck.play().0);
        deck.end();
        assert!((deck.place() - 1.76).abs() < 0.03, "{}", deck.place());
        deck.wants_to_play = true;
        deck.begin();
        sound.extend((0..200).flat_map(|_| deck.play().0));
        assert!(largest_step(&sound) < 0.05);
        assert!((1.0..2.0).contains(&deck.place()));
    }

    #[test]
    fn a_loop_goes_round_without_a_click() {
        let mut deck = playing(song("loop", 3.0, 100, Some([1.0, 1.5103])));
        assert_eq!(deck.place(), 1.0, "it begins where the loop does");
        let sound: Vec<_> = (0..200).flat_map(|_| deck.play().0).collect();
        assert!(deck.wants_to_play, "it does not end");
        assert!(largest_step(&sound) < 0.05);
        assert!((1.0..1.5103).contains(&deck.place()));
        // Every second time round has the same sound at the same place.
        let round = samples(1.5103) - samples(1.0);
        let same = |at: usize| (sound[at][0] - sound[at + round][0]).abs() < 1e-4;
        assert!((RATE..RATE + round).all(same));
        // Whoever goes past it hears the rest.
        deck.go_to(2.0);
        while deck.wants_to_play {
            deck.play();
        }
    }

    #[test]
    fn a_loop_gets_faster_each_time_around() {
        let mut deck = playing(song("trainer", 5.0, 100, Some([1.0, 2.0003])));
        let now = deck.now.as_mut().unwrap();
        now.trainer = Some(Trainer { from: 50, step: 20 });
        now.tempo = 0.8;
        // How many pieces each time around takes, and how fast it is.
        let mut rounds = vec![];
        let mut sound = vec![];
        for _ in 0..5 {
            let pace = deck.now.as_ref().unwrap().pace();
            let round = deck.now.as_ref().unwrap().rounds;
            let mut count = 0_usize;
            while deck.now.as_ref().unwrap().rounds == round {
                sound.extend(deck.play().0);
                count += 1;
            }
            rounds.push((pace, count));
        }
        for ((pace, count), (wanted, pieces)) in
            rounds
                .iter()
                .zip([(0.5, 100), (0.7, 71), (0.8, 62), (0.8, 62), (0.8, 62)])
        {
            assert!(
                (pace - wanted).abs() < 1e-9 && count.abs_diff(pieces) < 10,
                "{rounds:?}"
            );
        }
        assert!(largest_step(&sound) < 0.05, "no click");
        // Elsewhere in the loop it stays as fast, past it the song has its own tempo, and at its start it is
        // slow again.
        for (to, wanted) in [(1.5, 0.8), (3.0, 0.8), (1.0, 0.5)] {
            deck.go_to(to);
            deck.play();
            assert!(
                (deck.now.as_ref().unwrap().pace() - wanted).abs() < 1e-9,
                "{to}"
            );
        }
        // It never gets faster than the song.
        deck.now.as_mut().unwrap().tempo = 0.4;
        assert!((deck.now.as_ref().unwrap().pace() - 0.4).abs() < 1e-9);
    }

    #[test]
    fn a_quiet_song_does_not_begin_as_loud_as_the_one_before() {
        let mut deck = playing(song("loud", 2.0, 100, None));
        for _ in 0..10 {
            deck.play();
        }
        deck.next = Some(song("quiet", 2.0, 30, None));
        deck.play();
        for _ in 0..5 {
            let loud = loudest(&deck.play().0, 0);
            assert!(loud < 0.01, "{loud}");
        }
    }

    #[test]
    fn a_loop_that_ends_where_the_song_is_goes_round() {
        let mut deck = playing(song("round", 5.0, 100, None));
        for _ in 0..100 {
            deck.play();
        }
        let heard = deck.place();
        assert!(heard < 2.0);
        deck.now.as_mut().unwrap().repeat = Some((samples(1.0), samples(heard)));
        deck.go_round();
        deck.play();
        assert!((deck.place() - 1.0).abs() < 0.05, "{}", deck.place());
        // Before its end, it goes on to there.
        deck.now.as_mut().unwrap().repeat = Some((0, samples(4.0)));
        deck.go_round();
        assert!(deck.place() > 0.9);
    }

    #[test]
    fn pausing_and_going_elsewhere_make_no_click() {
        let mut deck = playing(song("jump", 5.0, 100, None));
        let mut sound: Vec<_> = (0..20).flat_map(|_| deck.play().0).collect();
        assert!((deck.place() - 0.1).abs() < 0.001, "the ear is behind");
        deck.go_to(3.0);
        assert_eq!(deck.place(), 3.0);
        sound.extend((0..20).flat_map(|_| deck.play().0));
        assert!((deck.place() - 3.08).abs() < 0.02, "{}", deck.place());
        deck.wants_to_play = false;
        let (last, is_last) = deck.play();
        assert!(is_last && last[PIECE - 1][0].abs() < 0.001);
        sound.extend(last);
        assert!(largest_step(&sound) < 0.05);
        deck.end();
        deck.go_to(99.0);
        assert_eq!(deck.place(), 5.0, "no further than its end");
    }

    #[test]
    fn another_song_takes_over_when_the_first_has_faded() {
        let mut deck = playing(song("first", 2.0, 100, None));
        let mut sound: Vec<_> = (0..10).flat_map(|_| deck.play().0).collect();
        deck.next = Some(song("second", 2.0, 100, None));
        assert_eq!(
            (deck.next.as_ref().unwrap().id.as_str(), deck.place()),
            ("second", 0.0)
        );
        sound.extend((0..10).flat_map(|_| deck.play().0));
        assert_eq!(deck.now.as_ref().unwrap().id, "second");
        assert!(deck.next.is_none() && largest_step(&sound) < 0.05);
    }

    #[test]
    fn it_waits_for_what_has_not_been_read_yet() {
        let mut slow = song("slow", 1.0, 100, None);
        slow.sound = Some(Arc::default());
        let mut deck = playing(slow);
        for _ in 0..5 {
            let (piece, is_last) = deck.play();
            assert!(!is_last && loudest(&piece, 0) == 0.0);
        }
        assert_eq!(deck.place(), 0.0);
    }
}
