//! What the server prints about how it goes, and how much of it. Errors and warnings go to
//! where errors go, the rest to the normal output.

use std::fmt::Arguments;
use std::str::FromStr;
use std::sync::atomic::{AtomicU8, Ordering};

/// How much a message matters. Each level also shows those above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Something that was asked for did not happen.
    Error,
    /// Something went wrong, and the server goes on or tries again.
    Warn,
    /// What somebody running the server wants to know.
    Info,
    /// What phones ask for, and the changes that the pedal announces.
    Debug,
    /// Everything the pedal announces, also what the app has no use for.
    Trace,
}

/// The least important level that is shown. One for the whole program, as the pedal, the
/// phones and the copying each have threads of their own.
static SHOWN: AtomicU8 = AtomicU8::new(Level::Info as u8);

impl FromStr for Level {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        match name.trim().to_ascii_lowercase().as_str() {
            "error" => Ok(Self::Error),
            "warn" => Ok(Self::Warn),
            "info" => Ok(Self::Info),
            "debug" => Ok(Self::Debug),
            "trace" => Ok(Self::Trace),
            _ => Err(format!(
                "{name} is not a log level. Use error, warn, info, debug or trace."
            )),
        }
    }
}

/// Show messages of this level and those that matter more.
pub fn show(level: Level) {
    SHOWN.store(level as u8, Ordering::Relaxed);
}

/// Something that was asked for did not happen.
pub fn error(message: Arguments) {
    print(Level::Error, message);
}

/// Something went wrong, and the server goes on or tries again.
pub fn warn(message: Arguments) {
    print(Level::Warn, message);
}

/// What somebody running the server wants to know.
pub fn info(message: Arguments) {
    print(Level::Info, message);
}

/// What helps to find out why something happened.
pub fn debug(message: Arguments) {
    print(Level::Debug, message);
}

/// What helps to work out how the pedal behaves.
pub fn trace(message: Arguments) {
    print(Level::Trace, message);
}

fn print(level: Level, message: Arguments) {
    if level as u8 > SHOWN.load(Ordering::Relaxed) {
        return;
    }
    if level <= Level::Warn {
        eprintln!("{message}");
    } else {
        println!("{message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_known_by_name() {
        let names = ["error", "warn", "info", "debug", "trace"];
        let levels: Vec<Level> = names.iter().map(|name| name.parse().unwrap()).collect();
        assert!(levels.is_sorted(), "the most important comes first");
        assert_eq!(" DEBUG ".parse(), Ok(Level::Debug));
        for bad in ["", "loud", "3"] {
            let problem = bad.parse::<Level>().unwrap_err();
            assert!(problem.contains("Use error, warn, info"), "{problem}");
        }
    }
}
