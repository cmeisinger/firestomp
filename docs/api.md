# The API

This is for somebody who writes an app that talks to Firewalker's server directly, without the web page. So far it says
how to connect, and how commands are answered. It does not list the commands and addresses yet.
[Working on it](developing.md) describes [offline edits](developing.md#an-app-that-keeps-offline-edits), and a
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
saved. Ask the person first, and only then send the command again with `"discard": true`.
