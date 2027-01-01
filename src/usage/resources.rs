//! Everything that Linux tells about the computer now, for whoever wants to see more than the trends. It is only read
//! when somebody looks. What the computer does not tell is left out.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::linux::{busy_and_all, inside, megabytes, number_after, number_in, processor, read};
use super::{lock, tenths};

/// How long it counts, to say how much there is of something in a second.
const COUNTING: Duration = Duration::from_millis(500);
/// Several phones get the same answer for so long, so that they cost no more than one.
const FRESH: Duration = Duration::from_secs(2);
/// How much room there is does not change quickly, and it takes another program to say it.
const ROOM_FRESH: Duration = Duration::from_mins(1);
/// How long to wait for that program. With a broken memory card it may never answer.
const PATIENCE: Duration = Duration::from_secs(3);
/// What Linux counts reading and writing in, in bytes, whatever the disk has.
const SECTOR: u64 = 512;

/// What the page gets.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(super) struct Told {
    /// In percent, one by one.
    cores: Vec<f32>,
    clock: Option<Clock>,
    /// Whether a Raspberry Pi got too little power just now.
    lacks_power: Option<bool>,
    memory: Memory,
    room: Option<Room>,
    /// What is read from the disk with the app's files, and written to it.
    disk: Option<Flow>,
    /// What comes in and goes out, without what stays in the computer.
    network: Option<Flow>,
    /// How long the computer and the app have been running, in seconds.
    up: Option<u64>,
    app_up: u64,
}

/// In MHz: now, the most it may have now, and the most it can have.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct Clock {
    now: u64,
    limit: u64,
    highest: u64,
}

/// In MB.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct Memory {
    used: f32,
    /// Mostly copies of files, which make room when something else needs it.
    spare: f32,
    free: f32,
    swap_used: f32,
    swap: f32,
}

/// On the disk with the app's files, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct Room {
    used: u64,
    free: u64,
}

/// In bytes: in each second now, and since the computer was started.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
struct Flow {
    r#in: u64,
    out: u64,
    all_in: u64,
    all_out: u64,
}

/// What has to be read twice.
struct Counted {
    at: Instant,
    /// For each core how long it was busy, and how long there was.
    cores: Vec<(u64, u64)>,
    disk: Option<(u64, u64)>,
    network: Option<(u64, u64)>,
}

/// Where to read it, and the last answers.
pub(super) struct Resources {
    root: PathBuf,
    home: PathBuf,
    begun: Instant,
    last: Mutex<Option<(Instant, Option<Told>)>>,
    room: Mutex<Option<(Instant, Option<Room>)>>,
    /// The one that was asked for the room and did not even stop when told to.
    stuck: Mutex<Option<Child>>,
}

impl Resources {
    /// `root` is `/`, but for tests. The app keeps its files in `home`, and was started at `begun`.
    pub(super) fn new(root: &Path, home: &Path, begun: Instant) -> Self {
        Self {
            root: root.into(),
            home: home.into(),
            begun,
            last: Mutex::default(),
            room: Mutex::default(),
            stuck: Mutex::default(),
        }
    }

    /// `None` where the computer does not tell. Whoever asks while it counts waits, and gets the same.
    pub(super) fn look(&self) -> Option<Told> {
        let mut last = lock(&self.last);
        if let Some((at, told)) = &*last
            && at.elapsed() < FRESH
        {
            return told.clone();
        }
        let told = self.count().and_then(|first| {
            sleep(COUNTING);
            self.told(&first, &self.count()?)
        });
        *last = Some((Instant::now(), told.clone()));
        told
    }

    fn count(&self) -> Option<Counted> {
        let stat = read(&self.root.join("proc/stat"))?;
        processor(&stat)?;
        let cores = stat.lines().filter_map(|line| {
            let (number, times) = line.strip_prefix("cpu")?.split_once(' ')?;
            if number.is_empty() {
                return None;
            }
            busy_and_all(times)
        });
        Some(Counted {
            at: Instant::now(),
            cores: cores.collect(),
            disk: self.disk(),
            network: self.network(),
        })
    }

    fn told(&self, first: &Counted, second: &Counted) -> Option<Told> {
        let time = second.at - first.at;
        let cores = first.cores.iter().zip(&second.cores);
        let up = read(&self.root.join("proc/uptime"));
        Some(Told {
            cores: cores
                .map(|(first, second)| percent(*first, *second))
                .collect(),
            clock: self.clock(),
            lacks_power: self.lacks_power(),
            memory: self.memory()?,
            room: self.room(),
            disk: flow(first.disk, second.disk, time),
            network: flow(first.network, second.network, time),
            up: up.and_then(|told| told.split(['.', ' ']).next()?.parse().ok()),
            app_up: self.begun.elapsed().as_secs(),
        })
    }

    fn memory(&self) -> Option<Memory> {
        let told = read(&self.root.join("proc/meminfo"))?;
        let number = |word| number_after(&told, word);
        let size = |kilobytes| tenths(megabytes(kilobytes));
        let (available, free) = (number("MemAvailable:")?, number("MemFree:")?);
        let swap = number("SwapTotal:").unwrap_or(0);
        Some(Memory {
            used: size(number("MemTotal:")?.saturating_sub(available)),
            spare: size(available.saturating_sub(free)),
            free: size(free),
            swap_used: size(swap.saturating_sub(number("SwapFree:").unwrap_or(0))),
            swap: size(swap),
        })
    }

    /// Of the first cores, if there are several kinds. A Raspberry Pi has one kind.
    fn clock(&self) -> Option<Clock> {
        let folder = self.root.join("sys/devices/system/cpu/cpufreq/policy0");
        let megahertz = |name: &str| Some(number_in(&folder.join(name))? / 1000);
        Some(Clock {
            now: megahertz("scaling_cur_freq")?,
            limit: megahertz("scaling_max_freq")?,
            highest: megahertz("cpuinfo_max_freq")?,
        })
    }

    /// A Raspberry Pi looks at its power every two seconds, and tells about those.
    fn lacks_power(&self) -> Option<bool> {
        let mut places = inside(&self.root.join("sys/class/hwmon"));
        let place = places.find(|place| {
            read(&place.join("name")).is_some_and(|name| name.trim() == "rpi_volt")
        })?;
        number_in(&place.join("in0_lcrit_alarm")).map(|alarm| alarm != 0)
    }

    /// How many bytes were read from and written to the part of the disk with the app's files.
    fn disk(&self) -> Option<(u64, u64)> {
        let wanted = disk_of(&read(&self.root.join("proc/self/mountinfo"))?, &self.home)?;
        let disks = read(&self.root.join("proc/diskstats"))?;
        disks.lines().find_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            if format!("{}:{}", fields.first()?, fields.get(1)?) != wanted {
                return None;
            }
            let bytes = |at: usize| Some(fields.get(at)?.parse::<u64>().ok()? * SECTOR);
            Some((bytes(5)?, bytes(9)?))
        })
    }

    /// How many bytes came in and went out through real connections. Others only pass on what those have.
    fn network(&self) -> Option<(u64, u64)> {
        let told = read(&self.root.join("proc/net/dev"))?;
        let class = self.root.join("sys/class/net");
        let real = told.lines().filter_map(|line| {
            let (name, numbers) = line.split_once(':')?;
            if !class.join(name.trim()).join("device").exists() {
                return None;
            }
            let numbers: Vec<_> = numbers.split_whitespace().collect();
            let number = |at: usize| numbers.get(at)?.parse::<u64>().ok();
            Some((number(0)?, number(8)?))
        });
        real.reduce(|all, one| (all.0 + one.0, all.1 + one.1))
    }

    /// No file tells it, so this asks `df`, which every Linux has.
    fn room(&self) -> Option<Room> {
        let mut last = lock(&self.room);
        if let Some((at, room)) = *last
            && at.elapsed() < ROOM_FRESH
        {
            return room;
        }
        let mut asking = Command::new("df");
        asking.args(["-kP", "--"]).arg(&self.home);
        let told = answer_of(&mut asking, PATIENCE, &mut lock(&self.stuck));
        let room = told.and_then(|told| room_in(&told));
        *last = Some((Instant::now(), room));
        room
    }
}

/// How much room is left on the disk with this folder, in bytes. `None` if the computer does not say.
pub(crate) fn free_room(folder: &Path) -> Option<u64> {
    let mut asking = Command::new("df");
    asking.args(["-kP", "--"]).arg(folder);
    let told = answer_of(&mut asking, PATIENCE, &mut None)?;
    room_in(&told).map(|room| room.free)
}

/// What a program says, if it is done in time. It has to be short. One that cannot be stopped is left in `stuck`, and
/// until it is gone there is no other one.
fn answer_of(
    asking: &mut Command,
    patience: Duration,
    stuck: &mut Option<Child>,
) -> Option<String> {
    if let Some(last) = stuck
        && matches!(last.try_wait(), Ok(None))
    {
        return None;
    }
    *stuck = None;
    asking.stdin(Stdio::null()).stderr(Stdio::null());
    let mut child = asking.stdout(Stdio::piped()).spawn().ok()?;
    let begun = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut told = String::new();
                child.stdout.take()?.read_to_string(&mut told).ok()?;
                return status.success().then_some(told);
            }
            Ok(None) if begun.elapsed() < patience => sleep(Duration::from_millis(10)),
            _ => break,
        }
    }
    // Waiting for its end could take as long as waiting for its answer.
    _ = child.kill();
    *stuck = Some(child);
    None
}

fn percent(first: (u64, u64), second: (u64, u64)) -> f32 {
    let busy = second.0.saturating_sub(first.0) as f32;
    let all = second.1.saturating_sub(first.1).max(1) as f32;
    tenths((busy * 100.0 / all).clamp(0.0, 100.0))
}

fn flow(first: Option<(u64, u64)>, second: Option<(u64, u64)>, time: Duration) -> Option<Flow> {
    let (first, second) = (first?, second?);
    let milliseconds = u64::try_from(time.as_millis()).ok()?.max(1);
    let each_second =
        |first: u64, second: u64| second.saturating_sub(first).saturating_mul(1000) / milliseconds;
    Some(Flow {
        r#in: each_second(first.0, second.0),
        out: each_second(first.1, second.1),
        all_in: second.0,
        all_out: second.1,
    })
}

/// The number of the disk with a folder, such as `179:2`, from `/proc/self/mountinfo`. Of the places that the folder is
/// in, the nearest counts, and the last of those, which covers the ones before.
fn disk_of(mounts: &str, folder: &Path) -> Option<String> {
    let places = mounts.lines().filter_map(|line| {
        let fields: Vec<_> = line.split(' ').collect();
        let place = Path::new(fields.get(4)?);
        let depth = place.components().count();
        folder
            .starts_with(place)
            .then_some((depth, *fields.get(2)?))
    });
    let (_, number) = places.max_by_key(|(depth, _)| *depth)?;
    Some(number.to_owned())
}

/// From the second line that `df` prints. Before the numbers is a name, which may have spaces.
fn room_in(told: &str) -> Option<Room> {
    let fields: Vec<_> = told.lines().nth(1)?.split_whitespace().collect();
    let is_percent = |field: &&str| {
        let number = field.strip_suffix('%');
        number.is_some_and(|number| number.parse::<u8>().is_ok())
    };
    let percent = fields.iter().position(is_percent)?;
    let bytes = |at: usize| Some(fields.get(at)?.parse::<u64>().ok()? * 1024);
    Some(Room {
        used: bytes(percent.checked_sub(2)?)?,
        free: bytes(percent.checked_sub(1)?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::super::linux::pretend::Pretend;
    use super::*;

    /// All that a Raspberry Pi tells, but for its disk: what is below `/` is another folder here.
    fn raspberry_pi() -> Pretend {
        let pi = Pretend::new("raspberry-pi");
        let cpu = "sys/devices/system/cpu/cpufreq/policy0";
        let files = [
            (
                "proc/stat",
                "cpu  9 0 9 9 9 0 0 0 0 0\ncpu0 10 0 10 80 0 0 0 0 0 0\ncpu1 0 0 0 100 0 0 0 0 0 0\n",
            ),
            (
                "proc/meminfo",
                "MemTotal: 1024000 kB\nMemFree: 102400 kB\nMemAvailable: 819200 kB\n\
                 SwapTotal: 204800 kB\nSwapFree: 194560 kB\n",
            ),
            ("proc/uptime", "273900.12 1000.00\n"),
            (
                "proc/net/dev",
                "Inter-| Receive | Transmit\n face |bytes packets|bytes\n    lo: 5 0 0 0 0 0 0 0 5 0\n \
                 wlan0: 4000 1 0 0 0 0 0 0 700 1\n",
            ),
            ("sys/class/net/wlan0/device/uevent", ""),
            ("sys/class/net/lo/mtu", "1"),
            ("sys/class/hwmon/hwmon0/name", "cpu_thermal\n"),
            ("sys/class/hwmon/hwmon1/name", "rpi_volt\n"),
            ("sys/class/hwmon/hwmon1/in0_lcrit_alarm", "1\n"),
        ];
        for (name, words) in files {
            pi.write(name, words);
        }
        pi.write(&format!("{cpu}/scaling_cur_freq"), "600000\n");
        pi.write(&format!("{cpu}/scaling_max_freq"), "800000\n");
        pi.write(&format!("{cpu}/cpuinfo_max_freq"), "1200000\n");
        pi
    }

    #[test]
    fn all_that_a_raspberry_pi_tells_is_there() {
        let pi = raspberry_pi();
        let resources = Resources::new(&pi.0, &pi.0, Instant::now());
        let mut first = resources.count().unwrap();
        assert_eq!(first.cores, [(20, 100), (0, 100)]);
        assert_eq!(first.network, Some((4000, 700)));
        first.disk = Some((0, 5120));
        let second = Counted {
            at: first.at + Duration::from_secs(2),
            cores: vec![(70, 200), (0, 200)],
            disk: Some((0, 7168)),
            network: Some((9000, 1700)),
        };
        let mut told = resources.told(&first, &second).unwrap();
        told.room = None;
        told.app_up = 7;
        let expected = serde_json::json!({
            "cores": [50.0, 0.0],
            "clock": { "now": 600, "limit": 800, "highest": 1200 },
            "lacks_power": true,
            "memory": { "used": 200.0, "spare": 700.0, "free": 100.0, "swap_used": 10.0, "swap": 200.0 },
            "room": null,
            "disk": { "in": 0, "out": 1024, "all_in": 0, "all_out": 7168 },
            "network": { "in": 2500, "out": 500, "all_in": 9000, "all_out": 1700 },
            "up": 273_900,
            "app_up": 7,
        });
        assert_eq!(serde_json::to_value(&told).unwrap(), expected);
    }

    #[test]
    fn what_a_computer_does_not_tell_is_left_out() {
        let pretend = Pretend::new("little");
        let resources = Resources::new(&pretend.0, &pretend.0, Instant::now());
        let told = resources.look().unwrap();
        assert_eq!(told.clock, None);
        assert_eq!((told.lacks_power, told.up), (None, None));
        assert_eq!((told.disk, told.network), (None, None));
        // A second phone gets the same, without counting again.
        pretend.write("proc/uptime", "5.00 5.00\n");
        assert_eq!(resources.look(), Some(told));
    }

    #[test]
    fn the_disk_is_the_one_with_the_folder() {
        let mounts = "22 1 179:2 / / rw - ext4 /dev/root rw\n\
                      23 22 0:5 / /dev rw - devtmpfs dev rw\n\
                      24 22 8:1 / /opt/other rw - ext4 /dev/sda1 rw\n\
                      25 22 179:2 /opt/firewalker /opt/firewalker rw - ext4 /dev/root rw\n";
        let disk = |folder: &str| disk_of(mounts, Path::new(folder)).unwrap();
        assert_eq!(disk("/opt/firewalker"), "179:2");
        assert_eq!(disk("/opt/other/app"), "8:1");
        assert_eq!(disk("/opt/others"), "179:2");
    }

    #[test]
    fn df_says_how_much_room_there_is() {
        let told = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                    /dev/a name 1000 300 600 34% /\n";
        let expected = Room {
            used: 300 * 1024,
            free: 600 * 1024,
        };
        assert_eq!(room_in(told), Some(expected));
        assert_eq!(room_in("df: no\n"), None);
    }

    /// The real files, on Linux.
    #[test]
    fn this_computer_tells_if_it_is_linux() {
        let home = Path::new(env!("CARGO_MANIFEST_DIR"));
        let resources = Resources::new(Path::new("/"), home, Instant::now());
        let told = resources.look();
        assert_eq!(told.is_some(), cfg!(target_os = "linux"));
        if let Some(told) = told {
            assert_ne!(told.cores, [0.0; 0]);
            assert!(told.room.is_some_and(|room| room.used > 0));
            assert!(told.up.is_some());
        }
    }

    /// Stands for `df` with a memory card that no longer answers.
    #[cfg(unix)]
    #[test]
    fn a_program_that_never_answers_is_given_up() {
        let mut stuck = None;
        let patience = Duration::from_millis(300);
        let mut quick = Command::new("echo");
        let told = answer_of(quick.arg("room"), Duration::from_secs(10), &mut stuck);
        assert_eq!(told.as_deref(), Some("room\n"));
        let begun = Instant::now();
        let mut slow = Command::new("sleep");
        assert_eq!(answer_of(slow.arg("30"), patience, &mut stuck), None);
        assert!(begun.elapsed() < Duration::from_secs(10));
        assert!(!stuck.as_mut().unwrap().wait().unwrap().success());

        // One that is still there gets no company.
        stuck = Some(slow.spawn().unwrap());
        assert_eq!(answer_of(&mut quick, patience, &mut stuck), None);
        let mut last = stuck.take().unwrap();
        last.kill().unwrap();
        last.wait().unwrap();
        stuck = Some(last);
        assert!(answer_of(&mut quick, Duration::from_secs(10), &mut stuck).is_some());
        assert!(stuck.is_none());
    }
}
