//! What takes the pedal a while, done a piece at a time: backups, and putting
//! presets on it.

use std::time::Instant;

use chrono::{Local, NaiveDate, TimeDelta};
use hx_usb::Error;

use super::copying::Copying;
use super::link::Link;
use super::responses;
use super::restoring::{Restoring, Source, Step};
use super::settings::read_shown;
use super::{LOOK_ONLY, Pedal, RESTORING, SETTLE, TOO_MUCH};
use crate::backup::{Kind, Piece};
use crate::device::{Backups, Result};
use crate::log;

/// How old the last backup may get before somebody is told, in seconds: three days.
const TOO_OLD: i64 = 3 * 24 * 60 * 60;
/// How often an automatic one has to fail in a row to be worth telling. Once is soon forgotten.
const OFTEN: usize = 3;

/// The day it is, which ends at 3 at night: a late evening is still the same one.
fn today() -> NaiveDate {
    (Local::now() - TimeDelta::hours(3)).date_naive()
}

impl Pedal {
    /// Do one piece of a backup, if one is being made. True if it got further. Only one that somebody asked for goes
    /// on while it should be calm.
    pub(super) fn copy_next(&mut self, link: &mut Link) -> hx_usb::Result<bool> {
        if self.calm.is_on() && self.copying.as_ref().is_some_and(|c| c.automatic) {
            return Ok(false);
        }
        let Some(mut copying) = self.copying.take() else {
            return Ok(false);
        };
        let outcome = match copying.next(link) {
            Ok(outcome) => outcome,
            Err(error) if !error.loses_session() => {
                Err(format!("The pedal refused to be read: {error}"))
            }
            // Losing the pedal also reports that the backup failed.
            Err(error) => {
                self.copying = Some(copying);
                return Err(error);
            }
        };
        match outcome {
            Ok(()) if !copying.is_done() => {
                if !copying.automatic {
                    self.backups().running = Some(copying.percent());
                }
                self.copying = Some(copying);
            }
            Ok(()) => {
                let automatic = copying.automatic;
                match copying.finish(&self.library) {
                    Ok(taken) => {
                        if automatic {
                            self.looked_on = Some(today());
                            self.failed.0 = 0;
                        }
                        let backups = self.backups();
                        backups.running = None;
                        if taken.is_some() {
                            backups.latest = taken;
                            backups.version += 1;
                        } else {
                            backups.checked = Some(Local::now().timestamp());
                        }
                    }
                    Err(problem) => self.backup_failed(&problem, automatic),
                }
            }
            Err(problem) => self.backup_failed(&problem, copying.automatic),
        }
        Ok(true)
    }

    /// Somebody is using the pedal, so an automatic backup waits for a better time.
    pub(super) fn in_use(&mut self) {
        self.used_at = Instant::now();
        self.copying.take_if(|copying| copying.automatic);
    }

    /// Whether somebody is waiting for a backup. An automatic one gives way.
    pub(super) fn is_copying(&mut self) -> bool {
        self.in_use();
        self.copying.is_some()
    }

    /// Begin an automatic backup, once a day, when the pedal was left alone for a while. Not while it should be
    /// calm, as somebody plays then.
    pub(super) fn copy_if_due(&mut self) {
        if self.calm.is_on() {
            return;
        }
        let is_warming_up = self.connected_at.elapsed() < self.warm_up;
        let wait = if is_warming_up {
            self.pause
        } else {
            self.quiet
        };
        let is_quiet = self.used_at.elapsed() >= wait;
        if !is_quiet || self.copying.is_some() || self.looked_on == Some(today()) {
            return;
        }
        match self.library.begin(&self.state.device, Kind::Automatic) {
            Ok(backup) => self.copying = Some(Copying::new(backup, Kind::Automatic)),
            Err(problem) => self.backup_failed(&problem, true),
        }
    }

    /// Say so if there has been no automatic backup for days, although there was time for one. True
    /// if that is news. Somebody who was away for a week is not told before it had its chance.
    pub(super) fn look_at_backups(&mut self) -> bool {
        let backups = self.state.backups.as_ref();
        let last = backups.and_then(|b| b.latest.max(b.checked)).unwrap_or(0);
        let is_old = Local::now().timestamp() - last > TOO_OLD;
        let (times, why) = &self.failed;
        let had_time = self.connected_at.elapsed() >= self.patience;
        let stopped = if is_old && *times >= OFTEN {
            Some(why.clone())
        } else if is_old && had_time {
            Some("The pedal was never left alone for long enough.".into())
        } else {
            None
        };
        let is_news = self.backups().stopped != stopped;
        self.backups().stopped = stopped;
        is_news
    }

    /// Whether much can be written to the pedal now, or why not.
    pub(super) fn check_free(&mut self) -> Result<()> {
        if self.state.read_only {
            return Err(LOOK_ONLY.into());
        }
        if self.restoring.is_some() {
            return Err(RESTORING.into());
        }
        if self.is_copying() {
            return Err("A backup is being made. Try again when it has finished.".into());
        }
        if self.link.is_none() {
            return Err("The pedal is not connected.".into());
        }
        Ok(())
    }

    /// Begin to write these.
    pub(super) fn put_back(&mut self, pieces: Vec<Piece>, source: Source) {
        if pieces.iter().any(|p| matches!(p, Piece::Response { .. })) {
            self.responses_changed();
        }
        self.write(Restoring::new(pieces, source));
    }

    /// Begin to write what this is about.
    pub(super) fn write(&mut self, restoring: Restoring) {
        self.restoring = Some(restoring);
        let backups = self.backups();
        backups.restoring = Some(0);
        backups.problem = None;
        backups.restored = None;
    }

    /// What the phones are told about backups.
    pub(super) fn backups(&mut self) -> &mut Backups {
        self.state.backups.get_or_insert_default()
    }

    /// Stop the backup being made, and say why. Nobody waits for an `automatic` one, and it is
    /// tried again, so only the log has that.
    pub(super) fn backup_failed(&mut self, problem: &str, automatic: bool) {
        log::error(format_args!("The backup was not finished: {problem}"));
        self.copying = None;
        // An automatic one is not tried again at once.
        self.used_at = Instant::now();
        if automatic {
            self.failed = (self.failed.0 + 1, problem.into());
            return;
        }
        let backups = self.backups();
        backups.running = None;
        // Somebody may wait for it, and it can fail before anybody heard that it runs.
        backups.version += 1;
        backups.problem = Some(format!("The backup was not finished. {problem}"));
    }

    /// Do one piece of a restore. True, as it always gets further or stops.
    pub(super) fn restore_next(&mut self, link: &mut Link) -> hx_usb::Result<bool> {
        let Some(mut restoring) = self.restoring.take() else {
            return Ok(false);
        };
        let device = self.state.device.clone();
        let step = match restoring.next(link, &self.library, &device) {
            Ok(Ok(Step::Done { names })) => self.play_restored(link, &restoring).and_then(|()| {
                self.state.settings = read_shown(link)?;
                self.state.responses = responses::read(link)?;
                Ok(Ok(Step::Done { names }))
            }),
            // Stopped halfway through putting one together, which is playing.
            stopped @ (Ok(Err(_)) | Err(Error::Device(_))) if restoring.was_playing().is_some() => {
                let looked = link.preset_names().and_then(|names| {
                    self.take_names(names);
                    self.look_again();
                    self.play_restored(link, &restoring)
                });
                match looked {
                    Err(error) if error.loses_session() => Err(error),
                    _ => stopped,
                }
            }
            other => other,
        };
        match step {
            Ok(Ok(Step::More)) => {
                self.backups().restoring = Some(restoring.percent());
                self.restoring = Some(restoring);
            }
            Ok(Ok(Step::Done { names })) => {
                self.take_names(names);
                self.look_again();
                self.moved = restoring.going();
                self.library.written();
                let backups = self.backups();
                backups.restoring = None;
                backups.version += 1;
                backups.restored = Some(restoring.result());
            }
            Ok(Err(problem)) => self.give_up(link, &restoring, &problem),
            Err(error) if !error.loses_session() => {
                let why = match error {
                    Error::Device(TOO_MUCH) => {
                        "It needs more processing power than the pedal has.".into()
                    }
                    _ => format!("The pedal refused: {error}"),
                };
                self.give_up(link, &restoring, &why);
            }
            // Losing the pedal also reports that the restore stopped.
            Err(error) => {
                self.restoring = Some(restoring);
                return Err(error);
            }
        }
        Ok(true)
    }

    /// Stop a restore, and list the presets as they are. Some may be written already.
    fn give_up(&mut self, link: &mut Link, restoring: &Restoring, problem: &str) {
        // If it does not answer, the next look at the pedal will tell.
        if let Ok(names) = link.preset_names() {
            self.take_names(names);
            self.look_again();
        }
        self.restore_failed(restoring, problem);
    }

    /// If the preset that is playing was restored, what is playing is still the
    /// version it replaced. Load it again, or the one that was playing before
    /// others had to be. One that was moved is loaded where it is now. Undoing goes back to the
    /// version that was replaced.
    fn play_restored(&mut self, link: &mut Link, restoring: &Restoring) -> hx_usb::Result<()> {
        let playing = link.info()?.preset;
        let before = restoring.was_playing();
        let now = restoring.going().map_or(playing, |g| g.now_in(playing));
        if before.is_some() || now != playing || restoring.replaced(playing) {
            let was = if before.is_none() && now == playing {
                Self::if_readable(link.loaded_preset())?
            } else {
                None
            };
            link.load_preset(before.unwrap_or(now))?;
            self.edits.loaded();
            self.state.epoch += 1;
            if let Some(was) = was {
                // Not what plays now, as the pedal may still be loading that.
                let stored = Self::if_readable(link.stored_preset(playing))?.flatten();
                self.restored_to_undo(was, stored.as_ref());
            } else if self.aside.is_none() {
                self.forget_changes();
            }
        }
        self.read_at = Some(Instant::now());
        Ok(())
    }

    /// What the pedal answered, or nothing if it refuses, or if the app cannot read that preset.
    fn if_readable<T>(answer: hx_usb::Result<T>) -> hx_usb::Result<Option<T>> {
        match answer {
            Err(Error::UnreadablePreset(_) | Error::Device(_)) => Ok(None),
            other => other.map(Some),
        }
    }

    /// Say how far a restore got, and what stopped it.
    pub(super) fn restore_failed(&mut self, restoring: &Restoring, problem: &str) {
        let done = restoring.stopped();
        log::error(format_args!("{done} {problem}"));
        self.read_at.get_or_insert(Instant::now() + SETTLE);
        self.library.written();
        let backups = self.backups();
        backups.restoring = None;
        backups.version += 1;
        backups.problem = Some(format!("{done} {problem}"));
    }
}
