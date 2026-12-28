# Firewalker

Control a Line 6 HX Stomp XL from a phone, a tablet or a computer. A small server runs on a Raspberry Pi
that the pedal is plugged into:

    HX Stomp XL --USB-- Raspberry Pi (this server) --Wi-Fi-- browser

Not made, endorsed or supported by Line 6 or Yamaha Guitar Group. Names of products belong to their owners and are used
only to say what a model is based on.

**Use it at your own risk.** It writes to your pedal, and a mistake in it can lose sounds or lock the pedal up until its
power is pulled. Make a full backup with HX Edit first. There is no warranty of any kind.

You need your own copy of Line 6's HX Edit, which is free of charge: without its files, only a pretend pedal works. They
are not part of this project. [From nothing to a working pedal](#from-nothing-to-a-working-pedal) goes through all of
it.

It is made for the 64-bit Raspberry Pi OS. Developers can also [build it](docs/building.md) for a PC or a Mac.

Much of the code was written with AI.

<p>
<img src="docs/screenshots/start.jpg" alt="The start page, with the state of the USB connection" width="190">
<img src="docs/screenshots/sound.jpg" alt="A preset with its snapshots and blocks" width="190">
<img src="docs/screenshots/knobs.jpg" alt="The knobs of an amp" width="190">
<img src="docs/screenshots/presets.jpg" alt="The list of presets, with stars for favorites" width="190">
</p>
<p>
<img src="docs/screenshots/gear.jpg" alt="The list of amps and effects" width="190">
<img src="docs/screenshots/details.jpg" alt="What the real gear is like, and what there is to set" width="190">
<img src="docs/screenshots/system.jpg" alt="Settings, with backups, remote storage and files" width="190">
<img src="docs/screenshots/colors.jpg" alt="The color palettes" width="190">
</p>
<p>
<img src="docs/screenshots/tracks.jpg" alt="A backing track that repeats a part, and the list of tracks" width="190">
</p>

<img src="docs/screenshots/ipad.jpg" alt="The same preset on an iPad on its side" width="780">

These show the pretend pedal. `node tools/screenshots.mjs` takes them again. They
have drawings where the app also has photos.

**[The manual](docs/manual.md)** says how to use the app, page by page.

## What it does

- Follows the pedal live, and changes presets, snapshots, block switches (a tap on the block), knobs and tempo
- Renames snapshots, and copies one over another
- Lets go of the pedal from the start page, so that HX Edit can use it, and connects again
- Deletes presets, from the list or while playing, after keeping a copy on the server
- Moves presets to another slot (press, hold and drag in the list, or **Move…**). The ones between make
  room, or the two change places. Stars go along
- Changes an amp or effect for another of its type, from its open card. Arrows there play one amp after another, and
  one Undo takes all of that back
- Adds, moves (press, hold and drag, in the row or in the list) and removes blocks, and saves and renames the preset
  that is playing
- Undoes and redoes the last 50 changes to the preset that is playing, also those made on the pedal itself
- Lists what was changed before it saves, such as “Gain 5.2 → 6.8”
- Saves changes as a new preset in a slot that nobody uses, and leaves the old one as it was
- Shows earlier versions of a preset, plays one without saving it, and puts one back
- Offers changes that were not saved before the pedal was switched off
- Keeps a note with each preset, such as which pickup to use
- Keeps the knobs where they are when an amp is changed for another, if wanted
- Lists amps for guitar and for bass apart, and goes on where the list was left
- Tells about an amp on its own card: what it is, and what each knob does
- Shows where the mic of a cab stands on the speaker, and lets it be dragged there. The older cabs do not have this
- Copies a preset, as it was last saved, to a slot that nobody uses
- Adds a block at the end or right at the start, and says so when all 8 are in use
- Compares your changes with the saved version: **A/B** plays one, then the other, in the same snapshot
- Splits a preset into two signal paths side by side, with a choice of what goes on the second
  one, where they split and where they join again
- Puts blocks on footswitches and MIDI, and has expression pedals, footswitches, MIDI or snapshots move their
  controls, from one value to another. Names a footswitch, and sets its LED color and whether it has to be held
- Lists all presets, with search and favorites. A tap loads one and shows it
- Shows every amp, effect and microphone by its real name or by Line 6's, with its controls explained and what the
  real one is like. Lists which of your presets have it
- Has transitions, which can be switched off under Settings, then Look
- Keeps the phone's screen on while playing, if it is opened at an https address
- Has three looks for the Live page, chosen under Settings, then Look: cards, a pedalboard with knobs and
  footswitches, and a stage with large snapshots, presets and a tempo to tap
- Has fifteen color palettes, three of them striped, chosen under Settings, then Look, and remembered on each phone
- Backs up and restores the presets, or the whole pedal, and keeps as many backups as you choose
- Copies everything the server keeps to S3 in the background: backups of the whole pedal, favorites, notes, backing
  tracks and how the Pi is set up. Brings all but the last of these back from there
- Says so on the Live page when backups, or the copies on S3, have stopped
- Says which of the files were left out of the copy on S3, as they seem to have a password or a key in them
- Exports a preset or the whole setlist as a file, and imports such files, also those from HX Edit
- Has the device settings of HX Edit under Settings: what Tap, FS7, FS8 and the EXP/FS jack do
- Adds impulse responses (IRs) from `.wav` files, and renames, replaces and deletes them, after keeping a copy
- Shows how much of the processor and the memory the app and the whole computer used, for up to a month, on Linux
- Installs a newer version of itself on a Raspberry Pi, and checks whether its files are as they were installed
- Gives the Raspberry Pi a Wi-Fi of its own, for playing where there is none
- Shows your own names, notes and photos of gear in place of those it comes with
- Shows the pedal's firmware version, and looks on Line 6's website for a newer one
- Numbers presets as 01A to 32D or as 000 to 127, and uses the left side, the right side or both of a stereo IR
- Has a page with a tuner for guitar and bass, from the low A of a bass tuned down. The server listens to the string
  over USB, before any amp or effect, only while that page is open. It can mute the pedal meanwhile, by opening the
  pedal's own tuner. If that is still open after the page is left, close it on the pedal. It needs a Raspberry Pi with
  `alsa-utils`, which the installer adds. If it could not: `sudo apt install alsa-utils`
- Plays backing tracks through the pedal, on the Tracks page, so that they come out of the amp together with the guitar.
  Three drum tracks to start with are in [backing-tracks](backing-tracks/): download them and add them on that page.
  Songs are added from a phone or computer as MP3, M4A, FLAC, WAV, AIFF or Ogg, up to 200 MB and 15 minutes each and 5
  GB in all. A part of one can be repeated, and each has its own volume, which begins low, and its own tempo, from 50 to
  120%, at which its notes stay as high as they are. Both sides are mixed for an amp with one speaker, unless **Tracks
  in stereo** is on under Settings. The server plays, so a track goes on when presets change or the phone is locked.
  While one plays, news from the pedal takes up to a quarter of a second longer, and a Raspberry Pi 3 runs slower, as it
  otherwise loses many more bits of the sound. It pauses when the tuner opens, as both need the same way to the pedal.
  Like the tuner, this needs a Raspberry Pi with `alsa-utils`
- Works offline on placeholder presets, to look around without the pedal
- Fits phones and iPads, upright or on their side, or sharing the screen

It cannot install firmware. HX Edit does that.

Some of it has only been tried with the pretend pedal, not a real one: changing device settings and preset numbering,
adding, renaming and deleting impulse responses, restoring anything but presets, importing a whole setlist, moving a
block to the other path while a footswitch or pedal is assigned to it, and whether a block keeps its footswitch, and
stays off, when it is changed for another. Restoring from a real S3 bucket has only been tried out with `--try-restore`,
which changes nothing.

After an update of the server, the app loads itself again, once nothing is open or being moved,
and goes back to the page it was on.

The start page says which version this is, and how long the Raspberry Pi has been on. It waits for the pedal, and the
app goes back to it when the pedal or the server is lost for more than a moment. The flame beside the tabs goes there
too, to switch between the pedal and Offline at any time. Both open on the Live page. If the connection is
back within a minute, the app returns to where it was by itself. Changes made offline last until Offline is left,
and never reach the pedal. Blocks cannot be added there, and there are no backups. The page
has to have been opened while the server was running.

## Technologies

| Part | Made with |
|---|---|
| Server | [Rust](https://www.rust-lang.org), with [axum](https://github.com/tokio-rs/axum) and [Tokio](https://tokio.rs) |
| USB | `hx-usb`, `hx-proto` and `hx-catalog` from [tonepush](https://github.com/crmne/tonepush) |
| App | HTML, CSS and JavaScript, with no framework and no build step |
| Between them | JSON over a WebSocket |
| Tests | `cargo test`, Node's test runner driving Chrome or Edge, and Python's `unittest` |
| Checks on every pull request | GitHub Actions |

## From nothing to a working pedal

It is made for an HX Stomp XL, and was tried with one on firmware 3.80. You need the pedal, a USB cable, a Raspberry Pi
that can run the **64-bit** Raspberry Pi OS (Lite is enough), and a PC or a Mac for HX Edit. Below, the Pi is called
`firewalker`, and `you` is your login there.

1. **Install HX Edit** from Line 6's website on the PC or Mac, connect the pedal, and make a backup there. Then close
   it: only one program can use the pedal.
2. **Put the system on a card** with Raspberry Pi Imager. Choose one that says **64-bit**. There, set the name of the
   Pi, your login, the Wi-Fi at home **with its country**, and SSH. Put the card into the Pi and switch it on.
3. **Get Firewalker onto the Pi.** Open a terminal on the PC or Mac. The first line takes you to the Pi, and the others
   are for there:

       ssh you@firewalker.local
       curl -fLO https://github.com/cmeisinger/firewalker/releases/latest/download/firewalker-pi-64bit.tar.gz
       sha256sum firewalker-pi-64bit.tar.gz

   The last one shows a long number. It has to be the same as the one after `sha256:` beside this file on the page of
   the [newest release](../../releases/latest). If it is not, delete the file and fetch it again.

   `64bit` in the name is the system that it is for. There is no package for the 32-bit Raspberry Pi OS. On a Pi that is
   set up already, `getconf LONG_BIT` says which one it has: `64` or `32`.
4. **Install it,** still there:

       tar -xf firewalker-pi-64bit.tar.gz
       sudo sh firewalker/install.sh

5. **Copy Line 6's files.** Open `http://firewalker.local` in a browser on the PC or Mac that has HX Edit. The page
   there asks for HX Edit's folder and copies what it needs, once. [These files are Line 6's](#line-6s-files): keep them
   to yourself. Without HX Edit, the same page has a pretend pedal to look around with.
6. **Plug the pedal into the Pi,** and open `http://firewalker.local` on a phone in the same network. Make a **Full
   system backup** in the app first, under Settings, then Backups. Then change something in a preset that you do not
   need.

[The manual](docs/manual.md) goes on from here.

**Another version:** from 1.1.0 on, the app can [update itself](#updates-from-the-app). By hand, or to go back to an
older one, do steps 3 and 4 with the address of that file: each [release](../../releases) has its own
`firewalker-pi-64bit.tar.gz`. What is yours in `/opt/firewalker` stays, Line 6's files too. In 1.0.0 the file is called
`firewalker-pi.tar.gz`, and it is for the 64-bit system as well.

## On the Raspberry Pi

It uses the standard port, 80, so there is no number to type. It does not
run as root: it has a user of its own, `firewalker-app`, which gets only the right to that port, to Line 6 pedals
and, for the tuner and the tracks, to sound. It
starts with the Pi, and again if it ever stops.

- **What it keeps** is in `/opt/firewalker`, and an update leaves it alone. To move from another computer,
  copy `backups/`, `favorites.json`, `notes.json`, `tracks/` and `tracks.json` there while it is stopped, as far as you
  have them. Then run `install.sh` again, which gives them to its user and starts it.
- **How it runs** is in `/etc/firewalker.conf`. It lets in every device on the network, without a passcode, unless
  `--no-passcode` is taken out there. Then phones have to give the passcode in `passcode.txt` once. Delete that file for
  a new one. `--view-only` there lets everybody look at the pedal without being able to change it. What the server keeps
  can still be changed: favorites, notes, remote storage and the Pi's Wi-Fi. After a change:
  `sudo systemctl restart firewalker`.
- **Who can reach it.** The connection is not encrypted, so use it on a network you trust. Other websites cannot
  reach it, even from a browser on the same network, and it serves no files but its own.
  No one device can take all of its connections.
- **On a phone,** Share, then Add to Home Screen in Safari gives it an icon.
- **Another name** needs a DNS record that leads to the Pi's address at home, and the server has to know it:
  `sudo sh firewalker/install.sh pedal.example.com` the first time, or `--name pedal.example.com` in that file.
  All other public names are refused, so that a hostile website cannot reach the pedal through one.
- **What it says** is shown by `journalctl -u firewalker`.
- **To start sooner**, `install.sh` leaves out what the app does not need, from the next start on: cloud-init, once it
  has set up a new Pi, and with HTTPS the wait for a network. If something else on that Pi needs them, undo it with
  `sudo rm /etc/cloud/cloud-init.disabled` and `sudo systemctl enable NetworkManager-wait-online`. The next update
  leaves them out again.

### Updates from the app

From 1.1.0 on, **Settings**, then **Updates**, installs a newer release on a Raspberry Pi, and checks the installed
files. [The manual](docs/manual.md#updates) says what it does and what it cannot know. The app may not change its own
program: it only leaves a wish in `/run/firewalker/update`. `pi/update.py` runs beside it as root and decides for
itself. It installs nothing but the newest release of this project, never an older one, and only if the SHA-256 is
right. Opening Settings asks GitHub by itself whether there is a newer one, at most once an hour.

- **To go back by hand** to the version before: `sudo sh /usr/local/lib/firewalker/previous/install.sh`
- **What it did** is shown by `journalctl -u firewalker-update`.
- **To switch it off**: `sudo systemctl disable --now firewalker-update.path`. Installing a version by hand switches it
  on again

### A new Pi, or another one

All that makes a Pi what it is, in this order. Each step can be done again, and shows nothing secret:

1. The system and the package, as in steps 2 and 3 above. Unpack it with `tar -xf firewalker-pi-64bit.tar.gz`.
2. `sudo sh firewalker/install.sh pedal.example.com` installs the app, what the tuner, the tracks and the Wi-Fi need,
   and starts it. At the end it says what is not set up yet. Leave the name out if you have none. Then copy Line 6's
   files as in step 5.
3. `sudo sh firewalker/https.sh pedal.example.com`, for HTTPS. The name has to lead to the address of this Pi.
4. `sudo sh firewalker/wifi.sh setup`, for a Wi-Fi of its own.
5. In the app, under Settings, then Remote storage, type the key again and restore from S3, if you use it.

Passwords and keys are never copied, so you type them again. Whoever updates the Pi over SSH needs their key in
`~/.ssh/authorized_keys` there. That, and whether `sudo` asks for a password, is up to you: no script changes it.

### With HTTPS

    sudo sh firewalker/https.sh pedal.example.com

gets a certificate for that name from Let's Encrypt, which renews itself, and puts nginx in front of the app. The
name has to be in Amazon Route 53: a Pi at home cannot be reached from the internet, so the proof goes into the
name's DNS. It asks for an AWS key, which stays on the Pi in `/etc/letsencrypt/firewalker-aws`. Make a user in IAM only
for this, with these rights, and with your own zone's ID and name:

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Action": ["route53:ListHostedZones", "route53:GetChange"],
      "Resource": "*"
    },
    {
      "Effect": "Allow",
      "Action": "route53:ChangeResourceRecordSets",
      "Resource": "arn:aws:route53:::hostedzone/YOURZONEID",
      "Condition": {
        "ForAllValues:StringEquals": {
          "route53:ChangeResourceRecordSetsNormalizedRecordNames": ["_acme-challenge.pedal.example.com"],
          "route53:ChangeResourceRecordSetsRecordTypes": ["TXT"]
        }
      }
    }
  ]
}
```

The name then leads to HTTPS. The Pi's address and its `.local` name go on working without it, also when the
internet is gone. The app then no longer has the right to use low ports. To do without nginx again, take
`--listen 127.0.0.1:8088` out of `/etc/firewalker.conf`, switch nginx off and run `install.sh`. Every certificate is in
public lists, so the name can be found there, but not the app.

Do not make it reachable from the internet, not even with HTTPS: it is made for the devices in your own network.

### A Wi-Fi of its own

For playing where there is no Wi-Fi, the Pi can have its own. Set it up once, at home. It asks for a name and a
password:

    sudo sh firewalker/wifi.sh setup

It starts by itself about a minute after the Pi finds no network that it knows, and can be chosen under Settings, then
Wi-Fi. The app has the same address there as at home if it has a name of its own, and always `http://10.73.71.1`. The
phone will say that this network has no internet: stay on it.
Switched on again, the Pi looks for the network at home first.

While it is on, the Pi can also join a network nearby for the internet. The app can then be opened from both, and shows
its address on the other one. Everybody there can use it unless it has a passcode, but reaches nothing else on the Pi.
The Pi forgets that network and its password when it leaves it or is switched off. Networks with a page to sign in on do
not work.

The app itself may not change the network. It leaves a wish in `/run/firewalker`, and `wifi.sh` carries it out.

## More about how it works

### Log levels

`--log-level` in `/etc/firewalker.conf` sets how much the server prints, or `FIREWALKER_LOG` in the environment. If both
are there, the option counts. Each level also has what those above it have:

| Level | What it adds |
|---|---|
| `error` | What was asked for and did not happen, such as a backup that was not finished |
| `warn` | What went wrong and is tried again, such as a lost pedal or copying to S3 |
| `info` | Connecting to the pedal, where the real names came from, and stopping. This is the default |
| `debug` | What phones ask for, the changes that the pedal announces, and how many files went to S3 |
| `trace` | Everything the pedal announces, to work out how it behaves |

`--log` is short for `--log-level debug`. The address, the passcode and what keeps the server from
starting are printed at every level.

### Backups

**Settings**, then **Backups**, lists every backup, makes new ones, and puts them back. Each is a new
dated folder in `backups/`:

- **Back up presets** copies all 128, byte for byte as the pedal stores them, then reads
  them all again to check the copies.
- **Full system backup** adds the global settings, the impulse responses (as `.wav` files)
  and the favorite blocks. That is what HX Edit's own backup holds, except for your own
  defaults for new blocks, which the app cannot read. The files are not HX Edit's kind,
  so each program can only restore its own.
- **Automatic** ones are the same as full ones. The server makes one each day, once nobody has
  touched the pedal for a minute in the first 10 minutes after it is switched on, or for half an hour later on. It
  takes about 20 seconds, and stops at once if somebody uses the pedal. It keeps it only if something is
  different from the last full one, and removes it after about a month.

Each time you save from the app, the version being replaced is copied to
`backups/before saving/` first. If that fails, nothing is saved. Saving on the
pedal itself keeps no copy.

Changes that are not saved are written to `backups/.unsaved.json` a few seconds after the last one. If the pedal is
switched off, the Live page offers them the next time, whatever preset it starts with. They only come back on top of
the preset they were made to: if that is another one meanwhile, they go with its earlier versions. **Leave them** does
the same. Saving them, or loading another preset, removes the file. It is not copied to S3.

**Earlier versions…** on the Live page lists how the preset in that slot once was, from these copies and from every
backup, each version only once. **Hear it** plays one as a change that is not saved, so Undo takes it back. Unsaved
changes that were playing join the list first. **Put back** saves it, and first copies what is there. The list goes by
the slot, so after a move it can have another preset's versions. It shows the name of each.

**Keep at most** on the Backups page says how many backups there may be. As long as it says **All of them**, only
automatic ones are ever deleted, after about a month, and nothing on S3. With a number, the oldest go, of whatever kind,
whenever there are more:

- The newest full one of each pedal always stays, as ten copies of single presets could otherwise push it out. So do the
  one made last, and the one that was last restored from.
- If the backups of several pedals are on one server, S3 keeps the newest full one of each as long as it is also here,
  and otherwise only the newest of all.
- S3 is counted by itself, and only if copying is on. What is gone here is no reason to delete it there, so a folder
  that is lost does not empty the bucket. The server only counts and deletes what it copied there itself or restored
  from there, as `remote-storage.json` says. Anything else that an earlier server left stays until you delete it. Two
  servers in one folder of S3 could delete each other's backups after a restore, so give each a folder of its own.
- Everybody who can open the app can choose that number. **Turn on versioning for the bucket** before you do: it keeps
  what was deleted as an old version, until the bucket's own rules remove that.
- The single copies in `backups/before saving/` are not counted and stay, and so does a backup if you give its folder a
  name of your own, even if you only add a word to it.
- Nothing goes while something is being backed up or restored. After **Restore from S3** there can be more, until the
  next new backup.

### Remote storage

Settings > Remote storage keeps a copy in S3 of everything the server has: the backups, with all presets, settings,
impulse responses and favorite blocks of the pedal, the starred presets, the notes, the backing tracks, and how a
Raspberry Pi is set up. The server makes a full backup of the pedal by itself once a day. It sends what is new every
minute or so, by itself, and nothing waits for it. It deletes nothing there, except old backups if **Keep at most** has
a number. The passcode is not copied. While it is on, the server also reads the pedal's impulse responses after
connecting and after each change to them. If they are not as in the newest copy, it makes a new one, which is in the
list under Settings > Backups like any other. To set it up:

1. Make a bucket, and leave its public access blocked.
2. Make a key that may only do `s3:PutObject` in that bucket. To restore from there as well, it
   also needs `s3:GetObject`, and `s3:ListBucket` on the bucket itself. Without those, the server cannot
   see the lists of an earlier one either, and replaces them. To keep only so many backups there, it needs
   `s3:DeleteObject`. Without it, copying goes on, and the Backups page says that the old ones stay.
3. Type the key into the app, on the same page. The server keeps it in `s3-keys.json`, which git
   ignores, and which on a Pi only its own user can read. The app shows its access key ID, but never
   the secret, and neither is copied to S3. The connection to the server is not encrypted, so type
   it on a network you trust.
4. Fill in the bucket's ARN, such as `arn:aws:s3:::my-pedal`, and its region, and switch it on. The
   ARN is in Amazon's console, under the bucket's Properties. Just the bucket's name works as well.

On a Raspberry Pi, how it is set up goes into `system/`: `/etc/firewalker.conf`, and the
files that the installer wrote for nginx, systemd, the USB port and the Wi-Fi. Keys, passwords and certificates stay
out, and so does a file that somebody wrote a password or a secret into. **Restore from S3** leaves these files alone,
as nobody with access to the bucket should be able to change how the Pi works. On a new Pi, run the installer, which
makes them again, and compare them with the copies.

If no key was typed, the server looks where Amazon's own tools do: in `AWS_ACCESS_KEY_ID` and
`AWS_SECRET_ACCESS_KEY`, and then under `[default]` in `.aws/credentials` in your home folder.

For storage that is not Amazon's but works like it, set `AWS_ENDPOINT_URL` to its `https://`
address before starting the server. The choices, and what was copied, are in
`remote-storage.json`.

**Restore from S3**, on the same page, brings everything back to the running server, such as after
moving it to another computer. It fetches the backups and backing tracks that are missing here, and adds the starred
presets and notes to those here. It replaces and deletes nothing here, and changes nothing on the pedal. For
that, open one of the backups under Settings > Backups. A file counts only once it has arrived whole, and names that
would lead elsewhere are skipped.

The lists of stars, notes and tracks change, so the newest replaces the one on S3. A server that finds lists of another
one there, such as of the one it replaces, first puts those aside under `earlier/`, and **Restore from S3** looks there
too. So it does not matter if a new server is used before its restore. A star, note or track that was removed here only
comes back if one of those earlier lists has it.

To know beforehand that this would work, try it out:

    firewalker --try-restore

It does the same into a new temporary folder, reads every file, compares it with the one here if there still is one,
says what came back and what is missing or different, removes the folder, and stops. It leaves out the backing tracks,
as they are large, and only says how many were copied. It only reads from S3, changes
nothing here, and needs no pedal, so the server can go on running. On a Pi, run it as the app's own user, with the
folder on the SD card, as `/tmp` can be in memory:

    sudo -u firewalker-app env TMPDIR=/var/tmp /opt/firewalker/firewalker --try-restore

It needs as much free space as everything on S3 takes, without the tracks. Ctrl+C stops it and removes the folder too.
If `AWS_ENDPOINT_URL` or Amazon's own variables are set for the server, set them for this as well.

### Files

**Settings**, then **Files**, saves a preset (`.hlx`) or the whole setlist (`.hls`) in HX Edit's format.
Each preset in it also has the pedal's own copy, so **Import** puts it back exactly as it was. A file
made by HX Edit has no such copy. Its presets are put together block by block, with their settings and
the tempo, but without snapshots, footswitches and other assignments. The app says so before
anything is written. Whatever an import replaces is first copied to `backups/`.

### Restoring

Restoring puts back one preset, one part of a full backup, or all of it. It first compares,
then copies everything it is about to replace to a folder of its own, which shows up in the
list, so what it replaced can be put back. Only then does it write, one thing at a time, and only
what differs. It reads each one back and stops at the first that is not as it should be,
except that settings the pedal does not take are counted and skipped. Preset slots that
were empty in the backup are emptied. Impulse responses and favorite blocks added since then stay, and those that a
restore put into free slots stay if you put the rest back. If the preset that is playing is replaced, it is loaded
again. The tempo, and where the volume knob stands, are not treated as settings.

### Line 6's files

A real pedal needs `line6-data/`, because it describes its blocks by number, and these files say what the numbers mean.
As long as they are not there, the server shows a page that asks for them in place of the app.

Open that page on the PC or Mac that has HX Edit, say yes to using the files only for yourself, and choose HX Edit's
folder:

- On Windows it is `C:\Program Files (x86)\Line6\HX Edit\res`.
- On a Mac it is inside the program: in Finder, Applications, Line6, hold Control and click HX Edit, Show Package
  Contents, Contents. Copy the folder Resources from there to the desktop, and choose the copy.

The browser sends only the lists of models and controls and their pictures (`HX_ModelCatalog.json`,
`HelixControls.json`, `Helix.sym`, `*.models` and `icons_models/*.png`, about 18 MB) to the server, and nothing to the
internet. The server uses them only once all have arrived and can be read, and then takes no others. Everybody in your
network can open that page while it is there, so copy them soon.

**After an update to HX Edit** they have to be copied again. Only somebody who can log in to the Pi can start that:

    sudo rm -r /opt/firewalker/line6-data
    sudo systemctl restart firewalker

Then the page is back. Until the files are copied, only the pretend pedal works. Your presets, backups and favorites are
not touched.

With a `line6-data` folder on another computer, `scp -r line6-data you@firewalker.local:firewalker/` and then
`sudo sh firewalker/install.sh` on the Pi do the same.

**These files belong to Line 6.** They are not in this project, and its license does not cover them. We
cannot give you permission to copy them. HX Edit's own license applies: read it first (`license.txt` in HX Edit's folder
on Windows). Do not pass them on, do not put them into a repository, and do not send them with a report of a problem.
Git ignores the folder, and the package for the Pi never has them.

### Names of amps and effects

`real-names.json` says what each model is based on, one to a line:

    {"real": "Klon Centaur", "ids": ["HD2_DistMinotaur"]},

Change `real` to correct a name, then restart the server. Leave it empty if there is no
real one; "Line 6 Original" counts as that too. The app then shows Line 6's name, from your own files. If the
model has a photo, change the name in `photos/photos.json` as well, and if it has a drawing of ours, in
`drawings/drawings.json`. [A script](docs/building.md#line-6s-files-with-a-script) adds an empty line for each new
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

### Your own names, notes and photos

A folder `my-gear` beside `line6-data` has what you want another way than it comes. An update leaves it alone, and the
check of the installed files does not look at it. All of it is optional, and it has the same form as the files above:

- `my-gear/real-names.json` and `my-gear/gear-notes.json`: only the entries that are to be different
- `my-gear/photos/photos.json`, with the pictures beside it
- `my-gear/stripes.svg`, `stripes-yellow.svg` and `stripes-white.svg`, for the striped colors

Use your own photos, or ones whose license allows it. Everybody in your network can see them. Do not send us other
people's photos.

On a Raspberry Pi, put the folder beside `install.sh` and run that again. What does not make sense there is left out,
and the log says so.

### Photos and drawings

`photos/` has pictures that the app shows in place of Line 6's drawings, and for microphones, which Line 6 did not draw.
Nearly all gear without a photo has a drawing from `drawings/`. To change one, or to add one, change its line in
`drawings/drawings.json` and run `node tools/draw-gear.mjs`. They show the kind of device, its color and its knobs, and
never a name, a logo or a maker's painting.

`photos/photos.json` says what each one shows, who made it, where it is from, its license, and what was changed. The app
lists them under "Photo credits". Each photo keeps its own license, which is not this project's: see
[photos/README.md](photos/README.md).

## How it fits together

| File | Job |
|---|---|
| `src/main.rs` | Starts the server, with the options that it was given |
| `src/device.rs` | What the app needs from a pedal: the `Device` trait and its data |
| `src/xl.rs` | What is so on an HX Stomp XL and may be otherwise on another HX pedal |
| `src/sim.rs` | A pretend HX Stomp XL |
| `src/pedal/` | The real pedal, over USB: `link.rs` has every request it is sent |
| `build.rs` | Puts the app's script together from `web/app/`, and the version and commit it was built from on the start page |
| `src/backup.rs` | Copies of what is on the pedal, as files, and reading them back |
| `src/files.rs` | Presets and setlists as HX Edit's files: writing and reading them |
| `src/exchange.rs` | Sends those files to the phone, and takes them from it |
| `src/releases.rs` | Looks for a newer version of the app, and asks `pi/update.py` to install it or to check the files |
| `src/my_gear.rs` | Your own names, notes and photos |
| `src/firmware.rs` | Looks up the newest firmware on Line 6's website, with the program `curl` |
| `src/responses.rs` | Turns a sound file into what the pedal keeps as an impulse response |
| `src/settings.rs` | The pedal's own settings that the app shows, with their numbers and choices |
| `src/remote/` | Copies backups, impulse responses and favorites to S3, brings or tries bringing them back, keeps the key |
| `src/s3.rs` | Puts files in S3, lists, fetches and removes them, with the program `curl` |
| `src/favorites.rs` | Starred presets, kept in `favorites.json` |
| `src/notes.rs` | Notes about presets, kept in `notes.json` |
| `src/tracks/` | Backing tracks: takes in songs, keeps them, and plays them through the pedal at any tempo |
| `src/tuner.rs`, `src/pitch.rs`, `src/mute.rs` | The tuner: listens to the string, finds its note, and mutes the pedal |
| `src/card.rs` | The pedal as a sound card, and whether the tuner or a track has it |
| `src/calm.rs` | Slows a Raspberry Pi 3 down while a track plays, so that less of the sound is lost |
| `src/wifi.rs` | Shows which Wi-Fi the Raspberry Pi is on, and asks `pi/wifi.sh` for another |
| `src/log.rs` | What the server prints, and how much of it |
| `src/passcode.rs` | The passcode that lets phones in |
| `src/undo.rs` | Remembers the changes to the preset that is playing, to undo and redo them |
| `src/assignments.rs` | What footswitches, expression pedals, MIDI and snapshots do in a preset |
| `src/edits.rs` | Works out whether the loaded preset has unsaved changes |
| `src/unsaved.rs` | The file with unsaved changes, for after the pedal was switched off |
| `src/line6.rs` | Takes in Line 6's files from the browser of the computer with HX Edit, while there are none |
| `src/models.rs` | Real names, controls, units and pictures, read from `line6-data/` |
| `src/engine.rs` | Owns the pedal on one thread, queues commands, publishes the latest state |
| `src/web.rs` | Serves `web/` and the live WebSocket at `/live` |
| `src/usage/` | Measures the processor and the memory once a minute, keeps the last day, week and month in `usage.dat`, which never grows, and tells everything else about the computer |
| `src/connections.rs` | Limits what any one device can take up of the server |
| `src/ready.rs` | Answers that stay the same, made ready once for all phones |
| `docs/` | How to [build it](docs/building.md) and [work on it](docs/developing.md), how the [code](docs/style-code.md) is written, how the [app](docs/style-app.md) looks and talks, and what is known about the [pedal](docs/pedal.md) |
| `sample-data/` | A small practice set of amps and effects, for `--simulate` and the tests |
| `backing-tracks/` | Three drum tracks to play along with |
| `photos/` | Photos of gear by others, each with its own license |
| `drawings/` | This project's own drawings of gear without a photo |
| `tools/` | Scripts for Line 6's files, those drawings, the practice set, the drum tracks, the licenses of the libraries, the checksums of the package, and screenshots |
| `tests/` | The tests. [developing.md](docs/developing.md#tests) says what each is for |
| `pi/` | What installs it on a Raspberry Pi |
| `web/` | The phone app: plain HTML, CSS and JavaScript, built into the server. `web/app/` has a file for each page, and `setup.html` asks for Line 6's files |

Choices made with the real pedal in mind:

- One thread owns the pedal, because it serves one session at a time.
- A moving knob sends many values. Ones already out of date are skipped, so the
  pedal is not flooded.
- Every edit names the preset load it was made for. If the preset has changed
  since, the edit is refused.
- Values out of range are refused, not adjusted.
- Switching presets with unsaved changes is refused unless the person agreed.
- A save only goes to the slot the preset came from. It is read back and compared
  with what was playing.
- A block that was added or removed is read back, and so are the others. The pedal
  can say yes to a request and do nothing.
- The pedal has no request to move a block. The whole preset is sent back with the block
  in its new place, along with its footswitches and snapshots, and read again to check.
- It has none to move a preset either. Every slot from the old place to the new one is written again, the same
  way as a restore: all are copied to `backups/` first, and each is read back.
- A rename lasts at once, but leaves unsaved edits unsaved. It is only for the preset
  that is playing.
- Tempo is set through the pedal's own setting, not by writing the preset back.
- It never sends more at once than the pedal says it can take. Overrunning an HX Stomp's limit locks it up
  until its power is pulled. The pedal states the limit in every reply: a real XL
  on firmware 3.80 said 512 bytes, as an HX Stomp does. Going over it on purpose has not
  been tried.

The `hx-usb` crate (MIT) is not on crates.io, so `Cargo.toml` names a fixed commit.

## License

The code, the texts and the drawings made for this project are under the [Apache License 2.0](LICENSE). [NOTICE](NOTICE)
says what that does not cover: photos, which keep their own licenses, Line 6's files, which are not here, and the names
of others. [THIRD-PARTY-LICENSES](THIRD-PARTY-LICENSES) has the libraries that are in the program.

Line 6, Helix, HX Stomp and HX Edit are trademarks of Yamaha Guitar Group. All other names of products and makers belong
to their owners too. They are used only to say what a model is based on, and nobody they belong to has anything to do
with this project. Raspberry Pi is a trademark of Raspberry Pi Ltd. This project is not connected with them.

[docs/building.md](docs/building.md) says how to build it, [CONTRIBUTING.md](CONTRIBUTING.md) how to take part, and
[SECURITY.md](SECURITY.md) how to tell about a hole.
