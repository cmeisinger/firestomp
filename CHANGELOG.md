# Changelog

What changed in each release of Firewalker. The numbers follow [semantic versioning](https://semver.org).

## 1.5.0 – 2027-01-02

**Not tried yet:** copying ideas to a real S3 bucket, recording on a real pedal while that waits, a real power cut in
the middle of a restore, and recording with somebody playing since the repair below. A test program sent made-up presets
with other blocks to one real HX Stomp XL, but nobody has done that from an app yet. Most of the other changes were
tried only with the pretend pedal, a program that acts like the real one.

**If Remote storage is on,** your ideas are copied to your bucket at Amazon after this update, also those you recorded
before. Amazon charges for the room. If you do not want that, switch Remote storage off before you update. Then your
backups are not copied either.

### New

- **Ideas are copied to S3** while Remote storage is on, also those you recorded before. **Ideas on S3**, on the Ideas
  page, lists them, brings them back and deletes them. If you delete an idea from the server, the app asks whether the
  copy should go too. Nothing is sent while something plays or is recorded. Amazon charges for the room, and a minute
  takes about 20 MB ([#79](https://github.com/cmeisinger/firewalker/pull/79),
  [#82](https://github.com/cmeisinger/firewalker/pull/82), [#91](https://github.com/cmeisinger/firewalker/pull/91))
- **Record** is on the Ideas page too ([#81](https://github.com/cmeisinger/firewalker/pull/81))
- **Live, Presets, Tuner and Ideas are in the bar at the bottom,** one tap away. **Settings > Lower bar** chooses
  other pages, up to four, for each phone ([#84](https://github.com/cmeisinger/firewalker/pull/84),
  [#85](https://github.com/cmeisinger/firewalker/pull/85))
- **The On and Off button of a block** has one color for on, whatever kind of block it is, and is red for off, in every
  palette ([#86](https://github.com/cmeisinger/firewalker/pull/86))
- **For apps that send offline changes:** new presets can be sent, and those with blocks that were added, changed, moved
  or removed. The pedal builds them in an empty slot, which can be heard. This is off until you [switch it
  on](docs/manual.md#sending-offline-changes) ([#83](https://github.com/cmeisinger/firewalker/pull/83),
  [#88](https://github.com/cmeisinger/firewalker/pull/88), [#89](https://github.com/cmeisinger/firewalker/pull/89),
  [#92](https://github.com/cmeisinger/firewalker/pull/92), [#94](https://github.com/cmeisinger/firewalker/pull/94))

### Changed

- If you muted the pedal the last time you tuned, or a track plays, **Tuner** waits a second before it mutes the pedal
  or pauses the track. So if you open it by mistake, go back within that second, and nothing stops
  ([#99](https://github.com/cmeisinger/firewalker/pull/99))
- **Restore from S3** also brings back ideas that you deleted only from the server
  ([#79](https://github.com/cmeisinger/firewalker/pull/79))
- Opening **Tuner** no longer ends a recording. It asks first
  ([#91](https://github.com/cmeisinger/firewalker/pull/91))
- **Mute the pedal**, on the Tuner page, is called **Mute while tuning** now
  ([#91](https://github.com/cmeisinger/firewalker/pull/91))
- Assigning a footswitch or a pedal offline says at once that the preset cannot be sent then
  ([#91](https://github.com/cmeisinger/firewalker/pull/91))
- In a browser, a knob that you turned offline shows its value as the pedal writes it, if the server can be reached
  ([#94](https://github.com/cmeisinger/firewalker/pull/94))
- A search for gear puts whole words first ([#97](https://github.com/cmeisinger/firewalker/pull/97))
- **For programmers:** the API is version 3. It has five new addresses for the ideas on S3, and takes presets with other
  blocks. `set_note` can say which note it is to replace. Apps made for version 1 go on working, but `put_in` with
  nothing in it is refused now. The page may only open a WebSocket to the server it came from
  ([#79](https://github.com/cmeisinger/firewalker/pull/79),
  [#83](https://github.com/cmeisinger/firewalker/pull/83), [#91](https://github.com/cmeisinger/firewalker/pull/91),
  [#95](https://github.com/cmeisinger/firewalker/pull/95), [#98](https://github.com/cmeisinger/firewalker/pull/98),
  [#107](https://github.com/cmeisinger/firewalker/pull/107))

### Repaired

- Recordings on a Raspberry Pi 3 click less. They still can ([#78](https://github.com/cmeisinger/firewalker/pull/78))
- A volume knob that stands between two steps no longer keeps the automatic backup waiting
  ([#78](https://github.com/cmeisinger/firewalker/pull/78))
- Save, Undo and restoring now also notice a change that was lost in a snapshot that is not playing. If the connection
  breaks during a save, the app says afterwards how it went ([#90](https://github.com/cmeisinger/firewalker/pull/90))
- Copying or importing into empty slots no longer makes backups with nothing in them, which could push out real ones.
  Nor is there a new automatic backup only because the pedal gave the same setting as a slightly different number
  ([#93](https://github.com/cmeisinger/firewalker/pull/93))
- If the server stops during a restore, such as in a power cut, the Backups page says so afterwards, and what to do
  ([#93](https://github.com/cmeisinger/firewalker/pull/93))
- Tracks can be deleted on a full memory card. An idea that could not be finished because of the card is tried again
  before the next recording begins, and no longer only after a restart
  ([#95](https://github.com/cmeisinger/firewalker/pull/95))
- Restoring or importing one preset stops and says so if somebody put another preset in that slot while the question was
  open, such as from another phone ([#103](https://github.com/cmeisinger/firewalker/pull/103))
- In the same way, a note no longer goes to the wrong preset, and the app asks before it replaces what somebody else
  wrote meanwhile. Moving a preset no longer drops unsaved changes that the question did not mention
  ([#104](https://github.com/cmeisinger/firewalker/pull/104))
- **Restore all** no longer drops changes that somebody makes to another preset on another phone while you are asked. It
  is refused then. Moving stops if the slot that the preset goes to has another one by then
  ([#107](https://github.com/cmeisinger/firewalker/pull/107))
- Words that you typed for the note of one preset stay when you begin a note for another. If two people keep a note for
  the same preset in the same moment, the second one is told, and neither note is lost
  ([#107](https://github.com/cmeisinger/firewalker/pull/107))
- An idea is no longer deleted from S3 or from the server if the question said that there is another copy, and that one
  is gone by the time you agree ([#107](https://github.com/cmeisinger/firewalker/pull/107))
- On a phone on its side, Undo, A/B and Save no longer cover the pages in the lower bar, where a tap on **Tuner** could
  hit **Save**. On small phones the pages make way for them, and can still be opened from the menu
  ([#105](https://github.com/cmeisinger/firewalker/pull/105))
- **Stop** is no longer hidden under "Waiting for the server…" while you record
  ([#105](https://github.com/cmeisinger/firewalker/pull/105))
- Offline in a browser, a knob no longer shows a wrong number after Undo or A/B, or after you left the preset and came
  back. The value itself was right ([#105](https://github.com/cmeisinger/firewalker/pull/105))
- If you step to another preset while a set list is on, the Live page says in which slot the song is
  ([#101](https://github.com/cmeisinger/firewalker/pull/101))
- If an idea does not come back from S3, the app says whether it is gone there or damaged
  ([#100](https://github.com/cmeisinger/firewalker/pull/100))
- When the song that is on is removed from its set list, the set goes on with the next one. If it was the last one, the
  set goes on with the next song you add ([#96](https://github.com/cmeisinger/firewalker/pull/96))
- Going back closes an open question first. **Add a block** closes if another phone loads another preset
  ([#96](https://github.com/cmeisinger/firewalker/pull/96))
- If some of several IRs that you add cannot be used, the app names each of them, and a longer list stays until you tap
  it ([#96](https://github.com/cmeisinger/firewalker/pull/96), [#99](https://github.com/cmeisinger/firewalker/pull/99))
- A knob that you turn offline is kept as soon as you let go of it, in apps that keep offline changes. Sending them no
  longer says "Save them first" although nothing was changed ([#89](https://github.com/cmeisinger/firewalker/pull/89),
  [#94](https://github.com/cmeisinger/firewalker/pull/94))
- Turning a knob is a little less work for the phone ([#87](https://github.com/cmeisinger/firewalker/pull/87))
- The small word on each block, such as its type, is easier to read
  ([#97](https://github.com/cmeisinger/firewalker/pull/97))
- What is new in a release is shown without line breaks in the middle of a sentence
  ([#97](https://github.com/cmeisinger/firewalker/pull/97))
- If setting up HTTPS did not come to its end, the installer no longer gives you an address with https
  ([#97](https://github.com/cmeisinger/firewalker/pull/97))
- If the pedal stops answering, the log has what was said last and what a phone had asked for, without names, to find
  out why ([#80](https://github.com/cmeisinger/firewalker/pull/80),
  [#97](https://github.com/cmeisinger/firewalker/pull/97))

### Going back

- If you switched on sending presets with other blocks, take `--try-offline-blocks` out of `/etc/firewalker.conf` before
  you go back to 1.4.0. That version does not know it, and does not start with it
- Ideas on S3 stay there and go on costing money, and 1.4.0 has no page to see or delete them. So delete those you do
  not want before you go back. Ideas that you deleted only on S3 are copied there again after the next update, if they
  are still on the server

## 1.4.0 – 2027-01-01

**Record** is new, and was not tried yet with somebody playing: make a short recording first, and listen to it. Sending
offline changes was tried on one real pedal. Most of the rest was tried only with the pretend pedal.

**If you set up HTTPS:** after updating, run this once on the Pi, with your own name:
`sudo sh /usr/local/lib/firewalker/package/https.sh pedal.example.com`. Otherwise, what an app sends to that name
without `https://` in front can get lost on the way. It asks first, and restarts the app, so save your preset before.

### New

- **Record,** on the Live page, keeps what you play, both the finished sound and the guitar alone. You find it under
  **Ideas** in the menu, to listen to, rename or download. Ideas are only on the server: no backup has them, and they
  are not copied to S3 ([#57](https://github.com/cmeisinger/firewalker/pull/57))
- **For apps that keep offline changes:** in such an app, presets that you change **Offline** are still there after it
  was closed. Blocks can be added and changed there too, and a preset can be built from an empty slot. Knobs show their
  values as the pedal writes them. In a browser, offline changes are still forgotten
  ([#58](https://github.com/cmeisinger/firewalker/pull/58), [#59](https://github.com/cmeisinger/firewalker/pull/59),
  [#72](https://github.com/cmeisinger/firewalker/pull/72))
- **Such an app can send offline changes to the pedal.** It shows each value before and now, and asks first if the
  preset has changed on the pedal since. This is off until you [switch it on](docs/manual.md#sending-offline-changes).
  New presets cannot be sent yet, nor those with blocks that were added, changed, moved or removed
  ([#61](https://github.com/cmeisinger/firewalker/pull/61), [#63](https://github.com/cmeisinger/firewalker/pull/63),
  [#64](https://github.com/cmeisinger/firewalker/pull/64), [#66](https://github.com/cmeisinger/firewalker/pull/66),
  [#70](https://github.com/cmeisinger/firewalker/pull/70), [#71](https://github.com/cmeisinger/firewalker/pull/71),
  [#76](https://github.com/cmeisinger/firewalker/pull/76))
- **For programmers:** [the API is described in full](docs/api.md), `/api` says which version of it the server has, and
  commands can have a number that comes back with the answer ([#73](https://github.com/cmeisinger/firewalker/pull/73),
  [#74](https://github.com/cmeisinger/firewalker/pull/74), [#75](https://github.com/cmeisinger/firewalker/pull/75)). The
  server for [testing other programs](docs/developing.md#testing-another-program-with-it) can cause trouble on purpose
  ([#62](https://github.com/cmeisinger/firewalker/pull/62))

### Repaired

- A tap while the app says "Waiting for the server…" is no longer carried out later, when you do not expect it
  ([#60](https://github.com/cmeisinger/firewalker/pull/60))
- Scrolling over a knob with a finger no longer turns it ([#60](https://github.com/cmeisinger/firewalker/pull/60))
- On a phone on its side, **Undo**, **A/B** and **Save** no longer cover the blocks. Questions stay above the phone's
  keyboard ([#60](https://github.com/cmeisinger/firewalker/pull/60))
- The app no longer makes a new automatic backup at every start if nothing is different. That happened with some
  settings of the pedal. If only a few backups are kept, each of these pushed out an older one. After restoring such a
  setting, the app also no longer says that the pedal did not take it
  ([#69](https://github.com/cmeisinger/firewalker/pull/69))
- Offline, moving a block over a place where a path parts or joins now does the same as on the pedal
  ([#59](https://github.com/cmeisinger/firewalker/pull/59))
- **Delete** in Offline says so if it cannot delete, as no slot is empty. Until now, nothing happened
  ([#77](https://github.com/cmeisinger/firewalker/pull/77))
- If setting up HTTPS a second time goes wrong, the app can still be reached without it
  ([#77](https://github.com/cmeisinger/firewalker/pull/77))
- A program that imports a single preset without naming a slot is refused. Until now, that replaced 01A
  ([#76](https://github.com/cmeisinger/firewalker/pull/76))

### Going back

- If you switched on sending offline changes, take `--try-offline-edits` out of `/etc/firewalker.conf` before you go
  back to 1.3.0. That version does not know it, and does not start with it

## 1.3.0 – 2026-12-31

Nearly everything here was tried only with the pretend pedal, not yet with a real one.

### New

- **Set lists:** put songs in the order you play them, each with its preset. Tap a song to load its preset. A row on the
  Live page then says which song is on and which comes next, with arrows to go from song to song. If you move a preset,
  its songs go along ([#54](https://github.com/cmeisinger/firewalker/pull/54))
- **The bar at the bottom** now has only two buttons, on a phone, a tablet and a computer alike. The flame on the left
  goes to the start page, and the three lines on the right open a menu with all the other pages
  ([#52](https://github.com/cmeisinger/firewalker/pull/52), [#54](https://github.com/cmeisinger/firewalker/pull/54))
- **Tuner:** two more views to choose from. **Strobe** compares the vibration of the string with the exact note, as a
  real strobe tuner does. **Like the pedal** has boxes and arrows, as on the pedal's own tuner
  ([#51](https://github.com/cmeisinger/firewalker/pull/51), [#53](https://github.com/cmeisinger/firewalker/pull/53))
- **Changes you did not save:** if you load another preset in the app without saving, your changes are now kept under
  **Earlier versions…** of the preset they were made to. Changes that you leave behind on the pedal itself are still
  lost ([#42](https://github.com/cmeisinger/firewalker/pull/42))
- **Earlier versions…** shows what would change if you put a version back, such as "Drive 7.0 → 5.0"
  ([#42](https://github.com/cmeisinger/firewalker/pull/42))
- **Keep this as a try,** at the end of the Live page, keeps a sound while you work on another. A row of numbers under
  the snapshots switches between up to six tries of the preset, and **…** beside them shows how they differ
  ([#46](https://github.com/cmeisinger/firewalker/pull/46))
- **Keep for other presets…,** on the card of an amp or effect, keeps that block with its knobs as they are. You find it
  under **Kept blocks**, at the top of the list when you add or change a block
  ([#44](https://github.com/cmeisinger/firewalker/pull/44))
- **Surprise me,** at the end of the Live page, puts a random amp, drive and reverb in the preset that is playing. One
  **Undo** brings your sound back ([#47](https://github.com/cmeisinger/firewalker/pull/47))
- **Speed trainer,** on the Tracks page, helps you practice a hard part. A loop begins slower, and gets a little faster
  each time around until it is at the track's tempo. The notes stay as high as they are
  ([#45](https://github.com/cmeisinger/firewalker/pull/45))
- **A preset for a track:** tap **…** beside a track and choose one. Starting the track on the Tracks page then loads
  that preset first, and asks before that if you have unsaved changes
  ([#43](https://github.com/cmeisinger/firewalker/pull/43))
- **Offline** shows your own presets, with their blocks and knobs, as they are in the newest backup. Try whatever you
  like there: your pedal does not change. Without a backup, you see the placeholder presets as before
  ([#49](https://github.com/cmeisinger/firewalker/pull/49))
- **A new guide,** [Three sounds to build](docs/three-sounds.md), leads from an empty preset to a clean sound and a
  crunch, adds a lead to the crunch, and explains the words on the way
  ([#48](https://github.com/cmeisinger/firewalker/pull/48))
- **A package for the 32-bit Raspberry Pi OS,** `firewalker-pi-32bit.tar.gz`, for every Raspberry Pi. Nobody has tried
  it on a real one yet. If your Pi can run the 64-bit system, that is the better choice
  ([#40](https://github.com/cmeisinger/firewalker/pull/40))
- **A shorter README.** Its details are now in documents of their own, about the Raspberry Pi, backups and S3, and gear.
  The pictures show real photos of gear, and [a list](docs/photo-credits.md) says who took them
  ([#35](https://github.com/cmeisinger/firewalker/pull/35), [#41](https://github.com/cmeisinger/firewalker/pull/41))
- **For programmers:** a server with a pretend pedal, for
  [testing other programs](docs/developing.md#testing-another-program-with-it)
  ([#55](https://github.com/cmeisinger/firewalker/pull/55))

Set lists and kept blocks are copied to S3 too, if you use that.

### Repaired

- If you turned a knob on the pedal and tapped another preset right after, the change was lost without a question. Now
  the app asks, as for any other unsaved change. Deleting, moving, restoring and importing presets no longer lose such
  a change either: nothing is done then, and the app says why ([#39](https://github.com/cmeisinger/firewalker/pull/39))
- After you put back an earlier version, or a backup or a file from this app replaced the preset that is playing, one
  **Undo** plays your sound from before again. Until now it could go back too far, or there was nothing to undo. The
  slot keeps what was put there until you save ([#39](https://github.com/cmeisinger/firewalker/pull/39))
- What you changed just before you tapped **A/B** is no longer lost if Firewalker breaks off while you listen to the
  saved version ([#39](https://github.com/cmeisinger/firewalker/pull/39))
- A damaged file no longer keeps Firewalker from starting. After a power cut, one damaged file was enough for that, such
  as the one with the favorites or the passcode. Now the app starts without it, and the Live page says what is missing
  and what to do. If you copy to S3, **Restore from S3** still finds the favorites, notes and tracks from before. A
  power cut can now hardly damage these files ([#37](https://github.com/cmeisinger/firewalker/pull/37))
- If a mistake in Firewalker stops the part that talks to the pedal, the app now says so, and on a Raspberry Pi
  Firewalker starts again by itself within about a minute. Before, the app looked as if all was well, but did nothing
  ([#39](https://github.com/cmeisinger/firewalker/pull/39))
- If you change something and then change it back, the app no longer asks you to save. Before, it only noticed this for
  changes made on the pedal itself ([#36](https://github.com/cmeisinger/firewalker/pull/36),
  [#38](https://github.com/cmeisinger/firewalker/pull/38))
- **Edited** could be missing although something was not saved: after you turned a knob on the pedal in a preset that
  the app had loaded, and after you undid that while another snapshot still had changes
  ([#36](https://github.com/cmeisinger/firewalker/pull/36))
- The list of what you changed also names what is different in the other snapshots
  ([#36](https://github.com/cmeisinger/firewalker/pull/36))
- A backup always stays if you gave its folder a name of your own. Before, an automatic one was still deleted after
  about a month ([#38](https://github.com/cmeisinger/firewalker/pull/38))
- If the connection is lost while you write a note, your words are there when you open the note again, as long as the
  app stays open ([#38](https://github.com/cmeisinger/firewalker/pull/38))
- An open list of **Earlier versions…** now also shows what another phone has just saved
  ([#56](https://github.com/cmeisinger/firewalker/pull/56))
- The steps for a firmware update now say when to move the USB cable, if your pedal is plugged into a Raspberry Pi, and
  when to copy Line 6's files again ([#38](https://github.com/cmeisinger/firewalker/pull/38))
- The messages about a missing pedal and a full disk no longer say "this computer". That sounded like the device in
  your hand ([#38](https://github.com/cmeisinger/firewalker/pull/38))

### Updating, and going back

- The project is now called Firewalker on GitHub too. Links with its earlier name still lead there. Because of the new
  name, versions 1.1.0 to 1.2.1 can no longer update from the app: update those once
  [by hand](docs/raspberry-pi.md#updates-from-the-app) ([#33](https://github.com/cmeisinger/firewalker/pull/33))
- An update from the app keeps to the system you have, 64-bit or 32-bit
  ([#40](https://github.com/cmeisinger/firewalker/pull/40))
- If you go back to version 1.2.2, the tracks stay, but they forget their presets and what you set for the speed trainer
  as soon as something about a track changes there ([#43](https://github.com/cmeisinger/firewalker/pull/43),
  [#45](https://github.com/cmeisinger/firewalker/pull/45))

## 1.2.2 – 2026-12-28

- Updates from the app keep working if this project gets another name on GitHub. Versions before this one can then no
  longer look for updates, so install this one before that ([#32](https://github.com/cmeisinger/firewalker/pull/32))
- The manual says when old backups are deleted without a question
  ([#31](https://github.com/cmeisinger/firewalker/pull/31))

## 1.2.1 – 2026-12-28

- Processor and memory shows the temperature in °F
- **Check for updates** asks GitHub again when you tap it, at most every 5 minutes. Before, the answer could be an hour
  old
- Updates: **Install** is above the words about the new version, and the link to GitHub is there also when you have the
  newest one. If the check finds damaged files while there is a newer version, you can install that one to repair them.
  If the Pi does not begin to install, the page says so. After an installation, it no longer
  shows what an earlier check found
- **Save your changes first?** says on its buttons which preset comes next, and fits on a phone on its side
- The page of a piece of gear says what its photo shows if that is not quite the same, such as a reissue
- **Keep at most**, under Backups: if an answer of the server got lost, old copies on S3 could be deleted without a
  question. Now nothing is changed then. While there is a limit, the app also asks before you switch copying to S3 on
  or choose another bucket or folder, as older copies there can be deleted. It no longer asks if you choose to keep more
  than before
- Processor and memory: after the Raspberry Pi was off for a day or more, what was measured before is there at once, not
  only after a minute
- If Line 6's files are damaged, the page for them says so in plain words, and what to do. It also refuses a picture
  that is cut off, and files that would make every start take minutes. If you load that page again while it copies, you
  can begin again at once
- If the Raspberry Pi's clock was ahead for a while, updates and the check of the files no longer refuse with "just now"
  until that time has come
- `install.sh` and `https.sh` say so if the program beside them is missing or lacks the right to run
- The Line 6 Catalyst has a drawing of its own
- Many corrections in the README, the manual and the other documents

([#28](https://github.com/cmeisinger/firewalker/pull/28), [#29](https://github.com/cmeisinger/firewalker/pull/29),
[#30](https://github.com/cmeisinger/firewalker/pull/30))

## 1.2.0 – 2026-12-28

- A page under Settings shows how much of the processor and the memory the app and the whole computer used, for the last
  hour, day, week or month, also over restarts. **Everything about the computer** there adds each core, the temperature,
  the memory card, the network and more. Only on a Raspberry Pi or another computer with Linux
  ([#18](https://github.com/cmeisinger/firewalker/pull/18),
  [#20](https://github.com/cmeisinger/firewalker/pull/20),
  [#26](https://github.com/cmeisinger/firewalker/pull/26))
- The start page shows the version of the app, beside its build
  ([#14](https://github.com/cmeisinger/firewalker/pull/14))
- The three striped palettes have new stripes, which cross at odd angles
  ([#15](https://github.com/cmeisinger/firewalker/pull/15))
- After Line 6's files are copied, or the pretend pedal is chosen, the page always changes to the app. Now and then a
  browser got the old page once more, which did nothing until it was loaded again
  ([#13](https://github.com/cmeisinger/firewalker/pull/13))
- "Save your changes first?" can show what changed, as the question before saving does
  ([#16](https://github.com/cmeisinger/firewalker/pull/16))
- Photos for 65 more amps, cabs, effects and microphones, such as the Roland JC-120, the Vox AC-30, the Fender Deluxe
  Reverb and the Boss SD-1. Photo credits, in Settings, says who took them, and where one shows a
  close relative instead ([#17](https://github.com/cmeisinger/firewalker/pull/17),
  [#19](https://github.com/cmeisinger/firewalker/pull/19),
  [#21](https://github.com/cmeisinger/firewalker/pull/21))
- Nearly everything else that is based on real gear has a drawing of its own, in its typical color and with its knobs
  ([#22](https://github.com/cmeisinger/firewalker/pull/22),
  [#25](https://github.com/cmeisinger/firewalker/pull/25))

## 1.1.0 – 2026-12-27

- Updates from the app: on a Raspberry Pi, Settings says when there is a newer version, and installs it. If it does
  not start, the one before comes back. 1.0.0 cannot do that yet: install this version by hand once, as the README
  says ([#7](https://github.com/cmeisinger/firewalker/pull/7))
- Opening Settings asks GitHub for the newest version, at most once an hour
  ([#7](https://github.com/cmeisinger/firewalker/pull/7))
- On a Raspberry Pi, the app can no longer write to its own program
  ([#7](https://github.com/cmeisinger/firewalker/pull/7))
- Check the installed files on a Raspberry Pi against their SHA-256 checksums, from Settings or by hand
  ([#7](https://github.com/cmeisinger/firewalker/pull/7))
- Choose how many backups to keep, under Settings, Backups. The oldest go for new ones, on S3 too. The newest full one
  always stays. For S3 the key needs one more right, `s3:DeleteObject`
  ([#9](https://github.com/cmeisinger/firewalker/pull/9))
- A folder `my-gear` for names, notes, photos and stripes of your own, which updates leave alone
  ([#7](https://github.com/cmeisinger/firewalker/pull/7))
- A manual for everybody who uses the app: docs/manual.md ([#4](https://github.com/cmeisinger/firewalker/pull/4))
- Raspberry Pi OS (64-bit) is the system this app is made for. Installing it takes no more than the package of a
  release: no Rust and no Git, and no Python on the PC or Mac ([#8](https://github.com/cmeisinger/firewalker/pull/8))
- The package is called `firewalker-pi-64bit.tar.gz`, so that its name says which system it is for. There is none for
  the 32-bit Raspberry Pi OS ([#7](https://github.com/cmeisinger/firewalker/pull/7))
- Line 6's files are copied in the browser of the PC or Mac that has HX Edit. Without them the server shows a page
  that asks for them, where it did not run before. The same page has a pretend pedal to look around with
  ([#8](https://github.com/cmeisinger/firewalker/pull/8))
- How to build it, also for a PC or a Mac, is in docs/building.md
  ([#8](https://github.com/cmeisinger/firewalker/pull/8))

## 1.0.0 – 2026-12-27

The first public release.

### Playing and changing sounds

- Control an HX Stomp XL from a phone, a tablet or a computer: presets, snapshots, tempo, blocks and their knobs. What
  is changed on the pedal shows at once
- Add, remove, replace and move blocks, and split a preset into two signal paths
- Undo and redo, compare with the saved version, and see what was changed before saving
- Save changes as a new preset, and leave the old one as it was
- Step through amps with arrows. Each comes back as it was left, and knobs can be kept
- Assign footswitches, pedals, MIDI and snapshots, with the color of a switch
- Rename snapshots, and copy one over another
- Unsaved changes are offered again after the pedal was off
- See where the mic stands on the speaker, and drag it
- A tuner for guitar and bass, which can mute the pedal. It needs a Raspberry Pi

### Backing tracks

- Songs from a phone or computer play through the pedal, and come out of the amp together with the guitar. This needs a
  Raspberry Pi
- MP3, M4A, FLAC, WAV, AIFF and Ogg, up to 15 minutes and 200 MB each, and 5 GB in all
- A part to repeat, a volume for each track, and a tempo from 50 to 120%, at which the notes stay as high as they are
- A track goes on when presets change or the phone is locked
- Three drum tracks to start with
- A Raspberry Pi 3 runs slower while a track plays, and asks the pedal for news less often. That
  makes it crackle much less, but it still can

### Presets and gear

- All presets on one page, with favorites, notes, search and moving by dragging
- Rename, copy and delete presets
- Export and import presets and setlists as HX Edit's files
- What each amp, effect and microphone is based on, what it is like, and what its knobs do
- Which presets have an amp or effect
- Real names, which can be corrected in a file, or Line 6's names and drawings from your own HX Edit
- Photos of some of the real gear, with their credits
- Players and videos of a piece of gear, if you add them to your own copy of the notes. None are included

### Backups

- Back up and restore the presets or the whole pedal, by hand and once a day
- Earlier versions of each preset, which can be heard before one is put back
- Copies in an S3 bucket, restoring from there, and a way to try that out beforehand
- Word on the Live page if backups or copies have stopped

### The pedal

- Device settings, impulse responses, and how presets are numbered
- The firmware's version, and whether there is a newer one. HX Edit installs it

### Looks and use

- Three looks for the Live page, and fifteen color palettes
- Fits phones, tablets and computers, and works with a mouse and a keyboard
- A start page that waits for the pedal, and lets go of it so that HX Edit can use it
- An offline mode with placeholder presets, to look around without the pedal

### Raspberry Pi

- A package that installs and updates it, with a user of its own that has few rights
- HTTPS with a certificate that renews itself, for a name in Amazon Route 53
- A Wi-Fi of its own for playing away from home, and joining others from the app
- The start page says how long it has been on

### Who gets in

- A passcode for other devices, which can be switched off. **The installer for the Raspberry Pi switches it off**
- An option to only look at the pedal, `--view-only`
- Other websites cannot reach the server

### To know

- **None of Line 6's files are included.** A real pedal needs files that you copy from your own HX Edit. README.md says
  how.
- Without them there is a pretend pedal, with a small practice set of amps and effects.
- Some things were only tried with the pretend pedal so far. README.md lists them.
- It was tried with an HX Stomp XL on firmware 3.80, and with no other pedal.
