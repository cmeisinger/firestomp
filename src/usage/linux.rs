//! Reads what Linux tells about the processor and the memory.

use std::path::{Path, PathBuf};

use super::{Computer, Used, tenths};

/// What systemd calls the app, in `pi/firewalker.service`.
const SERVICE: &str = "/firewalker.service";
/// Linux counts the time of the processor in hundredths of a second, on every computer.
const MICROSECONDS_IN_TICK: u64 = 10_000;

/// What Linux has counted since it, or the app, was started, and the memory in use now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Counts {
    /// Hundredths of a second, all cores together.
    app: u64,
    busy: u64,
    /// Busy or not.
    all: u64,
    /// In kB.
    app_memory: u64,
    all_memory: u64,
    /// In degrees Celsius.
    temperature: Option<f32>,
}

impl Counts {
    /// What was used since the last time.
    pub(super) fn since(self, last: Self) -> Used {
        let passed = self.all.saturating_sub(last.all).max(1) as f32;
        let percent = |now: u64, then: u64| {
            (now.saturating_sub(then) as f32 * 100.0 / passed).clamp(0.0, 100.0)
        };
        let app_busy = percent(self.app, last.app);
        Used {
            app_busy: tenths(app_busy),
            // The app is counted more finely than the whole, which would now and then come out as less than its part.
            all_busy: tenths(percent(self.busy, last.busy).max(app_busy)),
            app_memory: tenths(megabytes(self.app_memory)),
            all_memory: tenths(megabytes(self.all_memory)),
            temperature: self.temperature,
        }
    }
}

pub(super) fn megabytes(kilobytes: u64) -> f32 {
    kilobytes as f32 / 1024.0
}

/// Where Linux tells it.
pub(super) struct Files {
    proc: PathBuf,
    /// The folder about systemd's service, which knows every program in it. `None` if the app was started another way:
    /// then programs could be in there that have nothing to do with it.
    service: Option<PathBuf>,
    thermometer: Option<PathBuf>,
}

impl Files {
    /// `root` is `/`, but for tests.
    pub(super) fn below(root: &Path) -> Self {
        let proc = root.join("proc");
        let service = read(&proc.join("self/cgroup")).and_then(|told| {
            let path = told.lines().find_map(|line| line.strip_prefix("0::/"))?;
            let is_ours = format!("/{path}").ends_with(SERVICE);
            let folder = root.join("sys/fs/cgroup").join(path);
            (is_ours && folder.join("cpu.stat").is_file()).then_some(folder)
        });
        Self {
            proc,
            service,
            thermometer: thermometer(root),
        }
    }

    /// `None` where it does not tell, as on Windows.
    pub(super) fn computer(&self) -> Option<Computer> {
        self.counts()?;
        let stat = read(&self.proc.join("stat"))?;
        let is_core = |line: &&str| {
            let number = line.strip_prefix("cpu");
            number.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        };
        Some(Computer {
            cores: stat.lines().filter(is_core).count().max(1),
            memory: megabytes(number_after(
                &read(&self.proc.join("meminfo"))?,
                "MemTotal:",
            )?),
            with_helpers: self.service.is_some(),
        })
    }

    pub(super) fn counts(&self) -> Option<Counts> {
        let (busy, all) = processor(&read(&self.proc.join("stat"))?)?;
        let memory = read(&self.proc.join("meminfo"))?;
        let total = number_after(&memory, "MemTotal:")?;
        // What is only kept in case it is needed again counts as free.
        let free = number_after(&memory, "MemAvailable:")?;
        let (app, app_memory) = match &self.service {
            Some(folder) => self.service_uses(folder)?,
            None => (
                time_of_process(&read(&self.proc.join("self/stat"))?)?,
                self.memory_of("self")?,
            ),
        };
        Some(Counts {
            app,
            busy,
            all,
            app_memory,
            all_memory: total.saturating_sub(free),
            temperature: self.temperature(),
        })
    }

    /// How warm the processor is, in degrees Celsius.
    fn temperature(&self) -> Option<f32> {
        let thousandths = number_in(self.thermometer.as_deref()?)?;
        Some(tenths(thousandths as f32 / 1000.0))
    }

    /// The time and the memory of the app and all it has started. The time is also that of programs that have ended.
    fn service_uses(&self, folder: &Path) -> Option<(u64, u64)> {
        let time = number_after(&read(&folder.join("cpu.stat"))?, "usage_usec")?;
        let programs = read(&folder.join("cgroup.procs"))?;
        // One of them may have ended by now.
        let memory = programs.lines().filter_map(|id| self.memory_of(id)).sum();
        Some((time / MICROSECONDS_IN_TICK, memory))
    }

    /// What a program has in memory, in kB. What it shares with others counts for each.
    fn memory_of(&self, id: &str) -> Option<u64> {
        number_after(&read(&self.proc.join(id).join("status"))?, "VmRSS:")
    }
}

pub(super) fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// The only number in a file, as most below `/sys` have it.
pub(super) fn number_in(path: &Path) -> Option<u64> {
    read(path)?.trim().parse().ok()
}

/// What is in a folder. Nothing if it is not there.
pub(super) fn inside(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path())
}

/// The file with how warm the processor is. A Raspberry Pi calls it `cpu-thermal`, a PC `x86_pkg_temp`.
fn thermometer(root: &Path) -> Option<PathBuf> {
    let mut places = inside(&root.join("sys/class/thermal"));
    let place = places.find(|place| {
        let kind = read(&place.join("type")).unwrap_or_default();
        kind.starts_with("cpu") || kind.starts_with("x86_pkg_temp")
    })?;
    Some(place.join("temp"))
}

/// The number in the line that begins with this word.
pub(super) fn number_after(told: &str, word: &str) -> Option<u64> {
    let mut rest = told.lines().filter_map(|line| line.strip_prefix(word));
    rest.next()?.split_whitespace().next()?.parse().ok()
}

/// How long all cores together were busy, and how long there was altogether, from the first line of `/proc/stat`.
pub(super) fn processor(stat: &str) -> Option<(u64, u64)> {
    busy_and_all(stat.lines().next()?.strip_prefix("cpu ")?)
}

/// The same from the numbers in one line, which can also be about a single core.
pub(super) fn busy_and_all(told: &str) -> Option<(u64, u64)> {
    // user, nice, system, idle, iowait, irq, softirq and steal. The two after those are also in the first two.
    let times: Vec<u64> = told
        .split_whitespace()
        .take(8)
        .map_while(|time| time.parse().ok())
        .collect();
    let idle = times.get(3)? + times.get(4)?;
    let all: u64 = times.iter().sum();
    Some((all - idle, all))
}

/// How long a program has kept cores busy, from its `/proc/…/stat`. Its name comes before, and can have spaces.
fn time_of_process(stat: &str) -> Option<u64> {
    let (_, after_name) = stat.rsplit_once(')')?;
    let mut fields = after_name.split_whitespace().skip(11);
    let user: u64 = fields.next()?.parse().ok()?;
    let system: u64 = fields.next()?.parse().ok()?;
    Some(user + system)
}

#[cfg(test)]
pub(super) mod pretend {
    use std::path::PathBuf;

    /// A folder with files as Linux has them. It goes away in the end.
    pub(crate) struct Pretend(pub(crate) PathBuf);

    impl Pretend {
        pub(crate) fn new(name: &str) -> Self {
            let folder = format!("firewalker-usage-{name}-{}", std::process::id());
            let pretend = Self(std::env::temp_dir().join(folder));
            pretend.write(
                "proc/stat",
                "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2\ncpu1 1 2\ncpu2 1 2\ncpu3 1 2\nintr 5\n",
            );
            pretend.write(
                "proc/meminfo",
                "MemTotal:  1024000 kB\nMemFree: 1 kB\nMemAvailable:  819200 kB\n",
            );
            pretend.write(
                "proc/self/stat",
                "7 (fire) walker) S 1 7 7 0 -1 4194560 1 0 0 0 30 10 900 900 20 0 9 0 5\n",
            );
            pretend.write(
                "proc/self/status",
                "Name:\tfirewalker\nVmRSS:\t   10240 kB\n",
            );
            pretend.write("proc/self/cgroup", "0::/user.slice/session-1.scope\n");
            pretend
        }

        pub(crate) fn write(&self, name: &str, words: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, words).unwrap();
        }

        /// As systemd runs it on a Raspberry Pi, with one more program.
        pub(crate) fn as_service(&self) {
            self.write("proc/self/cgroup", "0::/system.slice/firewalker.service\n");
            let folder = "sys/fs/cgroup/system.slice/firewalker.service";
            self.write(
                &format!("{folder}/cpu.stat"),
                "usage_usec 600000\nuser_usec 1\n",
            );
            self.write(&format!("{folder}/cgroup.procs"), "7\n8\n9\n");
            self.write("proc/7/status", "VmRSS:\t10240 kB\n");
            self.write("proc/8/status", "VmRSS:\t2048 kB\n");
        }
    }

    impl Drop for Pretend {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pretend::Pretend;
    use super::*;

    #[test]
    fn a_minute_is_what_was_counted_in_it() {
        let pretend = Pretend::new("minute");
        let files = Files::below(&pretend.0);
        let first = files.counts().unwrap();
        assert_eq!((first.app, first.busy, first.all), (40, 150, 1000));
        pretend.write("proc/stat", "cpu  300 0 150 1400 150 0 0 0 0 0\n");
        pretend.write(
            "proc/self/stat",
            "7 (fire) walker) S 1 7 7 0 -1 4194560 1 0 0 0 60 30 900 900 20 0 9 0 5\n",
        );
        pretend.write("sys/class/thermal/thermal_zone0/type", "gpu-thermal\n");
        pretend.write("sys/class/thermal/thermal_zone1/type", "cpu-thermal\n");
        pretend.write("sys/class/thermal/thermal_zone1/temp", "51540\n");
        let files = Files::below(&pretend.0);
        let sample = files.counts().unwrap().since(first);
        let expected = Used {
            app_busy: 5.0,
            all_busy: 30.0,
            app_memory: 10.0,
            all_memory: 200.0,
            temperature: Some(51.5),
        };
        assert_eq!(sample, expected);
    }

    #[test]
    fn the_whole_is_never_less_than_its_part() {
        let counts = |app, busy, all| Counts {
            app,
            busy,
            all,
            app_memory: 0,
            all_memory: 0,
            temperature: None,
        };
        let sample = counts(4, 3, 100).since(counts(0, 0, 0));
        assert_eq!((sample.app_busy, sample.all_busy), (4.0, 4.0));
        // Nothing counted, or counted backwards.
        let sample = counts(1, 1, 1).since(counts(2, 2, 2));
        assert_eq!((sample.app_busy, sample.all_busy), (0.0, 0.0));
    }

    #[test]
    fn a_service_is_counted_with_the_programs_it_starts() {
        let pretend = Pretend::new("service");
        let alone = Files::below(&pretend.0).computer().unwrap();
        assert_eq!(
            alone,
            Computer {
                cores: 4,
                memory: 1000.0,
                with_helpers: false
            }
        );
        pretend.as_service();
        let files = Files::below(&pretend.0);
        assert!(files.computer().unwrap().with_helpers);
        let counts = files.counts().unwrap();
        // The third program has ended meanwhile.
        assert_eq!((counts.app, counts.app_memory), (60, 12288));
    }

    /// The real files, on Linux.
    #[test]
    fn this_computer_tells_if_it_is_linux() {
        let files = Files::below(Path::new("/"));
        assert_eq!(files.computer().is_some(), cfg!(target_os = "linux"));
        let Some(counts) = files.counts() else {
            return;
        };
        assert!(counts.busy <= counts.all);
        assert!(counts.app_memory > 0 && counts.app_memory < counts.all_memory * 10);
    }
}
