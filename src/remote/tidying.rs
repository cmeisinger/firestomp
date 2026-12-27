//! Removes old backups from S3, once somebody chose how many to keep. What is there is counted by itself: that a
//! backup is gone here is no reason to remove it there, as a card that is lost would then empty the bucket, too.

use std::collections::BTreeMap;
use std::path::Path;

use super::{Choice, Inner, restoring};
use crate::backup::{Dated, Library, date_in, too_many};
use crate::s3::{self, Bucket};

/// How many files go at once. They are small to ask for.
const AT_ONCE: usize = 100;
const FOLDER: &str = "backups/";

/// What there was to look at the last time, so that S3 is only asked if something is different: the turn of the
/// choices, how many to keep, how many files had been copied, and how many backups were here.
pub(super) type Looked = (u64, usize, usize, usize);

impl Inner {
    /// Remove what is too much. Only asked when everything new has arrived there.
    pub(super) fn tidy(
        &self,
        home: &Path,
        bucket: &Bucket,
        choice: &Choice,
        turn: u64,
        was_asked: bool,
    ) -> Result<(), Option<String>> {
        let most = Library::new(home.join("backups")).most();
        let here = std::fs::read_dir(home.join("backups")).map_or(0, Iterator::count);
        {
            let mut now = self.now();
            let Some(most) = most else {
                now.may_not_delete = false;
                now.looked = None;
                return Ok(());
            };
            if !was_asked && now.looked == Some((turn, most, now.kept.copied.len(), here)) {
                return Ok(());
            }
        }
        let Some(most) = most else { return Ok(()) };
        let result = self.remove_surplus(home, bucket, choice, turn, most);
        let is_forbidden = matches!(&result, Err(Some(problem)) if s3::is_forbidden(problem));
        if !is_forbidden {
            result?;
        }
        // Copying goes on without that right. The page says what is missing.
        let mut now = self.now();
        now.may_not_delete = is_forbidden;
        now.looked = Some((turn, most, now.kept.copied.len(), here));
        Ok(())
    }

    fn remove_surplus(
        &self,
        home: &Path,
        bucket: &Bucket,
        choice: &Choice,
        turn: u64,
        most: usize,
    ) -> Result<(), Option<String>> {
        let start = restoring::there(choice, FOLDER);
        let mut backups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in bucket.list(&start)? {
            let place = file
                .name
                .strip_prefix(&start)
                .and_then(|n| n.split_once('/'));
            if let Some((backup, _)) = place.filter(|(backup, _)| date_in(backup).is_some()) {
                backups.entry(backup.into()).or_default().push(file.name);
            }
        }
        let is_index = |name: &String| name.ends_with(restoring::INDEX);
        let is_here = |backup: &str| home.join(FOLDER).join(backup).exists();
        let (whole, half): (Vec<_>, Vec<_>) = backups
            .keys()
            .partition(|backup| backups[*backup].iter().any(is_index));
        let dated = whole.iter().map(|backup| Dated {
            name: (*backup).clone(),
            device: String::new(),
            // It would only be missing there. When it goes here, it goes there the next time.
            stays: is_here(backup),
        });
        let mut going = too_many(dated.collect(), most);
        // Removing one was cut off. A newer one may still be arriving from another server.
        let is_left =
            |backup: &&&String| !is_here(backup) && whole.last().is_some_and(|w| *w > **backup);
        going.extend(half.iter().filter(is_left).map(|backup| (*backup).clone()));
        for backup in going {
            let mut files = backups.remove(&backup).unwrap_or_default();
            // Without its list it does not count any more, so nobody gets half of it back.
            files.sort_by_key(|name| !is_index(name));
            for some in files.chunks(AT_ONCE) {
                if self.now().turn != turn {
                    return Err(None);
                }
                if let Some(problem) = bucket.remove(some).1 {
                    return Err(Some(problem));
                }
            }
            let mut now = self.now();
            if now.turn != turn {
                return Err(None);
            }
            let gone = format!("{FOLDER}{backup}/");
            now.kept.copied.retain(|name, _| !name.starts_with(&gone));
            self.store(&now.kept)?;
            crate::log::info(format_args!("Removed an old backup from S3: {backup}"));
        }
        Ok(())
    }
}
