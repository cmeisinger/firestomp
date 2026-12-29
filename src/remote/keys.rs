//! The S3 key that was typed into the app. It is kept in a file of its own that git
//! ignores, is not copied to S3, and its secret is never sent back to a phone.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::keeping::{forget_aside, or_put_aside, remove, write_private};
use crate::s3::Keys;

const FILE: &str = "s3-keys.json";

/// The key as it is typed and kept. It has no `Debug`, so that it cannot end up in
/// what the server prints. Both parts are empty to do without one.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Typed {
    id: String,
    secret: String,
}

impl Typed {
    /// Refuse what cannot be a key. `None` to do without one. What is wrong is said
    /// without repeating any of it.
    pub(super) fn check(self) -> Result<Option<Keys>, &'static str> {
        let (mut id, mut secret) = (self.id.trim(), self.secret.trim());
        // The app shows the ID, so a secret typed in its place must not stay there.
        if is_amazon_id(secret) && !is_amazon_id(id) {
            std::mem::swap(&mut id, &mut secret);
        }
        if id.is_empty() && secret.is_empty() {
            return Ok(None);
        }
        // A colon would end the first part early where curl reads it.
        let is_id = |c: char| c.is_ascii_graphic() && c != ':';
        if !(3..=128).contains(&id.len()) || !id.chars().all(is_id) {
            return Err("The access key ID is not complete. Amazon's start with AKIA.");
        }
        let is_secret = |c: char| c.is_ascii_graphic();
        if !(8..=256).contains(&secret.len()) || !secret.chars().all(is_secret) {
            return Err("The secret access key is not complete. Copy all of it.");
        }
        Ok(Some(Keys {
            id: id.into(),
            secret: secret.into(),
        }))
    }
}

/// Whether this is one of Amazon's access key IDs, by its shape.
fn is_amazon_id(text: &str) -> bool {
    text.len() == 20 && (text.starts_with("AKIA") || text.starts_with("ASIA"))
}

/// The key that was typed before, if there is one that can be read.
pub(super) fn load_or_none(home: &Path) -> Option<Keys> {
    or_put_aside(&home.join(FILE), load(home))
}

/// Read it. What is wrong is said without repeating any of it.
pub(super) fn load(home: &Path) -> Result<Option<Keys>, String> {
    match fs::read(home.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| "it makes no sense")
            .and_then(Typed::check)
            .map_err(|e| format!("{FILE}: {e}")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{FILE}: {e}")),
    }
}

/// Keep this key instead of the last one, or none. A damaged one that was put aside goes too.
pub(super) fn store(home: &Path, keys: Option<&Keys>) -> Result<(), String> {
    let file = home.join(FILE);
    forget_aside(&file);
    let stored = match keys {
        Some(Keys { id, secret }) => {
            let (id, secret) = (id.clone(), secret.clone());
            let text = serde_json::to_string(&Typed { id, secret }).expect("plain values");
            write_private(&file, text)
        }
        None => remove(&file),
    };
    stored.map_err(|e| format!("This could not be stored on the server: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(id: &str, secret: &str) -> Typed {
        Typed {
            id: id.into(),
            secret: secret.into(),
        }
    }

    #[test]
    fn only_a_whole_key_is_taken() {
        let keys = typed(" AKID ", "se/cr+et==\n").check().ok().flatten();
        let keys = keys.unwrap();
        assert_eq!((&*keys.id, &*keys.secret), ("AKID", "se/cr+et=="));
        assert!(matches!(typed(" ", "").check(), Ok(None)));
        // The wrong way round.
        let id = format!("AKIA{}", "X".repeat(16));
        let keys = typed("a-long-secret", &id).check();
        assert_eq!(keys.ok().flatten().unwrap().id, id);
        for (id, secret) in [
            ("AKID", ""),
            ("", "a long secret"),
            ("AK:ID", "long-secret"),
            ("AKID", "two words"),
            ("AKID", "line\nbreak"),
            ("AKID", "pässword"),
            ("AKID", "short"),
        ] {
            let problem = typed(id, secret).check().err().unwrap();
            assert!(secret.is_empty() || !problem.contains(secret));
        }
    }

    #[test]
    fn a_key_is_kept_until_it_is_removed() {
        let home = std::env::temp_dir().join(format!("firewalker-keys-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        assert!(load(&home).unwrap().is_none());
        for secret in ["the first", "the second"] {
            let keys = Keys {
                id: "AKID".into(),
                secret: secret.replace(' ', "-"),
            };
            store(&home, Some(&keys)).unwrap();
            assert!(load(&home).unwrap() == Some(keys));
        }
        #[cfg(unix)]
        {
            let permissions = fs::metadata(home.join(FILE)).unwrap().permissions();
            let mode = std::os::unix::fs::PermissionsExt::mode(&permissions);
            assert_eq!(mode & 0o777, 0o600, "nobody else may read it");
        }
        assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
        store(&home, None).unwrap();
        store(&home, None).unwrap();
        assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
        fs::write(home.join(FILE), "secret nonsense").unwrap();
        let problem = load(&home).err().unwrap();
        assert!(problem.contains(FILE) && !problem.contains("secret"));
        assert!(load_or_none(&home).is_none());
        assert!(home.join("s3-keys.damaged").exists());
        store(&home, None).unwrap();
        assert_eq!(fs::read_dir(&home).unwrap().count(), 0);
        // A folder in its place is in nobody's way.
        fs::create_dir(home.join(FILE)).unwrap();
        assert!(load_or_none(&home).is_none());
        let (id, secret) = ("AKID".into(), "the-third".into());
        store(&home, Some(&Keys { id, secret })).unwrap();
        assert!(load(&home).unwrap().is_some());
        fs::remove_dir_all(&home).unwrap();
    }
}
