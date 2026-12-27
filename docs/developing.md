# Working on it

[README.md](../README.md) says what the app does and how to run it, and has a list of what each file is for.
[CONTRIBUTING.md](../CONTRIBUTING.md) says what cannot go in. How code is written is in [style-code.md](style-code.md), how the
app looks and talks in [style-app.md](style-app.md), and what is known about the pedal in [pedal.md](pedal.md).

## What you need

[Rust](https://rustup.rs), Node 22 or later, Python 3.10 or later, and Chrome or Edge. Neither a pedal nor HX Edit is needed.

    cargo run -- --simulate --listen 127.0.0.1:8090

starts the server with a pretend pedal, whose blocks, controls and pictures are in `sample-data/`. That folder was made for this
project. It is only for `--simulate` and for tests: many of its ranges are not those of a real pedal.

If you have a `line6-data/` of your own, `--simulate` uses that one instead. Tests never need it.

## Before a pull request

All of these have to pass, and GitHub runs them too. They do not depend on each other, so run them side by side after the build:

    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo build --locked
    cargo test --locked
    node tests/app/run.mjs
    python -m unittest discover tests

And after a change to `Cargo.lock`, which adds the licenses of new libraries:

    cargo fetch --locked
    python tools/third-party-licenses.py

- Everything has a test. A part of `web/app/` that no test uses fails the tests.
- The app's script is in `web/app/`, with a file for each page. `build.rs` puts them together in the order of `order.txt`, so
  the browser gets one `app.js`. They share all names, and what runs right away can only use what comes before it.
- On Windows a running server locks `target/debug/firewalker.exe`. Build elsewhere with `CARGO_TARGET_DIR`, and point
  `FIREWALKER` at that program for the app's tests.
- `PARTS=4 node tests/app/run.mjs` uses fewer browsers at once, if the computer is busy.

## Before a change to what people see

- Look at it at 320, 393, 820 and 1180 wide, in a dark palette and in a light one. `node tools/screenshots.mjs` takes the pictures of
  the README again, and shows how to take others. Take them with the sample set, never with Line 6's drawings.
- Try it with the longest names, with an empty list, and while only viewing.
- Use it by touch and by keyboard alone. Everything that can be tapped is at least 44 px high.
- Read the words aloud. If they sound like a computer, write them again.
- Whatever loses something asks first, and says what is lost.

## Names of gear

`real-names.json` says what each model is based on, one to a line. Change a name there, never in `line6-data/`. Use the plain name of
the maker and the model, and leave it empty when in doubt.

## Releases

A release is a tag such as `v1.0.0` on a commit of `main` whose checks have passed, with that run's `firewalker-pi.tar.gz` and
a few plain words on what is new.

Numbers follow [semantic versioning](https://semver.org): the first goes up when something that people have stops working as it did
(kept files, the settings of the server, its addresses), the second for something new, the third for repairs. The version in `Cargo.toml`
and `Cargo.lock` goes up before the release, and `CHANGELOG.md` gets every change since the last one.

Before each: nothing of Line 6's is in the repository or in the file for the Pi, every photo has its license written down, and
`THIRD-PARTY-LICENSES` is up to date.
