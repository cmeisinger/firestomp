# The API

This is for an app of its own that talks to Firewalker's server directly, without the web page. So far it says how to
connect, and how commands are answered. The commands and addresses themselves follow.
[Working on it](developing.md) describes [offline edits](developing.md#an-app-that-keeps-offline-edits), and a
[server to test with](developing.md#testing-another-program-with-it), without a pedal.

## Which server it is

`GET /api` needs no passcode, and also answers while Line 6's files are still missing:

    { "version": 1, "oldest": 1 }

- `version` goes up with everything that is added here.
- `oldest` is the oldest version that still works as it did. It only goes up if something changes or goes away.

An app that was made for version N fits if N is not below `oldest` and not above `version`. If it is below `oldest`, the
app has to be updated, and if it is above `version`, the server. Servers up to 1.3.0 answer with 404.

An app has to ignore fields and kinds of messages that it does not know, as they can be added at any time. The server is
stricter: it refuses a command with a field that it does not know.

## Who may ask

- The server answers by its IP address, its `.local` name, or the name it was given with `--name`. By any other name,
  the answer is 403.
- A program that is not a browser leaves `Origin` out. If it sends one, its address and port have to be those in `Host`.
- Some addresses keep the pedal or the backups busy. They need a header called `x-firewalker`, with any value, or else
  answer with 403: all that begin with `/setlist`, `/presets/`, `/saved`, `/versions/`, `/tries/`, `/own-presets` and
  `/offline-edits`.

### The passcode

The server has none unless somebody switched it on. With one, everything but the page itself, `/api`, `/build` and
`/passcode` answers with 401 until the app is let in. `POST /passcode`, with the code as its whole body, answers with:

| Answer | What it means |
|---|---|
| 204 | The code is right, or none is needed. If one is, `Set-Cookie` has the key. Send that cookie with every request, also the one that opens `/live`. It lasts a year |
| 400 | The body was too long, or took too long to arrive |
| 401 | The code is wrong. This answer is slow on purpose |
| 403 | The `Origin` is that of another page |
| 429 | Another guess from the same address is still waiting for its answer. Try again after that |

## The live connection

`/live` is a WebSocket. Each message is one JSON object with a `type`. The server begins with all it knows, such as
`presets`, the names of all 128 presets, and then `state`, the pedal and the preset that is playing. After that it sends
each of them again, whole, whenever something in it changes.

- **`tick` comes every second.** It says nothing but that the server is there.
- **After 2 seconds without any message, the connection is late.** What is sent then can be carried out much later, when
  nobody expects it any more. So the web page changes nothing until it hears from the server again. It only looks things
  up, or stops a track or a recording.
- **After 10 seconds, it is lost.** The web page closes it then and connects again. If that fails, it waits half
  a second before it tries again, then twice as long each time, up to 5 seconds.
- On a phone that was locked, the time asleep does not count as silence.

A message to the server can have up to 32 KB.

## Commands and their answers

A command is a message with its `type` and its fields:

    { "type": "select_preset", "index": 4, "request": 7 }

`request` is optional, and goes with every command. It is a whole number, from 0 on, that the app chooses. Each command
that has one gets exactly one answer with the same number, and only the phone that sent it gets that answer:

    { "type": "accepted", "request": 7 }
    { "type": "error", "message": "This preset has unsaved changes, so it was not switched.", "request": 7 }

Without `request`, only errors are answered. Servers up to 1.3.0 do not know it and refuse every command that has it, so
ask for `/api` first.

- **`message` is for people.** Show it as it is. Its words can change, so an app should not look for them.
- **`accepted` does not always mean finished.** Backing up, restoring, importing, and moving or copying a preset
  only begin then. `backups` in the `state` says how they go on, and whether something went wrong.
- **The new `state` can come before or after the answer.** What the pedal really has is in the `state`.
- **A number does not make it safe to send a command twice.** If the connection is lost before the answer, nobody knows
  whether the command was carried out. Connect again and look at the new `state`, instead of sending it again.
- **Waiting values of the same knob are left out.** If a newer one is already waiting, the older one is `accepted`, but
  the pedal never gets it.

Many commands have an `epoch`. That is the number in the `state` that goes up each time a preset is loaded. A command
with an old one is refused, so that it cannot change another preset than the one somebody saw.

Some commands can lose sounds, and have `discard`. Without it, they are refused if changes would be lost that were not
saved. Ask the person first, and only then send the command again with `"discard": true`.
