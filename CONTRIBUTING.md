# Taking part

Reports of what does not work are welcome, and so are changes. [docs/building.md](docs/building.md) says how to build
it, [docs/developing.md](docs/developing.md) how to test, and [docs/pedal.md](docs/pedal.md) what is known about the
pedal.

## What cannot go in

- **No files from Line 6.** Nothing from HX Edit, its drawings, its lists, a firmware or a manual, in any part of a pull
  request, not even for a moment: what was pushed once stays in the history. `line6-data/` is ignored by git for that
  reason. Tests use the practice set in `sample-data/`.
- **No photos without a license.** A photo has to be your own, or under a license that lets anybody use and change it,
  also to earn money, such as CC BY or CC BY-SA. A maker's product photo is neither.
  [photos/README.md](photos/README.md) says what to write down about each.
- **No texts copied from elsewhere.** Say in your own words what an amp or a knob does. A real name is the plain
  name of the maker and the model.
- **Nothing of anybody's own:** no backups, presets of others, serial numbers, passwords, keys, addresses or names of
  networks.

If you learned something from another program or from what goes over USB, say honestly in the pull request how.

## A change

- On a branch of its own, and one thing at a time. Say what it is for, how you tried it, and what you did not try.
- It has a test. All of the tests pass, and none of them needs a pedal.
- It follows the [style of the code](docs/style-code.md) and, if people see it, the
  [style of the app](docs/style-app.md).
- After a change to `Cargo.lock`: `python tools/third-party-licenses.py`.
- You may use AI, as this project does. You answer for what you send in: read it, understand it and try it.

What you send in is under the project's license, Apache 2.0, unless you say otherwise.

## The real pedal

It holds somebody's sounds, and it is easy to lose them. Read [docs/pedal.md](docs/pedal.md) before you let a change
near one, make a full backup first, and never try to find the pedal's limits by going over them.
