# The API

This is for somebody who writes an app that talks to Firewalker's server directly, without the web page. It says how
to connect, how commands are answered, and what there is to ask for. [Working on it](developing.md) describes
[offline edits](developing.md#an-app-that-keeps-offline-edits), and a
[server to test with](developing.md#testing-another-program-with-it) that needs no pedal.

## Whether the app fits the server

`GET /api` needs no passcode, and also answers while Line 6's files are still missing:

    { "version": 1, "oldest": 1 }

- `version` goes up with everything that is added to the API.
- `oldest` is the oldest version that still works as it did. It only goes up if something changes or goes away.

An app that was made for version N fits if N is not below `oldest` and not above `version`. If it is below `oldest`, the
app has to be updated, and if it is above `version`, the server. Servers up to 1.3.0 answer with 404.

An app has to ignore fields and kinds of messages that it does not know, as they can be added at any time. The server is
stricter: it refuses nearly every command with a field that it does not know.

## Who may ask

- The server answers by its IP address, a name without dots such as `localhost`, its `.local` name, or the name it was
  given with `--name`. By any other name, the answer is 403.
- A program that is not a browser leaves `Origin` out. If it sends one, its address and port have to be the same as in
  `Host`. Otherwise `/live`, `/passcode` and whatever changes something answer with 403.
- Some addresses keep the pedal or the backups busy. They need a header called `x-firewalker`, with any value, or else
  answer with 403: all that begin with `/setlist`, `/presets/`, `/saved`, `/versions/`, `/tries/`, `/own-presets` and
  `/offline-edits`.

### The passcode

On a Raspberry Pi set up with `pi/install.sh`, there is none unless somebody takes `--no-passcode` out of the options.
A server started by hand so that phones can reach it has one, unless it was started with that option. With a passcode,
everything but the page with its own files, `/api`, `/build` and `/passcode` answers with 401 until the app is let in.
Programs on the same computer need no passcode. `POST /passcode`, with the code as its whole body, answers with:

| Answer | What it means |
|---|---|
| 204 | The code is right, or none is needed. If one is, `Set-Cookie` has the key. Send that cookie with every request, also the one that opens `/live`. It lasts a year |
| 400 | The body was too long, or took too long to arrive |
| 401 | The code is wrong. This answer is slow on purpose |
| 403 | The `Origin` is that of another page |
| 429 | Another guess from the same address is still waiting for its answer. Try again after that |

## The live connection

`/live` is a WebSocket. Each message is one JSON object with a `type`. The server begins with all it knows. That
includes `presets`, the names of all 128 presets, and after it `state`, the pedal and the preset that is playing. Later
it sends each of them again, whole, whenever something in it changes.

- **`tick` comes every second.** It says nothing but that the server is there.
- **After 2 seconds without any message, the connection is late.** What is sent then can be carried out much later,
  when nobody expects it any more. So the web page changes nothing until it hears from the server again. It only looks
  things up, pauses a track or stops a recording.
- **After 10 seconds, it is lost.** The web page then closes it and connects again at once. If that fails, it waits half
  a second before the next try, then twice as long each time, up to 5 seconds.
- **While the phone is locked, silence does not count.** When the web page is back in sight, it connects again at once
  if the connection is closed, or if the last message is more than 10 seconds old. Otherwise it counts from then on.

A message to the server can have up to 32 KB. A longer one ends the connection.

## Commands and their answers

A command is a message with its `type` and its fields:

    { "type": "select_preset", "index": 4, "request": 7 }

`request` is optional, and goes with every command. It is a whole number, from 0 to 9007199254740991, that the app
chooses. Each command that has one gets one answer with the same number, unless the connection is lost first. Only the
connection that it came from gets that answer:

    { "type": "accepted", "request": 7 }
    { "type": "error", "message": "This preset has unsaved changes, so it was not switched.", "request": 7 }

Without `request`, only errors are answered. Servers up to 1.3.0 do not know it, and refuse nearly every command that
has it. So ask for `/api` first. If `request` is anything but such a number, or the message is not JSON, the error has
no number either.

- **`message` is for people.** Show it as it is. Its words can change, so an app should not look for them.
- **`accepted` does not always mean finished.** Backing up, restoring, importing, moving or copying a preset, and
  putting impulse responses on the pedal only begin then. `backups` in the `state` says how they go on, and whether
  something went wrong.
- **Answers can come in another order than the commands.** So look at the number, and do not take the next answer
  for the one to the last command.
- **The new `state` can come before or after the answer.** What the pedal really has is in the `state`.
- **A number does not make it safe to send a command twice.** If the connection is lost before the answer, nobody knows
  whether the command was carried out. Connect again and look at the new `state`, instead of sending it again.
- **Some commands that are out of date are left out.** If the next one waiting turns the same knob, the older one is
  `accepted`, but the pedal never gets it. The same goes for the tempo, for how far a pedal or switch moves a knob, and
  for `select_preset`.

Many commands have an `epoch`. That is a number in the `state`. It goes up each time a preset is loaded, and also when
the blocks change or another version of the preset plays, such as after Undo. A command with any other number than the
one in the `state` is refused, so that it cannot change something else than what somebody saw. The numbers begin again
when the server restarts, so never keep one for a new connection.

Some commands can lose sounds, and have `discard`. Without it, they are refused if changes would be lost that were not
saved. Ask the person first, and only then send the command again with `"discard": true`. The server then keeps those
changes among the earlier versions of their preset, and `dropped` in `backups` goes up. If that cannot be done, they are
lost, and `dropped` stays as it is.

`discard` is only about changes that were not saved. **The server does not ask before it replaces or deletes what is
saved in a slot.** So let the person confirm that in the app.

## The start page

- **Is there a server?** `GET /build` needs no passcode and gives the build as plain text. `GET /uptime` gives how many
  seconds the computer has been on, or `null` if it does not say.
- **Is the pedal there?** `problem` in the `state` is `null` if it is. Otherwise it says for people what is wrong.
  Without a pedal, the rest of the `state` may be empty or old. `device` is what the pedal is called, and `firmware` the
  version of its firmware, or `null`.
- **Disconnect and Reconnect** are `set_connected`. `released` in the `state` says that somebody disconnected the pedal,
  so that the server does not look for it.
- **Changes from before the pedal was last off** are in `unsaved`, with the `index` and `name` of their preset, and the
  time at which they were `taken`, in seconds since 1970. Ask the person, and send the answer with `bring_back`.

| Command | Fields | What it does |
|---|---|---|
| `set_connected` | `connected` | `false` lets go of the pedal, so that HX Edit can have it. `true` connects anew. That is `accepted` before the pedal is found, so wait until `problem` is `null` |
| `bring_back` | `wanted` | `true` loads their preset and plays the changes, which are still not saved then. It is refused if what is playing has changes that are not saved. If the slot has something else by now, it is refused too, and the changes go to the earlier versions. `false` leaves them among the earlier versions of their preset |

## The list of presets

`presets` has all 128 slots in their order. `index` counts from 0, and `label` is what the pedal calls the slot, unless
its setting "Preset numbering" has it show the `index` instead:

    { "type": "presets", "presets": [{ "index": 0, "label": "01A", "name": "Glass Morning", "unused": false }, …] }

`unused` means that the slot is blank, as far as the server knows. `preset` in the `state` is the `index` of the one
that is playing, and `edited` says whether it has changes that are not saved. Stars and notes are kept on the server,
and come in messages of their own:

    { "type": "favorites", "presets": [4, 12] }
    { "type": "notes", "notes": { "4": "For the second song" } }

| Command | Fields | What it does |
|---|---|---|
| `select_preset` | `index`, `discard` | Loads a preset. `undo` and the tries of the one before are gone then |
| `set_favorite` | `index`, `starred` | Gives it a star, or takes it away |
| `set_note` | `index`, `note` | Keeps a note about it, of up to 200 characters. An empty one goes away |
| `move_preset` | `from`, `to`, `swap`, `name`, `discard` | Puts it in another slot. With `swap`, the two change places. Without it, all those between them move by one slot. Stars, notes, songs and tracks go along |
| `copy_preset` | `from`, `to`, `name` | Puts a copy of what is saved in a blank slot |
| `delete_preset` | `index`, `name`, `discard` | Empties the slot. Its note is deleted too, and tracks are no longer for it |
| `rename` | `epoch`, `name` | Gives the preset that is playing another name, of up to 16 plain letters, numbers and signs. The name is saved at once, but not what was changed in the sound |
| `save` | `epoch` | Saves what is playing over what its slot has |
| `save_as` | `epoch`, `to`, `name` | Saves what is playing in a blank slot under this name, and plays that one |

- **`name` is a check.** For `move_preset`, `copy_preset` and `delete_preset` it is the name that the person saw. If the
  slot has another one by now, the command is refused. The names in `rename` and `save_as` are new ones.
- **From `move_preset` on, all of them change what is saved on the pedal, and `undo` does not take that back.** What is
  replaced or deleted is copied to the backups first, and if that fails, nothing is written. `--simulate` has no
  backups.
- **A slot that is in use is refused** by `copy_preset` and `save_as`. A name alone does not show that a slot is blank.
- **Moving and copying take a while.** `backups` in the `state` says how far they are, as described next.

### Backups

`backups` in the `state` is `null` if there is nothing to back up, as with `--simulate`. Otherwise it has:

| Part | What it is |
|---|---|
| `running` | How far a backup is, in percent, and `null` if none is being made |
| `restoring` | The same for restoring, importing, moving and copying |
| `latest` | When the last finished one was made, in seconds since 1970 |
| `checked` | When the server last looked by itself and found nothing new |
| `version` | Goes up when a backup that somebody asked for, a restore, an import, a move or a copy ends, well or not, and when something changes in the list of backups or the earlier versions |
| `problem` | What went wrong the last time. `null` again once the next one begins |
| `restored` | How the last restore, import, move or copy went, if it went well |
| `stopped` | Why there was no automatic one for days |
| `dropped` | How often changes were let go of that were not saved, and are kept among the earlier versions |

The `accepted` of `move_preset` can come before `restoring` has a number, and a quick one may never show a number. So
remember `version` before you send it. After the `accepted`, the move has ended once `version` is higher, `restoring` is
`null`, and `restored` or `problem` says how it went. The same goes for copying, restoring, importing and impulse
responses. A `back_up` has ended once `version` is higher and `running` is `null`. If it failed, `problem` says why.
With `--simulate`, a move or a copy has ended with the `accepted`.

If the server restarts meanwhile, `version` begins again. Then do not wait any longer, and look at the slots. If a move
was cut off, some of them can have something else already. What they had before is in the newest backup in `/backups`
whose `replaced` is `true`, if it was not in that list before the move. So ask for the list before you send a move.
`restore` with the `id` of that backup puts it back. If there is no new one, nothing was written. **Do not just take the
newest backup:** the server soon makes one by itself after a restart, of what is in the slots then.

| Command | Fields | What it does |
|---|---|---|
| `back_up` | `full` | Makes a backup of all presets. With `full`, also of settings, impulse responses and favorite blocks |
| `restore` | `backup`, `parts`, `index`, `discard` | Puts back what a backup has, over what the pedal has now. `backup` is its `id` in `/backups`, or that of an earlier version, with its slot as the `index`. `parts` is a list of `presets`, `settings`, `responses` and `favorites`, and only `presets` without it. `index` is for one preset only |

## The preset that is playing

`state` has all of it. Besides what is said above:

| Part | What it is |
|---|---|
| `read_only` | The server was started with `--view-only`, so it changes nothing on the pedal |
| `simulated` | It is a pretend pedal |
| `tempo`, `snapshot`, `snapshots` | In beats per minute, the snapshot that is on, counted from 0, and the names of all |
| `blocks` | The blocks, each with its `id`. `lane` is 0 for the main path and 1 for the second one, and `position` is the place in it. `part_of` is the `id` of the amp that a cab shares its block with. Such a cab is switched, changed, moved and removed with its amp, not by itself |
| `params` of a block | Its knobs, each with its `id`, `value`, `min`, `max` and `step`. A value outside of these is refused. `text` is the value as the pedal writes it, or `null`. If `options` is not empty, the value is the place in that list, from 0 on |
| `spots` | The free places for a block, each with an `id`, `lane` and `position` |
| `fork` | Where the two paths part and meet, or `null` if there is one path. The second one runs beside the main one from position `split` on, and up to the one before `join` |
| `assignments` | What switches a `block` or, with a `param`, moves a knob. `controller` has a `kind`, which is `footswitch`, `pedal`, `midi` or `snapshots`, and a `number` for all but the last. `travel` says from where to where |
| `footswitches` | How the footswitches of this preset behave. `momentary` means only while it is held down |
| `comparing` | The saved version is playing for now, and the changes are kept aside. Changing, saving and undoing are refused until `compare` brings them back |
| `can_undo`, `can_redo` | Whether there is something for `undo` and `redo` |
| `version`, `tries`, `trying` | The earlier version that is playing, the numbers of the tries that were kept, and the one that is playing |
| `settings`, `responses` | The pedal's own settings and its impulse responses, as they were last read |

**While a knob is turned, send at most one value every 40 ms**, and then the one it was left at. The web page does so.
If a real pedal gets too much, it can lock up until its power is pulled, and what was not saved is lost. So never try to
find out how much that is.

All of these have an `epoch`, and change what is playing, not what is saved. `undo` takes back up to 50 changes, also
those made on the pedal itself. Values of one knob that come within a second of each other are one change. Choosing a
snapshot, and keeping or forgetting a try, are not changes that it takes back.

| Command | Fields | What it does |
|---|---|---|
| `select_snapshot` | `epoch`, `index` | Plays another snapshot |
| `set_enabled` | `epoch`, `block`, `enabled` | Switches a block on or off |
| `set_param` | `epoch`, `block`, `param`, `value` | Turns a knob. `block` and `param` are their `id` |
| `set_tempo` | `epoch`, `bpm` | Sets the tempo, from 40 to 240 |
| `add_block` | `epoch`, `spot`, `model`, `cab`, `before`, `knobs`, `paired` | Puts a block in a free spot. `model` and `cab` are numbers out of the `choices` in `/models`. `before` is a block to put it in front of. `knobs` and `paired` are the `knobs` and `cab` of a block that was kept |
| `change_block` | `epoch`, `block`, `model`, `cab`, `keep`, `step`, `knobs`, `paired` | Puts another one in its place. With `keep`, knobs that both have stay as they are, except for one called Master. With `step`, it is one of several that are tried one after another, and `undo` takes back all of them |
| `put_in` | `epoch`, `parts` | Puts in up to three at once, as one change. Each part has a `model`, and can have a `cab`, and a `block` to replace or one to go `before`. What the pedal refuses is left out, and it is `accepted` if at least one went in. So look at the `state` |
| `remove_block` | `epoch`, `block` | Takes a block out |
| `move_block` | `epoch`, `block`, `to` | Puts a block where another one or a free spot is, by its `id`. On one path, those between them make room. From one path to the other, the two change places |
| `set_paths` | `epoch`, `paths` | Divides the blocks over two paths. `second` lists those on the second path, and none makes it one path. `split` and `join` say how many of the others come before the paths part and meet |
| `assign_switch` | `epoch`, `block`, `number` | Has a footswitch switch a block. `number` is 1 to 8, or `null` for none |
| `assign_midi` | `epoch`, `block`, `cc` | The same for a MIDI control. `cc` is 1 to 127, or `null` for none |
| `assign_control` | `epoch`, `block`, `param`, `controller` | Has something move a knob, as in `assignments`, or nothing with `null` |
| `set_travel` | `epoch`, `block`, `param`, `end`, `value` | Says how far it is moved. `end` is `min` or `max` |
| `set_footswitch` | `epoch`, `footswitch` | Says how a footswitch behaves, with all fields as in `footswitches` |
| `rename_snapshot` | `epoch`, `index`, `name` | Gives a snapshot another name, of up to 10 plain letters, numbers and signs |
| `copy_snapshot` | `epoch`, `from`, `to` | Makes the snapshot `to` sound like `from`. It cannot be the one that is playing |
| `undo` | `epoch` | Takes back the last change |
| `redo` | `epoch` | Makes it again |
| `compare` | `epoch`, `saved` | `true` plays the saved version, and `false` the one with changes again |
| `hear_version` | `epoch`, `backup` | Plays an earlier version of this preset, by its `id` in `/versions/{index}`. Changes that are not saved are kept among those first |
| `keep_try` | `epoch` | Keeps what is playing as a try. There can be six, and a seventh is refused. They last until another preset is loaded. One that is not saved is also kept among the earlier versions |
| `hear_try` | `epoch`, `number` | Plays one of them. Changes that are not saved are kept first, as with `hear_version` |
| `drop_try` | `epoch`, `number` | Forgets one of them |

## The pedal itself

What `set_setting`, `rename_response` and `delete_response` change is on the pedal at once, and `undo` does not take it
back. The `slot` of an impulse response counts from 0, while the pedal's screen counts from 1.

| Command | Fields | What it does |
|---|---|---|
| `read_settings` | | Reads the pedal's own settings again. They come in the `state` |
| `set_setting` | `setting`, `value` | Changes one of those in `/settings`, by its `id`. `value` is the place of the choice, from 0 on |
| `read_responses` | | Reads again which impulse responses there are |
| `rename_response` | `slot`, `was`, `name` | Gives one another name, if it is still called what it `was` |
| `delete_response` | `slot`, `name` | Deletes one, if it still has this name. It is copied to the backups first |
| `press_panel` | `action` | Only for a pretend pedal, as if somebody used it by hand: `next_preset` or `next_snapshot` |

## Files

A file is sent first, and the answer has its `id`. Nothing is written to the pedal before the command that follows.
**That command replaces what the slots have, without asking.** It is copied to the backups first. The server only
remembers the last few files. If one is gone, the command is refused, and the file has to be sent again.

| Command | Fields | What it does |
|---|---|---|
| `import` | `file`, `preset`, `slot`, `discard` | Writes presets of a file that was sent to `/files`. `file` is the `id`. With `preset`, the place of one in the file, counted from 0, and `slot`, it writes only that one. Without both, all go where the file has them, and slots that are empty in the file are emptied |
| `install_responses` | `files` | Writes impulse responses that were sent to `/responses`. Each of the `files` has a `file`, which is the `id`, a `slot` and a `name` |

## What the server keeps

These are not on the pedal. Each list comes again in a message of its own, whenever it changes. What is deleted here
cannot be brought back with `undo`.

| Command | Fields | What it does |
|---|---|---|
| `keep_block` | `block` | Keeps a block with its knobs under a `name` that no other one has, of up to 40 characters. Besides that it has `gear`, `category`, `cab`, and `knobs` with `id`, `name`, `value` and `on_cab`. The list is in `kept_blocks` |
| `forget_block` | `name` | Forgets it |
| `add_setlist` | `name` | Adds a set list. Its name has up to 40 characters, and no other one has it. All of them are in `setlists` |
| `rename_setlist` | `id`, `name` | Gives it another name |
| `delete_setlist` | `id` | Deletes it |
| `add_song` | `setlist`, `name`, `preset` | Adds a song at the end. `preset` is a slot. With an empty `name`, it is called what the preset is called |
| `change_song` | `setlist`, `song`, `name`, `preset` | Changes a song |
| `move_song` | `setlist`, `song`, `to` | Puts it in another place, counted from 0 |
| `remove_song` | `setlist`, `song` | Takes it out |

## Tracks and ideas

The list of tracks is in `tracks`, and what is playing is in `player`. The list of ideas is in `ideas`, and whether one
is being recorded is in `recorder`. What is deleted here is gone from the server, and `undo` does not bring it back.

For `play_track`, `play_idea`, `record_idea` and `stop_recording`, `accepted` only means that the server heard it.
Whether it plays is in `playing` and `problem` of the `player`. Whether it records is in `is_on` of the `recorder`. Once
that is `false` again, `is_kept` says whether there is an idea, and `problem` why it ended otherwise.

| Command | Fields | What it does |
|---|---|---|
| `play_track` | `id` | Goes on where the track was, or begins |
| `pause_track` | | Pauses a track or an idea |
| `seek_track` | `id`, `at` | Goes to this second, if the track is the one in `player` |
| `set_track_volume` | `id`, `volume` | From 0 to 100 |
| `set_track_tempo` | `id`, `tempo` | How fast it plays, from 50 to 120 percent |
| `loop_track` | `id`, `part` | Repeats from one second to another, as `[12.5, 20.0]`, or no longer with `null`. That has to be at least half a second |
| `train_track` | `id`, `trainer` | Has the loop get faster each time, `from` a tempo by a `step` of up to 20, or no longer with `null` |
| `set_track_preset` | `id`, `preset` | The slot that it is played with, or `null`. The server does not load it |
| `set_track_stereo` | `stereo` | Keeps left and right apart, for all tracks |
| `rename_track` | `id`, `name` | Gives it another name |
| `delete_track` | `id` | Deletes it |
| `record_idea` | `preset` | Begins to record, and pauses what is playing. It ends by itself after 15 minutes. `preset` is the slot and name of the preset in words, such as `01A Glass Morning`, which the idea is called by until it gets a name |
| `stop_recording` | | Ends that, and keeps the idea |
| `play_idea` | `id` | Plays it through the pedal |
| `rename_idea` | `id`, `name` | Gives it another name |
| `delete_idea` | `id` | Deletes it |

## Addresses

All give or take JSON unless it says otherwise. What sends JSON needs the header `Content-Type: application/json`. A
problem comes as `{ "problem": "…" }`, in words for people, or as plain text. Most have an `ETag`, so an app can keep
what it got and ask with `If-None-Match`.

| Address | What it is |
|---|---|
| `GET /api`, `GET /build`, `POST /passcode` | See [Whether the app fits the server](#whether-the-app-fits-the-server) and [The passcode](#the-passcode) |
| `GET /live` | [The live connection](#the-live-connection) |
| `GET /uptime` | How many seconds the computer has been on |
| `GET /tuner` | A WebSocket that says what the tuner hears: `hz`, `strobe`, `problem`, and in `mute` whether the pedal is `off`, `on`, `silent` or `failed`, which means muted or not. Send `{ "mute": true }` to mute the pedal. It is heard again once this is closed. Answer its pings, as most libraries do by themselves, or the server closes it after 4 seconds |
| `GET /models` | All amps and effects, with the numbers for `add_block` in their `choices` |
| `GET /models/{id}` | What is known about one of them |
| `GET /models/{id}/presets` | The `slots` that have it, and how many are `unknown` because nobody looked yet |
| `GET /pictures/{name}` | The picture in `picture` or `drawing` of a block or model |
| `GET /photos` | Who took the photos, and their licenses |
| `GET /new-blocks` | [What each block is like when it is new](developing.md#adding-blocks-offline) |
| `GET /placeholder` | A list and presets to show while nothing is known yet |
| `GET /own-presets` | All presets of the newest backup, or `null` without one, with their [fingerprints](developing.md#fingerprints) |
| `GET /offline-edits`, `POST /offline-edits` | [Sending an edit to the pedal](developing.md#sending-an-edit-to-the-pedal) |
| `POST /offline-edits/values` | Values as people read them, as described there |
| `GET /saved` | The saved version of the preset that is playing |
| `GET /versions/{index}` | The earlier versions of a slot, each with an `id` |
| `GET /versions/{index}/{backup}` | One of them as `then`, beside what the slot has `now` |
| `GET /tries/{number}` | The same for a try, beside what is playing |
| `GET /backups` | All backups |
| `GET /backups/{id}` | The slots in one of them, by its `id` |
| `GET /most-backups`, `POST /most-backups` | How many are kept, as `{ "most": 20 }`, or all with `null`. It can be 2 to 1000. **With fewer than there are, the oldest ones are deleted,** also those that somebody made, and those in S3 if the key there may delete |
| `GET /most-backups/{most}` | How many would be deleted with another number, in `going`, and in `until` the date of the newest of those. Ask this first |
| `GET /presets/{index}` | A preset as a file |
| `GET /setlist` | All presets as one file. It begins with spaces while they are read. A problem takes the place of the file |
| `POST /files` | Takes a file with presets, and answers with its `id` and what is in it |
| `POST /responses` | Takes a WAV file as an impulse response. `?side=` is `left`, `right` or `mix` |
| `GET /settings` | The settings of the pedal that can be changed, and their choices |
| `GET /firmware` | The newest firmware that Line 6 has. A `problem` comes with 200 here |
| `GET /damaged`, `POST /damaged` | Files of the server that were put aside as they made no sense, and that somebody has seen that |
| `GET /remote`, `POST /remote` | The copy in S3: how it is going, and where it goes |
| `POST /remote/keys`, `POST /remote/copy`, `POST /remote/restore` | Gives it the keys, copies now, or brings back what is there and not on the server |
| `GET /update`, `POST /update` | The version of the server. `{ "to": "look" }` looks for a newer one, `check` checks the installed files, and `install` with a `version` installs that, if it is the newest. The server restarts then |
| `GET /wifi`, `POST /wifi` | The Wi-Fi of the Pi. `{ "to": "home" }` and `own` switch between the one at home and its own, `join` with a `name` and `password` adds another, `leave` leaves that, and `look` looks for networks nearby. An app that uses this Wi-Fi loses the connection when it changes |
| `GET /usage/{span}` | Processor and memory over a `day`, `week` or `month` |
| `GET /resources` | The same and more, as of now |
| `POST /tracks` | Announces a track, with its `name` and its `size` in bytes. Answers with its `id` |
| `POST /tracks/{id}/{at}` | Takes up to 1 MB of it, from the byte `at` on. The answer says where the next part begins, or `is_checking` or `is_done`. With `is_checking`, send the same part again |
| `GET /ideas/{id}/{which}` | An idea as a WAV file. `which` is `sound` or `guitar` |

While Line 6's files are missing, the server only has the page that asks for them. Everything here but `/api`, `/build`
and `/passcode` answers with 404 then.
