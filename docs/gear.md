# Names, notes and pictures of gear

Where the app has them from, how to correct them, and how to put your own in their place.

## Names of amps and effects

`real-names.json` says what each model is based on, one to a line:

    {"real": "Klon Centaur", "ids": ["HD2_DistMinotaur"]},

Change `real` to correct a name, then restart the server. Leave it empty if there is no
real one; "Line 6 Original" counts as that too. The app then shows Line 6's name, from your own files. If the
model has a photo, change the name in `photos/photos.json` as well, and if it has a drawing of ours, in
`drawings/drawings.json`. [A script](building.md#line-6s-files-with-a-script) adds an empty line for each new
model, and says which ones have no real name. It never changes a name that is there.

On a Raspberry Pi, an update replaces this file and `gear-notes.json`. For names and notes that are to stay, use
[`my-gear`](#your-own-names-notes-and-photos).

The names were first gathered from [helixhelp.com](https://helixhelp.com/models) and Line 6's list. They are the plain
names of makers and models here. A mistake in one is ours: please tell us.

`option-notes.json` describes what each control does, for the Gear page. `"Drive"` is for every control of that name. To
say something else for one type or one model, put it in front, by its Helix name: `"Delay: Speed"` or
`"Freq Shift: Speed"`. The tests of `tests/models.rs` say which are missing. To ask for all models, let `GEAR_FOLDER`
name your own `line6-data` folder.

`gear-notes.json` says what the gear is like, in our own words. Gear that is not in the file is shown without a
description. In your own, in `my-gear`, an entry may also have `users`, a list of names, and `videos`, a list of
YouTube's ids. The app then shows both.

Microphones are in both files as well, by the names that a cab's Mic menu has for them.

The Gear page is divided into types and subtypes as HX Edit's files are, such as Distortion
and then Legacy.

On the Gear page, **Line 6 names** changes the whole app to Line 6's own names and
drawings, and hides the descriptions, because Line 6's files have none. Each phone
remembers its own choice.

## Your own names, notes and photos

A folder `my-gear` beside `line6-data` has what you want another way than it comes. An update leaves it alone, and the
check of the installed files does not look at it. All of it is optional, and it has the same form as the files above:

- `my-gear/real-names.json` and `my-gear/gear-notes.json`: only the entries that are to be different
- `my-gear/photos/photos.json`, with the pictures beside it
- `my-gear/stripes.svg`, `stripes-yellow.svg` and `stripes-white.svg`, for the striped colors

Use your own photos, or ones whose license allows it. Everybody in your network can see them. Do not send us other
people's photos.

On a Raspberry Pi, put the folder beside `install.sh` and run that again. What does not make sense there is left out,
and the log says so.

## Photos and drawings

`photos/` has pictures that the app shows in place of Line 6's drawings, and for microphones, which Line 6 did not draw.
Nearly all gear without a photo has a drawing from `drawings/`. To change one, or to add one, change its line in
`drawings/drawings.json` and run `node tools/draw-gear.mjs`. They show the kind of device, its color and its knobs, and
never a name, a logo or a maker's painting.

`photos/photos.json` says what each one shows, who made it, where it is from, its license, and what was changed. The app
lists them under "Photo credits". Each photo keeps its own license, which is not this project's: see
[photos/README.md](../photos/README.md).
