//! Keeps strangers on the same Wi-Fi from playing with the pedal.
//!
//! A phone types the passcode once and gets a cookie. The connection is not
//! encrypted, so this stops passers-by, not somebody recording the network.

use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use tokio::sync::Mutex;

/// One guess at a time, however many phones are guessing. At eight digits that
/// makes trying them all take years.
const GUESS_TIME: Duration = Duration::from_secs(1);

/// The code a phone has to give once, and the key it gets for it.
#[derive(Clone)]
pub struct Passcode {
    code: Arc<str>,
    /// What a phone's cookie holds once it has given the right code.
    key: Arc<str>,
    guessing: Arc<Mutex<()>>,
    /// Who has a guess waiting, so that one device cannot fill the queue.
    waiting: Arc<std::sync::Mutex<HashSet<IpAddr>>>,
}

/// How a guess at the passcode went.
#[derive(Debug, PartialEq, Eq)]
pub enum Guess<'a> {
    /// The key for the phone's cookie.
    Right(&'a str),
    Wrong,
    /// The last one from there has not been answered yet.
    Busy,
}

/// Frees an address's place in the queue, also if it hangs up while waiting.
struct Waiting<'a>(&'a Passcode, IpAddr);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let waiting = self.0.waiting.lock();
        waiting
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.1);
    }
}

impl Passcode {
    /// One with this code and key.
    pub fn new(code: &str, key: &str) -> Self {
        Self {
            code: code.into(),
            key: key.into(),
            guessing: Arc::default(),
            waiting: Arc::default(),
        }
    }

    /// Read the passcode from a file, or make one up and keep it there.
    /// Deleting the file gives a new passcode and signs every phone out.
    pub fn load_or_create(file: &Path) -> Result<Self, String> {
        let explain = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
        match std::fs::read_to_string(file) {
            Ok(text) => {
                let mut lines = text.lines().map(str::trim);
                match (lines.next(), lines.next()) {
                    (Some(code), Some(key)) if code.len() >= 8 && key.len() >= 32 => {
                        Ok(Self::new(code, key))
                    }
                    _ => Err(explain(&"not a passcode file. Delete it to get a new one")),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut random = [0u8; 24];
                getrandom::fill(&mut random).map_err(|e| explain(&e))?;
                let (code, key) = random.split_at(8);
                let number = u64::from_le_bytes(code.try_into().expect("eight bytes"));
                let code = format!("{:08}", number % 100_000_000);
                let key = format!(
                    "{:032x}",
                    u128::from_le_bytes(key.try_into().expect("16 bytes"))
                );
                write_private(file, &format!("{code}\n{key}\n")).map_err(|e| explain(&e))?;
                Ok(Self::new(&code, &key))
            }
            Err(error) => Err(explain(&error)),
        }
    }

    /// What to type on a phone.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Check a guess. `from` is the address it came from, if that is known.
    pub async fn guess(&self, code: &str, from: Option<IpAddr>) -> Guess<'_> {
        let _place = match from {
            Some(address) => {
                let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
                if !waiting.insert(address) {
                    return Guess::Busy;
                }
                Some(Waiting(self, address))
            }
            None => None,
        };
        let _one_at_a_time = self.guessing.lock().await;
        if same(code.trim(), &self.code) {
            return Guess::Right(&self.key);
        }
        tokio::time::sleep(GUESS_TIME).await;
        Guess::Wrong
    }

    /// Whether a phone's cookie is the right one.
    pub fn opens(&self, key: &str) -> bool {
        same(key, &self.key)
    }
}

/// Make a file that, where the system allows it, only its owner can read.
pub(crate) fn write_private(file: &Path, text: &str) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())
}

/// Compare without revealing, by how long it takes, how much was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passcode_is_kept_between_runs() {
        let file = std::env::temp_dir().join(format!("firewalker-passcode-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let first = Passcode::load_or_create(&file).unwrap();
        #[cfg(unix)]
        {
            let permissions = std::fs::metadata(&file).unwrap().permissions();
            let mode = std::os::unix::fs::PermissionsExt::mode(&permissions);
            assert_eq!(mode & 0o777, 0o600, "nobody else may read it");
        }
        let again = Passcode::load_or_create(&file).unwrap();
        std::fs::write(&file, "\n").unwrap();
        let broken = Passcode::load_or_create(&file);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(first.code().len(), 8);
        assert_eq!(first.code(), again.code());
        assert!(again.opens(&first.key));
        assert!(!again.opens(""));
        assert!(broken.is_err(), "an empty file must not mean an empty code");
    }

    #[tokio::test]
    async fn one_device_has_one_guess_waiting() {
        let passcode = Passcode::new("12345678", "key");
        let [there, elsewhere] = [2, 3].map(|last| Some(IpAddr::from([192, 168, 1, last])));
        let (first, again, other) = tokio::join!(
            passcode.guess("0", there),
            passcode.guess("12345678", there),
            passcode.guess("12345678", elsewhere),
        );
        assert_eq!(first, Guess::Wrong);
        assert_eq!(again, Guess::Busy);
        assert_eq!(other, Guess::Right("key"));
        assert_eq!(passcode.guess("12345678", there).await, Guess::Right("key"));
    }
}
