//! Keeps the Raspberry Pi calm while a track plays or an idea is recorded.
//!
//! A Raspberry Pi 3 loses bits of sound on USB when other things go on there, which crackles. The faster its
//! processor is, and the more is said to the pedal, the more it loses. So for as long as either goes on, the processor
//! is slow, the pedal is asked and greeted less, and what nobody waits for is read later: what the presets have in
//! them, the copy of the impulse responses, and the automatic backup. The rest of the time all is as fast as ever.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::log;

/// Where Linux keeps the speed of the processor. firewalker.service lets the app change it, where that helps.
const PROCESSOR: &str = "/sys/devices/system/cpu/cpufreq/policy0";

/// Whether something plays or is recorded, for everybody who can be quieter then.
#[derive(Clone)]
pub struct Calm {
    is_on: Arc<AtomicBool>,
    processor: Arc<Path>,
}

impl Default for Calm {
    fn default() -> Self {
        Self::of(PROCESSOR.into())
    }
}

impl Calm {
    fn of(processor: PathBuf) -> Self {
        Self {
            is_on: Arc::default(),
            processor: processor.into(),
        }
    }

    pub fn is_on(&self) -> bool {
        self.is_on.load(Ordering::Relaxed)
    }

    /// Be calm for as long as somebody has this.
    pub fn keep(&self) -> Kept {
        self.is_on.store(true, Ordering::Relaxed);
        self.limit("cpuinfo_min_freq");
        Kept(self.clone())
    }

    /// Let the processor go no faster than this file says. Most computers do not allow it, and need not.
    fn limit(&self, speed: &str) {
        let limit = self.processor.join("scaling_max_freq");
        let done = std::fs::read(self.processor.join(speed))
            .and_then(|speed| std::fs::write(limit, speed));
        if let Err(error) = done {
            log::debug(format_args!("The processor keeps its speed: {error}"));
        }
    }
}

/// While this is there, all is calm.
pub struct Kept(Calm);

impl Drop for Kept {
    fn drop(&mut self) {
        self.0.is_on.store(false, Ordering::Relaxed);
        self.0.limit("cpuinfo_max_freq");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_processor_is_slow_only_while_something_plays() {
        let folder = std::env::temp_dir().join(format!("firewalker-calm-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, speed) in [
            ("cpuinfo_min_freq", "600000"),
            ("cpuinfo_max_freq", "1200000"),
        ] {
            std::fs::write(folder.join(name), speed).unwrap();
        }
        let limit = || std::fs::read_to_string(folder.join("scaling_max_freq")).unwrap();
        let calm = Calm::of(folder.clone());
        assert!(!calm.is_on());
        let kept = calm.keep();
        assert!(calm.clone().is_on());
        assert_eq!(limit(), "600000");
        drop(kept);
        assert!(!calm.is_on());
        assert_eq!(limit(), "1200000");
        std::fs::remove_dir_all(folder).unwrap();
        // Where the speed cannot be changed, the rest works.
        let kept = calm.keep();
        assert!(calm.is_on());
        drop(kept);
        assert!(!calm.is_on());
    }
}
