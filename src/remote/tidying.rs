//! Removes old backups from S3, once somebody chose how many to keep. It only counts and removes what this server
//! copied there itself, by its own record, so that nothing else in the bucket can be touched. That a backup is gone
//! here is no reason to remove it there, as a folder that is lost would then empty the bucket, too.

use std::collections::BTreeMap;
use std::path::Path;

use super::{Choice, Inner, restoring};
use crate::backup::{Dated, Library, date_in, too_many};
use crate::s3::{self, Bucket};

/// How many files go at once. They are small to ask for.
const AT_ONCE: usize = 100;
const FOLDER: &str = "backups/";

/// How many to keep, and how many files had been copied.
pub(super) type Refused = (usize, usize);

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
        let library = Library::new(home.join("backups"));
        // Asked anew for each, as somebody can choose to keep all meanwhile.
        while let Some(most) = library.most() {
            let copied = self.now().kept.copied.clone();
            let now = (most, copied.len());
            if !was_asked && self.now().refused == Some(now) {
                return Ok(());
            }
            let Some((backup, files)) = next_to_go(home, copied.into_keys(), most) else {
                break;
            };
            match self.remove(bucket, choice, turn, &backup, &files) {
                // Copying goes on without that right. The page says what is missing.
                Err(Some(problem)) if s3::is_forbidden(&problem) => {
                    self.now().refused = Some(now);
                    return Ok(());
                }
                other => other?,
            }
        }
        self.now().refused = None;
        Ok(())
    }

    /// Remove one backup with all its files. If that is cut off, the record still has it, and it goes the next time.
    fn remove(
        &self,
        bucket: &Bucket,
        choice: &Choice,
        turn: u64,
        backup: &str,
        files: &[String],
    ) -> Result<(), Option<String>> {
        for some in files.chunks(AT_ONCE) {
            if self.now().turn != turn {
                return Err(None);
            }
            let names: Vec<_> = some.iter().map(|n| restoring::there(choice, n)).collect();
            if let Some(problem) = bucket.remove(&names).1 {
                return Err(Some(problem));
            }
        }
        let mut now = self.now();
        if now.turn != turn {
            return Err(None);
        }
        for name in files {
            now.kept.copied.remove(name);
        }
        self.store(&now.kept)?;
        crate::log::info(format_args!("Removed an old backup from S3: {backup}"));
        Ok(())
    }
}

/// The next backup to remove among the files that were copied, and those files: half a one that is not here any more,
/// or the oldest that is too much.
fn next_to_go(
    home: &Path,
    copied: impl Iterator<Item = String>,
    most: usize,
) -> Option<(String, Vec<String>)> {
    let mut backups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for name in copied {
        let place = name.strip_prefix(FOLDER).and_then(|n| n.split_once('/'));
        if let Some((backup, _)) = place.filter(|(backup, _)| date_in(backup).is_some()) {
            backups.entry(backup.into()).or_default().push(name);
        }
    }
    let is_index = |name: &String| name.ends_with(restoring::INDEX);
    // If in doubt, such as when the card cannot be read, it is here.
    let is_here = |backup: &str| {
        let there = home.join(FOLDER).join(backup).try_exists();
        there.unwrap_or(true)
    };
    // Copying one stopped halfway. Nobody can restore that, so it must not count as the newest full one.
    let (whole, half): (Vec<_>, Vec<_>) = backups
        .keys()
        .partition(|backup| backups[*backup].iter().any(is_index));
    let left = half.into_iter().find(|backup| !is_here(backup)).cloned();
    let dated = whole.into_iter().map(|backup| Dated {
        name: backup.clone(),
        device: String::new(),
        // It would only be missing there. When it goes here, it goes there the next time.
        stays: is_here(backup),
    });
    let surplus = too_many(dated.collect(), most).into_iter().next();
    let backup = left.or(surplus)?;
    let mut files = backups.remove(&backup)?;
    // Without its list it does not count any more, so nobody gets half of it back.
    files.sort_by_key(|name| !is_index(name));
    Some((backup, files))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_backup_does_not_push_out_a_whole_one() {
        let home =
            std::env::temp_dir().join(format!("firewalker-half-on-s3-{}", std::process::id()));
        let full = |day: u8| format!("2026-01-0{day} 10.00.00 full system");
        let list = |day| format!("{FOLDER}{}/backup.json", full(day));
        let preset = |day| format!("{FOLDER}{}/01A Lead.hxpreset", full(day));
        let small = |day| format!("{FOLDER}2026-01-0{day} 10.00.00 before restoring/backup.json");
        let mut copied = vec![list(1), preset(1), preset(2), small(3), small(4)];
        let next = |copied: &[String], most| next_to_go(&home, copied.iter().cloned(), most);
        // Nobody can use the half, so it goes, and the whole one stays.
        assert_eq!(next(&copied, 2), Some((full(2), vec![preset(2)])));
        copied.remove(2);
        let oldest_small = "2026-01-03 10.00.00 before restoring".to_string();
        assert_eq!(next(&copied, 2), Some((oldest_small, vec![small(3)])));
        copied.remove(2);
        assert_eq!(next(&copied, 2), None);
        // While it is here, the rest of it is still on its way.
        copied.push(preset(2));
        std::fs::create_dir_all(home.join(FOLDER).join(full(2))).unwrap();
        let on_its_way = next(&copied, 2);
        std::fs::remove_dir_all(&home).unwrap();
        assert_eq!(on_its_way, None);
        // Its list goes first.
        copied.extend([list(2), small(5)]);
        assert_eq!(next(&copied, 2), Some((full(1), vec![list(1), preset(1)])));
    }
}
