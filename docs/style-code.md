# Style of the code

How the code of Firewalker is written, so that all of it reads as if one person wrote it. How the
app looks and talks is in [style-app.md](style-app.md).

What a program can check is checked: `cargo fmt`, `cargo clippy` with the lints in `Cargo.toml`, and
`tests/test_style.py`. The rest is up to whoever writes and whoever reviews.

## In every language

- **Say it plainly.** Short words, short functions, one job each. If a function needs a heading in
  the middle, it is two functions.
- **Few libraries.** The app has none, and no build step. A new one for the server needs a reason in
  the pull request.
- **Lines have at most 120 characters**, and 100 for Rust, as `rustfmt` does it. Indent with spaces:
  four in Rust and Python, two in everything else. `.editorconfig` tells editors.
- **No code that is not used**, and none that is commented out. Git remembers.
- **A number with a meaning gets a name**, and a comment if somebody measured it.

### Names

- Whole words: `position`, not `pos`. A single letter is fine where it lives for one line: `(b) => b.id`.
- What it is, not how it is stored: `presets`, not `presetArray`.
- Yes or no: `isOpen`, `hasKey`, `can_turn`.
- A function is what it does (`drawChain`, `move_block`) or what it gives (`slot_label`).
- The same thing has the same name everywhere. These are the words:

| Word | What it is |
| --- | --- |
| preset | A complete sound, stored in one of 128 slots |
| slot | The place a preset is stored in. In `src/pedal/`, also a place in the signal chain, as the pedal says it |
| block | An amp, cab or effect in the preset that is playing |
| spot | A free place where a block can be added |
| lane | One of two parallel paths |
| snapshot | One of a preset's four sets of switches |
| epoch | Which load of a preset an edit was made for |
| model | What a block is of, by Line 6's id or number |
| gear | The real thing a model is based on |

### Comments

- **Say why, not what.** `// Windows gives the same refusal when the pedal is stuck` helps.
  `// add one` does not.
- **Every file starts with what it is for.** So does every function in `web/app/`, and every
  public type and function in Rust. A field or a one-line helper only needs one if its name does
  not say it all.
- Describe what the caller needs: what comes back, what `None` or `null` means, what goes wrong.
- Whole sentences, in the same plain words as the app.
- What was learned from the real pedal goes next to the code that depends on it, with the firmware
  it was seen on.

## Rust

- `cargo fmt` decides the layout. `clippy::pedantic` is on. An exception goes in `Cargo.toml`, with
  the reason.
- No `unsafe`.
- An error that reaches a person is a sentence for that person: what happened, and what to do.
- `expect` only for what cannot happen, saying why: `.expect("updates are plain data")`. Never on
  anything that comes from the network, a file or the pedal.
- Take in only what is expected: commands use `deny_unknown_fields`, numbers are checked against
  their range, and names of files against a list.
- One thread talks to the pedal. Nothing in `src/web.rs` waits for a disk or the pedal itself.
- In `src/pedal/`, a function that talks to the pedal gives a result in a result. The outer error is
  the pedal's, and may mean it is gone. The inner one is a sentence for people.
- A module that grows past about 700 lines is split by job, as `src/pedal/` was.

## JavaScript

- What current Safari, Chrome and Edge do by themselves. iPads stay in use for years: check when
  Safari got something before using it, and go no newer than iOS 16.4.
- `const` unless it changes. Arrow functions for one-liners, `function` for the rest.
- Double quotes, semicolons, a comma after the last line of a list.
- An arrow function that gives a choice has it in brackets: `(a) => (a ? b : c)`. No choice within a
  choice within a choice: use a function with `return`s.
- **The page is drawn from the state.** A tap sends a command, and what it did shows when the pedal
  says so. Functions that draw are called `draw…`, and can be called at any time.
- Redrawing reuses elements, so that nothing is taken from under a finger.
- Use the helpers: `element` to make one, `write` for text that is read out, `ask` for something the
  server has, `remember` and `recall` for choices kept on the phone.
- Text goes in as `textContent`, never `innerHTML`. The names in it come from other people.

## CSS

- One declaration to a line, one selector to a line, a blank line between rules.
- Colors only from the variables at the top, so that every palette works.
- Classes, not ids, unless there is one and it is different on purpose. A class name is used for one
  thing: look for it before inventing it.
- Rules are grouped by the part of the app they are for, under a comment. Bigger screens come last.

## HTML

- Two spaces for each level. What can be known beforehand is in `index.html`; what depends on the
  pedal is made by the script in `web/app/`.
- The right element first (`button`, `dialog`, `nav`, `select`), then ARIA for what is missing.

## Python

- Standard library only, `snake_case`, a docstring for every module and function.
- Do not name anything after something built in, such as `id` or `type`.

## Tests

- Everything has one. A part of `web/app/` that no test uses fails the tests.
- The name is what is true if it passes: `a_save_meant_for_another_preset_is_refused`.
- A test of the app does what a person does: it taps, types and reads, and waits for something to
  happen rather than for an amount of time.
- A bug that is fixed gets a test that fails without the fix.
- Always the pretend pedal. What is for a real one is `tests/pedal.rs`, which is ignored unless it is asked for, and
  `tests/real`, which needs the yes of whoever owns the pedal, and a code. A new feature that writes to the pedal gets a
  check there.
- Made-up presets, backups and names only. Nothing of Line 6's: what tests need of that kind is in `sample-data/`, which
  was made for this project.
