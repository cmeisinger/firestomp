//! Starts the server, with the real pedal or a pretend one. It can also try out a restore from S3.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use firewalker::backup::Library;
use firewalker::calm::Calm;
use firewalker::connections::Limits;
use firewalker::device::Device;
use firewalker::engine::Engine;
use firewalker::favorites::Favorites;
use firewalker::firmware::Newest;
use firewalker::log::{self, Level};
use firewalker::models::Models;
use firewalker::passcode::Passcode;
use firewalker::pedal::Pedal;
use firewalker::releases::Releases;
use firewalker::remote::{Remote, try_restore};
use firewalker::s3::Access;
use firewalker::sim::SimulatedPedal;
use firewalker::tracks::{Tracks, sound};
use firewalker::tuner::Tuner;
use firewalker::web::{self, Name};
use firewalker::wifi::Wifi;

/// What sets the log level if the command line does not.
const LOG_SETTING: &str = "FIREWALKER_LOG";

const HELP: &str = "\
firewalker: control an HX pedal from a phone

Usage: firewalker [--listen ADDRESS:PORT] [--name NAME] [--no-passcode]
                  [--view-only] [--simulate] [--log-level LEVEL] [--log]
       firewalker --try-restore

  --listen   Where to serve the app. Default 127.0.0.1:8088, which only this
             computer can reach. Use 0.0.0.0:8088 to let phones on your
             network in. They have to give the passcode it prints, once.
  --name     A public name that leads to this computer, such as
             pedal.example.com. Its address and its .local name always work.
  --no-passcode Let in every device that can reach the address, without asking.
             Anyone on your network can then change and save presets.
  --view-only Look at the pedal, but refuse to change it.
  --simulate Use a pretend pedal instead of the one plugged in.
  --log-level How much to print: error, warn, info, debug or trace. Each has
             what those before it have. Default info. Without this option,
             FIREWALKER_LOG in the environment sets it.
  --log      Short for --log-level debug: also print what phones ask for, and
             the changes that the pedal announces.
  --try-restore Bring everything on S3 back into a temporary folder, check it,
             remove it again, and stop. It changes nothing here or on S3, needs no
             pedal, and can run beside the server.

Real amp and pedal names come from the line6-data folder, looked for beside
this program and in the folders above it. tools/get-line6-data.py makes it.

It can save over the preset that is playing, after copying the old version to the
backups folder. It can back up the whole pedal and put that back, after copying
what it replaces.";

#[tokio::main]
async fn main() -> ExitCode {
    if let Some(ended) = read_song() {
        return ended;
    }
    let options = match parse(std::env::args().skip(1), std::env::var(LOG_SETTING).ok()) {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("{message}\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    log::show(options.log);
    let home = match home() {
        Ok(home) => home,
        Err(error) => {
            eprintln!("Could not tell where this program is: {error}");
            return ExitCode::FAILURE;
        }
    };
    if options.try_restore {
        return show_trial(home).await;
    }
    let listen = options.listen;
    let listener = match tokio::net::TcpListener::bind(listen).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("Could not listen on {listen}: {error}");
            return ExitCode::FAILURE;
        }
    };
    log::debug(format_args!("Keeping files in {}", home.display()));
    let models = real_models(options.simulate);
    let library = Library::new(home.join("backups"));
    let calm = Calm::default();
    let pedal: Box<dyn Device> = match (&models, options.simulate) {
        (Some(models), false) => {
            let pedal = Pedal::new(
                models.clone(),
                library.clone(),
                options.view_only,
                calm.clone(),
            );
            Box::new(pedal)
        }
        (Some(models), true) => {
            let pedal = SimulatedPedal::with_models(models.clone());
            Box::new(pedal.read_only(options.view_only))
        }
        (None, true) => Box::new(SimulatedPedal::new().read_only(options.view_only)),
        (None, false) => {
            eprintln!(
                "A real pedal needs the line6-data folder, to know what its models are called.\n\
                 Make it with tools/get-line6-data.py, or add --simulate for a pretend pedal."
            );
            return ExitCode::FAILURE;
        }
    };
    // With a name, there is something in front that others can reach.
    let passcode = if listen.ip().is_loopback() && options.name.is_none() {
        None
    } else if options.no_passcode {
        log::warn(format_args!(
            "No passcode: anyone on your network can use the pedal."
        ));
        None
    } else {
        match Passcode::load_or_create(&home.join("passcode.txt")) {
            Ok(passcode) => {
                println!("Passcode for phones: {}", passcode.code());
                Some(passcode)
            }
            Err(error) => {
                eprintln!("Not letting phones in, because the passcode has a problem. {error}");
                return ExitCode::FAILURE;
            }
        }
    };
    // A pretend pedal has other presets, so its stars are not worth keeping.
    let file = (!options.simulate).then(|| home.join("favorites.json"));
    let favorites = match Favorites::load(file) {
        Ok(favorites) => favorites,
        Err(error) => {
            eprintln!("Could not read the favorites. Fix or delete the file. {error}");
            return ExitCode::FAILURE;
        }
    };
    let stars = favorites.clone();
    let engine = Engine::start_with(pedal, move |going| {
        if let Err(problem) = stars.follow(going) {
            log::error(format_args!(
                "The stars are not with their presets: {problem}"
            ));
        }
    });
    let tuner = if options.simulate {
        Tuner::pretend(!options.view_only)
    } else {
        Tuner::of_the_pedal(!options.view_only)
    };
    let reader = std::env::current_exe().ok();
    let tracks = if options.simulate {
        Tracks::pretend(tuner.turn(), !options.view_only, reader)
    } else {
        Tracks::of_the_pedal(home.clone(), tuner.turn(), !options.view_only, reader, calm)
    };
    let tracks = match tracks {
        Ok(tracks) => tracks,
        Err(error) => {
            eprintln!("Could not read the backing tracks. Fix or delete the file. {error}");
            engine.stop();
            return ExitCode::FAILURE;
        }
    };
    let to_copy = (!options.simulate).then(|| home.clone());
    let on_pedal = engine.clone();
    let keep = move || on_pedal.keep_responses();
    let remote = match Remote::start(
        to_copy,
        Path::new("/"),
        favorites.clone(),
        Some(tracks.clone()),
        Access::of_this_computer,
        keep,
    ) {
        Ok(remote) => remote,
        Err(error) => {
            eprintln!("Could not read the remote storage. Fix or delete the file. {error}");
            engine.stop();
            return ExitCode::FAILURE;
        }
    };
    let library = (!options.simulate).then_some(library);
    let app = web::router(
        engine.clone(),
        favorites,
        models,
        library,
        Newest::online(),
        remote,
        passcode,
    );
    let app = web::with_tuner(app, tuner.clone());
    let app = web::with_tracks(app, tracks.clone());
    let wifi = if options.simulate {
        Wifi::pretend()
    } else {
        Wifi::of_the_pi()
    };
    let app = web::with_wifi(app, wifi);
    // With the pretend pedal, only when somebody asks: tests should not go online.
    let releases = Releases::online(engine.clone(), !options.simulate, !options.view_only);
    let app = web::with_releases(app, releases);
    let app = match options.name {
        Some(name) => web::also_known_as(app, name),
        None => app,
    };
    println!("Ready at http://{listen}. Press Ctrl+C to stop.");
    tokio::select! {
        () = web::serve(listener, app, Limits::default()) => {}
        () = asked_to_stop() => {}
    }
    tracks.stop();
    tuner.stop();
    engine.stop();
    log::info(format_args!("Stopped"));
    ExitCode::SUCCESS
}

/// Read a song for the server, which starts this program once more for each. `None` if it was not started for that.
fn read_song() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != sound::READ {
        return None;
    }
    Some(match sound::read_out(Path::new(&args.next()?)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::from(sound::CANNOT)
        }
    })
}

/// Try out a restore from S3, and say what came of it. It fails unless everything came back.
async fn show_trial(home: PathBuf) -> ExitCode {
    println!("Fetching everything from S3 into a temporary folder. This can take some minutes…");
    match try_restore(home, Access::of_this_computer(), asked_to_stop()).await {
        Ok(trial) => {
            println!("{}", trial.report);
            if trial.went_well {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(problem) => {
            eprintln!("Nothing could be tried out. {problem}");
            ExitCode::FAILURE
        }
    }
}

/// Ctrl+C, the window closing, or the system shutting down the service.
async fn asked_to_stop() {
    #[cfg(windows)]
    let other = async {
        match tokio::signal::windows::ctrl_close() {
            Ok(mut signal) => signal.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(unix)]
    let other = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut signal) => signal.recv().await,
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = other => {}
    }
}

/// Where the passcode, favorites and backups are kept: beside the real names, or
/// beside the program if there are none.
fn home() -> std::io::Result<PathBuf> {
    let program = std::env::current_exe()?;
    let beside = program.parent().unwrap_or(&program);
    let home = program
        .ancestors()
        .skip(1)
        .find(|folder| folder.join("line6-data").is_dir())
        .unwrap_or(beside);
    Ok(home.into())
}

/// The folder with the user's own copy of Line 6's files, if they have made one. A pretend pedal
/// can do with the practice set. Many of its ranges are not the pedal's, so a real one never gets
/// it, also not if somebody gave it the other name.
fn gear_folder(program: &Path, simulate: bool) -> Option<PathBuf> {
    let find = |name: &str| {
        let folders = program.ancestors().skip(1);
        let mut folders = folders.map(|folder| folder.join(name));
        folders.find(|folder| folder.is_dir())
    };
    let practice = || find("sample-data").filter(|_| simulate);
    let folder = find("line6-data").or_else(practice)?;
    (simulate || !folder.join("PRACTICE-SET").exists()).then_some(folder)
}

/// The real names and everything else that is known about the gear.
fn real_models(simulate: bool) -> Option<Arc<Models>> {
    let folder = gear_folder(&std::env::current_exe().ok()?, simulate)?;
    match Models::load(&folder) {
        Ok(models) => {
            log::info(format_args!("Using real names from {}", folder.display()));
            Some(Arc::new(models))
        }
        Err(error) => {
            log::error(format_args!("Could not use {}: {error}", folder.display()));
            None
        }
    }
}

/// What was asked for on the command line.
struct Options {
    listen: SocketAddr,
    name: Option<Name>,
    simulate: bool,
    no_passcode: bool,
    view_only: bool,
    try_restore: bool,
    log: Level,
}

/// Read the command line. `None` means the help was asked for. `log_setting` is the log level
/// from the environment, which counts if the command line has none.
fn parse(
    mut args: impl Iterator<Item = String>,
    log_setting: Option<String>,
) -> Result<Option<Options>, String> {
    let mut listen = SocketAddr::from(([127, 0, 0, 1], 8088));
    let mut name = None;
    let mut simulate = false;
    let mut no_passcode = false;
    let mut view_only = false;
    let mut try_restore = false;
    let mut log = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => {
                let value = args.next().ok_or("--listen needs an address")?;
                listen = value
                    .parse()
                    .map_err(|_| format!("{value} is not an address and port"))?;
            }
            "--name" => {
                let value = args.next().ok_or("--name needs a name")?;
                name = Some(value.parse()?);
            }
            "--simulate" => simulate = true,
            "--no-passcode" => no_passcode = true,
            "--view-only" => view_only = true,
            "--try-restore" => try_restore = true,
            "--log" => log = Some(Level::Debug),
            "--log-level" => {
                let value = args.next().ok_or("--log-level needs a level")?;
                log = Some(value.parse()?);
            }
            "--help" | "-h" => return Ok(None),
            other => return Err(format!("Unknown option {other}")),
        }
    }
    if try_restore && simulate {
        return Err("With a pretend pedal, nothing is on S3 to try out.".into());
    }
    let log = match (log, log_setting) {
        (Some(level), _) => level,
        (None, Some(name)) if !name.trim().is_empty() => {
            name.parse().map_err(|e| format!("{LOG_SETTING}: {e}"))?
        }
        _ => Level::Info,
    };
    Ok(Some(Options {
        listen,
        name,
        simulate,
        no_passcode,
        view_only,
        try_restore,
        log,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_real_pedal_never_gets_the_practice_set() {
        let home = std::env::temp_dir().join(format!("firewalker-gear-{}", std::process::id()));
        let program = home.join("firewalker");
        let practice = home.join("sample-data");
        std::fs::create_dir_all(&practice).unwrap();
        std::fs::write(practice.join("PRACTICE-SET"), "").unwrap();
        assert_eq!(gear_folder(&program, false), None);
        assert_eq!(gear_folder(&program, true), Some(practice.clone()));
        // Somebody gives it the name of the real one.
        let real = home.join("line6-data");
        std::fs::rename(&practice, &real).unwrap();
        assert_eq!(gear_folder(&program, false), None);
        std::fs::remove_file(real.join("PRACTICE-SET")).unwrap();
        for simulate in [false, true] {
            assert_eq!(gear_folder(&program, simulate), Some(real.clone()));
        }
        std::fs::remove_dir_all(home).unwrap();
        // And the one that is here has the mark.
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-data/PRACTICE-SET");
        assert!(here.is_file());
    }

    fn asked(options: &str) -> Result<Option<Options>, String> {
        parse(options.split_whitespace().map(Into::into), None)
    }

    fn level(options: &str, setting: &str) -> Result<Level, String> {
        let options = options.split_whitespace().map(Into::into);
        parse(options, Some(setting.into())).map(|options| options.unwrap().log)
    }

    #[test]
    fn only_this_computer_gets_in_unless_asked() {
        let options = asked("").unwrap().unwrap();
        assert!(options.listen.ip().is_loopback());
        assert_eq!(options.listen.port(), 8088);
        assert!(!options.simulate && !options.no_passcode && !options.view_only);
        assert!(!options.try_restore);
        assert!(asked("--try-restore").unwrap().unwrap().try_restore);
        assert_eq!(options.name, None);
        assert_eq!(options.log, Level::Info);
    }

    #[test]
    fn options_are_understood() {
        let all = "--listen 0.0.0.0:80 --name pedal.example.com --simulate --no-passcode --view-only --log";
        let options = asked(all).unwrap().unwrap();
        assert_eq!(options.listen, "0.0.0.0:80".parse().unwrap());
        assert_eq!(options.name, "pedal.example.com".parse().ok());
        assert!(options.simulate && options.no_passcode && options.view_only);
        assert_eq!(options.log, Level::Debug);
        assert!(asked("--help").unwrap().is_none());
        assert!(asked("--simulate -h").unwrap().is_none());
        for bad in [
            "--listen",
            "--listen here",
            "--listen 8088",
            "--name",
            "--name a/b",
            "--simulated",
            "--simulate --try-restore",
        ] {
            assert!(asked(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_command_line_sets_the_log_level_before_the_environment_does() {
        assert_eq!(level("", "trace"), Ok(Level::Trace));
        assert_eq!(level("", ""), Ok(Level::Info));
        assert_eq!(level("--log-level error", "trace"), Ok(Level::Error));
        assert_eq!(level("--log", "error"), Ok(Level::Debug));
        assert!(level("", "loud").unwrap_err().contains(LOG_SETTING));
        for bad in ["--log-level", "--log-level loud"] {
            assert!(asked(bad).is_err(), "{bad}");
        }
    }
}
