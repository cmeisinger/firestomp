# Building Firewalker

Nobody has to build it to use it: GitHub builds the package for a Raspberry Pi, and
[the README](../README.md#from-nothing-to-a-working-pedal) says how to install that. This is for whoever wants to change
the code, or to run it on a PC or a Mac. How to take part is in [developing.md](developing.md).

## What you need

- [Rust](https://rustup.rs) 1.91 or later: `rustup update` gets the newest. It asks for Microsoft's C++ build tools on
  Windows, and for Apple's command line tools on a Mac: say yes to those.
- [Git](https://git-scm.com).
- For the tests also Node 22 or later, [Python](https://www.python.org/downloads/) 3.10 or later, and Chrome or Edge.
- `curl`, for remote storage and the firmware check. It comes with Windows, macOS and Raspberry Pi OS.

Then get the project:

    git clone https://github.com/cmeisinger/firewalker.git
    cd firewalker

## With a pretend pedal

    cargo run -- --simulate

The first time takes some minutes. Then open http://127.0.0.1:8088. This pretend pedal can be changed as you like. Its
amps, effects and pictures are from `sample-data/`, a small set made for this project, if there is no `line6-data/`.
That set is only for `--simulate` and for tests, never for a real pedal, because many of its ranges are not the pedal's.
Stop it with Ctrl+C.

`cargo run -- --simulate --no-practice-set` does without that set, and shows the page that asks for Line 6's files.
Files that you give to it go to `line6-data/` in this folder.

## With a real pedal, on a PC or a Mac

Raspberry Pi OS is the system this app is made for. Tracks, ideas, the tuner, Wi-Fi and updates from the app only work
there, and the page for processor and memory only on Linux. The rest also works on a PC or a Mac.

1. Plug the pedal in, and close HX Edit: only one program can use the pedal. Make a backup there first.
2. Start it. To begin with, look only:

       cargo run --release -- --view-only

3. Open http://127.0.0.1:8088. The first time, it asks for [Line 6's files](raspberry-pi.md#line-6s-files) and copies
   them from your HX Edit.
4. Once it shows your presets, stop it with Ctrl+C, so that it lets go of the pedal properly, and start it without
   `--view-only`. Make a **Full system backup** in the app first.

`cargo run --release` takes longer to build once and is quicker after that than `cargo run`. What it keeps, such as
`backups/` and `favorites.json`, is beside `line6-data/`.

To reach it from a phone in the same network:

    cargo run --release -- --listen 0.0.0.0:8088

and open `http://<this computer's address>:8088`. It asks once for the passcode that the server prints. The address
looks like `192.168.1.20`: on Windows `ipconfig` shows it as IPv4 address, on a Mac it is in the settings under Wi-Fi,
Details. When Windows asks whether other devices may reach the program, allow it for private networks. Otherwise the
phone finds nothing.

`cargo run -- --help` lists all options.

## Line 6's files with a script

The page in the browser is enough to use the app. `python tools/get-line6-data.py` (`python3` on a Mac) copies the same
files, and also adds an empty line to `real-names.json` for each new model, and says which ones have no real name. It is
for whoever looks after those names. If HX Edit is not in its usual place, add the path to its `res` folder. Never put
these files into the repository.

## For a Raspberry Pi

On Linux, or on Windows with WSL:

    rustup target add aarch64-unknown-linux-musl
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
        cargo build --release --locked --target aarch64-unknown-linux-musl
    sh pi/pack.sh target/aarch64-unknown-linux-musl/release/firewalker

That makes `firewalker-pi-64bit.tar.gz`, the same package as in a release, and `SHA256SUMS-64bit`, the checksums of what
is in it. For the 32-bit system:

    rustup target add arm-unknown-linux-musleabihf
    CARGO_TARGET_ARM_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld \
        cargo build --release --locked --target arm-unknown-linux-musleabihf
    sh pi/pack.sh target/arm-unknown-linux-musleabihf/release/firewalker

That makes `firewalker-pi-32bit.tar.gz` and `SHA256SUMS-32bit`. Thanks to musl, neither program needs anything from the
system: each runs on any version of the Raspberry Pi OS it is for, and the 32-bit one even on the oldest Pi.
`pi/pack.sh` leaves Line 6's files out, even if you have them.

## How GitHub does it

`.github/workflows/tests.yml` does the same for every pull request and every change of `main`. The job `package` builds
both packages, then `pi/try.sh` installs each on a Linux computer without a pedal: from an empty one on, with made-up
files in place of Line 6's, with an update and with HTTPS. It also checks that nothing of Line 6's is in either package,
and that the licenses are in both. The job `pi` passes only if both packages did. GitHub keeps each package for 30 days,
with the run that built it. A release has those of its own commit.
