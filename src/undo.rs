//! Taking back what was changed in the preset that is playing, and doing it again.

use std::time::{Duration, Instant};

use crate::assignments::End;

/// How many changes can be taken back.
const MOST: usize = 50;
/// Whoever goes on turning a control within this time is still making the same change.
const PAUSE: Duration = Duration::from_secs(1);

/// Why there is no step to take.
pub const NOTHING_THERE: &str = "There is nothing to undo or redo.";

/// Which way to go through the changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Take the last change back.
    Back,
    /// Make the one that was taken back again.
    Forth,
}

/// What is being turned, which sends many values for one change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turning {
    /// A control, by its block and number.
    Control(u32, u32),
    /// One end of how far a control is moved.
    Travel(u32, u32, End),
    Tempo,
    /// One model after another in this block, to hear which is best. That may take a while.
    Model(u32),
    /// Anything on the pedal itself. It does not say what.
    OnThePedal,
}

/// The preset that is playing as it was around each change to it.
#[derive(Debug)]
pub struct History<T> {
    before: Vec<T>,
    after: Vec<T>,
    /// As it was before a change that is being made.
    coming: Option<T>,
    turned: Option<(Turning, Instant)>,
    /// What is being made is more of the last change.
    is_more: bool,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            before: vec![],
            after: vec![],
            coming: None,
            turned: None,
            is_more: false,
        }
    }
}

impl<T> History<T> {
    /// Whether this is more of the last change, which is then not kept again.
    pub fn goes_on(&mut self, turning: Option<Turning>, now: Instant) -> bool {
        let last = self.turned.take();
        self.turned = turning.map(|what| (what, now));
        let is_same = |(what, at)| {
            let in_time = matches!(what, Turning::Model(_)) || now.duration_since(at) < PAUSE;
            Some(what) == turning && in_time
        };
        self.is_more = self.can(Way::Back) && last.is_some_and(is_same);
        self.is_more
    }

    /// Something is about to change. `None` if nobody knows what is playing.
    pub fn begin(&mut self, before: Option<T>) {
        self.coming = before;
    }

    /// It has changed, or it has not.
    pub fn end(&mut self, worked: bool) {
        let coming = self.coming.take();
        let is_more = std::mem::take(&mut self.is_more);
        if !worked {
            // What it would have been more of is still the last change.
            if !is_more {
                self.turned = None;
            }
        } else if let Some(before) = coming {
            if self.before.len() == MOST {
                self.before.remove(0);
            }
            self.before.push(before);
            self.after.clear();
        }
    }

    /// Whatever comes next is a change of its own, as this was saved.
    pub fn rest(&mut self) {
        self.turned = None;
    }

    /// How it was before all of this, if it was the last thing to be turned.
    pub fn before_run(&self, turning: Turning) -> Option<&T> {
        let is_last = self.turned.is_some_and(|(what, _)| what == turning);
        self.before.last().filter(|_| is_last)
    }

    /// How it was before the change that is being made, unless that is more of the last one.
    pub fn just_before(&self) -> Option<&T> {
        self.coming.as_ref()
    }

    /// How it was before the change that is being made, with all that it is more of.
    pub fn start(&self) -> Option<&T> {
        self.coming.as_ref().or(self.before.last())
    }

    /// Whether there is anything that way.
    pub fn can(&self, way: Way) -> bool {
        self.next(way).is_some()
    }

    /// What to play for a step that way.
    pub fn next(&self, way: Way) -> Option<&T> {
        match way {
            Way::Back => self.before.last(),
            Way::Forth => self.after.last(),
        }
    }

    /// That step was taken, and this `was` playing before it.
    pub fn went(&mut self, way: Way, was: T) {
        self.turned = None;
        let (from, to) = match way {
            Way::Back => (&mut self.before, &mut self.after),
            Way::Forth => (&mut self.after, &mut self.before),
        };
        from.pop();
        to.push(was);
    }

    /// Something is true of all that was kept, such as that none of it is what is stored now.
    pub fn mark(&mut self, mark: impl FnMut(&mut T)) {
        self.before.iter_mut().chain(&mut self.after).for_each(mark);
    }

    /// Another preset is playing, so there is nothing to go back to.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Make a change to `playing`.
    fn change(history: &mut History<u32>, playing: &mut u32, to: u32) {
        history.begin(Some(*playing));
        *playing = to;
        history.end(true);
    }

    /// Take a step, if there is one.
    fn step(history: &mut History<u32>, playing: &mut u32, way: Way) -> bool {
        let Some(&next) = history.next(way) else {
            return false;
        };
        history.went(way, *playing);
        *playing = next;
        true
    }

    #[test]
    fn stepping_through_models_is_one_change_however_long_it_takes() {
        let (mut history, start) = (History::default(), Instant::now());
        let step = |history: &mut History<u32>, was, block, minutes: u64, worked| {
            let now = start + Duration::from_secs(minutes * 60);
            if !history.goes_on(Some(Turning::Model(block)), now) {
                history.begin(Some(was));
            }
            let first = history.start().copied();
            history.end(worked);
            first
        };
        assert_eq!(step(&mut history, 0, 1, 0, false), Some(0), "refused");
        assert!(!history.can(Way::Back));
        assert_eq!(step(&mut history, 0, 1, 1, true), Some(0));
        assert_eq!(step(&mut history, 1, 1, 9, true), Some(0));
        assert_eq!(step(&mut history, 2, 1, 10, false), Some(0), "refused");
        assert_eq!(step(&mut history, 2, 1, 11, true), Some(0));
        assert_eq!(history.before, [0]);
        assert_eq!(history.before_run(Turning::Model(1)), Some(&0));
        assert_eq!(history.before_run(Turning::Model(2)), None);
        // Another block, or saving, begins another one.
        assert_eq!(step(&mut history, 3, 2, 11, true), Some(3));
        history.rest();
        assert_eq!(step(&mut history, 4, 2, 11, true), Some(4));
        assert_eq!(history.before, [0, 3, 4]);
    }

    #[test]
    fn changes_are_taken_back_and_made_again() {
        let (mut history, mut playing) = (History::default(), 0);
        change(&mut history, &mut playing, 1);
        change(&mut history, &mut playing, 2);
        assert!(step(&mut history, &mut playing, Way::Back) && playing == 1);
        assert!(step(&mut history, &mut playing, Way::Back) && playing == 0);
        assert!(!step(&mut history, &mut playing, Way::Back));
        assert!(step(&mut history, &mut playing, Way::Forth) && playing == 1);
        // Something new takes the place of what was taken back.
        change(&mut history, &mut playing, 3);
        assert!(!step(&mut history, &mut playing, Way::Forth));
        assert!(step(&mut history, &mut playing, Way::Back) && playing == 1);
        history.clear();
        assert!(!history.can(Way::Back) && !history.can(Way::Forth));
    }

    #[test]
    fn a_change_that_was_refused_is_not_kept() {
        let mut history = History::default();
        history.begin(Some(1));
        history.end(false);
        assert!(!history.can(Way::Back));
        history.begin(None);
        history.end(true);
        assert!(!history.can(Way::Back));
    }

    #[test]
    fn only_so_many_changes_are_kept() {
        let (mut history, mut playing) = (History::default(), 0);
        for to in 1..=MOST as u32 + 5 {
            change(&mut history, &mut playing, to);
        }
        while step(&mut history, &mut playing, Way::Back) {}
        assert_eq!(playing, 5);
    }

    #[test]
    fn turning_one_control_is_one_change() {
        let mut history = History::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let drive = Some(Turning::Control(1, 0));
        assert!(!history.goes_on(drive, at(0)), "it has only begun");
        history.begin(Some(0));
        history.end(true);
        assert!(history.goes_on(drive, at(900)));
        assert!(history.goes_on(drive, at(1800)), "it never stopped long");
        assert!(!history.goes_on(drive, at(2900)), "after a pause");
        assert!(!history.goes_on(Some(Turning::Control(1, 1)), at(2950)));
        assert!(!history.goes_on(None, at(3000)), "a switch");
        assert!(!history.goes_on(None, at(3010)), "and another one");
        assert!(!history.goes_on(drive, at(3020)));
        history.went(Way::Back, 1);
        assert!(!history.goes_on(drive, at(3030)), "it was taken back");
    }
}
