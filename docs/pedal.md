# What is known about the HX Stomp XL

Line 6 documents none of this, so any of it can be wrong, or change with a new firmware.

## Before you let anything near a real pedal

It holds somebody's own sounds, and it is easy to lose them.

- Tests and experiments use `--simulate`. Without it, the program takes hold of the pedal. Use the real one
  only if its owner agreed, and with `--view-only` unless something has to be written.
- Make a full backup first. Put everything back afterward, and compare all 128 slots before and after.
- Write only to a blank slot, and check on the pedal right before that it is blank: it is called "New Preset" and has no
  blocks. The name alone proves nothing, as people build a sound and never rename it. If in doubt, it is in use.
- Never try to find the sending limit by going over it. The pedal then locks up until its power is pulled.
- One program at a time can use it. Close HX Edit, and stop the server with Ctrl+C.
- `tests/real/run.mjs` tries everything on a real pedal. It shows a plan first, and needs a code for that plan.

## Where this comes from

- **From watching a real HX Stomp XL** with firmware 3.80 over USB: what it answers, what it announces and how long it
  takes. Most of the list below.
- **From [tonepush](https://github.com/crmne/tonepush)** (MIT): the libraries that speak with the pedal, and recordings
  of HX Edit with an HX Stomp.
- **From HX Edit's own program:** the numbers, names and choices of the pedal's settings, in `src/settings.rs`. They
  were read from the program itself. The numbers hold fitting values on a real XL.
- **From the files that HX Edit installs:** which models and controls there are, and what the numbers mean. None of
  these files are here. The program reads each user's own copy.

If you add something, say honestly where it is from.

## What it does

- 32 banks of A to D: slot 0 is 01A, slot 9 is 03B. 128 slots.
- It takes 512 bytes that it has not confirmed (`SEND_WINDOW`). It states this in every reply.
- It says yes to requests that it then ignores. Read back everything that is written.
- Storing takes time, and it answers late or not at all meanwhile. The waits in
  `src/pedal/` were measured. Do not shorten them for speed.
- There is no request to move a block. The whole preset is written back with the block moved.
- No request to move a preset is known. Every slot that changes is written again, with its name.
- A rename is stored at once. It does not store unsaved edits, or undo them.
- Settings are numbered. Numbers 16 (tempo), 28 (current preset) and 157 (where the volume knob
  stands) are not treated as settings. A volume knob that stands between two steps is announced again and again, such
  as 0.66 and 0.67 by turns, with nobody near the pedal. The app passes over that (`matters` in `src/edits.rs`), as each
  look at the preset costs a recording some sound, and as it kept the automatic backup waiting.
- From HX Edit's program: it has a table with the number, name and kind of every setting up to 136, which
  matches a real XL. Its device settings for an XL are 95 (tip) and 96 (ring) of the EXP/FS
  jack, 129 (Tap), 130 (FS7) and 131 (FS8). 97 to 99 are for a Stomp, not an XL.
- More known settings: 14 is what the tempo follows, 15 the tempo for all presets, 27 how presets
  are numbered, 190 to 200 and 203 the Global EQ.
- A full backup was compared with HX Edit's own: the impulse responses are the same.
- A pedal introduces itself to whoever opens service 5: a name (`P33Main` for an HX Stomp), its serial number
  and its firmware version. This was only seen in recordings of HX Edit with an HX Stomp, not yet on an XL.
- The version inside a preset is that of whatever saved it. On an XL with 3.80, half of them say 3.79.
- HX Edit updates the firmware by restarting the pedal in another mode. How is not known, so this app does not.
- Slots for impulse responses count from 0, and from 1 on the pedal's screen. One is 48 kHz, one side and
  2048 samples. More would lock the pedal up, and so would reading an empty slot.
- HX Edit's "Stereo IR Import" is a preference of the program, not the pedal. In a recording its left and
  right were swapped.
- Snapshots are renamed and copied by writing the whole preset back.
- What is on in a snapshot that never played can only be written once it counts as played. As far as we can tell,
  playing it for a moment is not enough on a real XL: a block has to be switched in it. So while the app builds a
  preset, it has such a snapshot play and switches the blocks there (`src/pedal/rebuilding.rs`). Before the app did
  that, one check of `--only offline` failed on a real XL. Since then, it has passed.
- The pedal itself stores some values that are outside the range of their knob. So a restored preset can have such
  values, and the app leaves them as they are: a strict check could refuse somebody's own sounds.
- A split and a join each hold the slot they come before. A preset with one path has 0 or 1 and 9 there.
  Blocks on the second path are always between the two, in all 20 presets of a real XL that have
  any. Those presets also have a mark (20, 18) in both, which is off in all others.
- A column holds one block, on either path. In the same 20 presets no column has two. An earlier version of the app once
  put two amps in one column: the pedal kept both when read over USB, but its screen showed only the one on the second
  path. Whether the other one was heard is not known. Now `arrange` gives each its own column.
- A preset with 8 blocks on two paths was put together from a file (`src/pedal/building.rs`) and kept as asked,
  split and join included, two in one column. Then the pedal did not answer when asked for the names, and
  the import was reported as stopped. The names are on the control channel, which had been quiet for the seconds that
  putting it together took.
- Twice an XL with 3.80 sent a message that was empty or ended too early. Why is not known. The
  length before it still says where the next one begins, so the app steps over it, reads everything again and logs it
  (`src/pedal/unreadable.rs`). Look in the log for "unreadable" to find out more.
- A pedal stops answering on a channel that has been quiet for some seconds, until it is connected again. That was
  measured on a Helix Floor, and is the likely reason here. So `Link` sends a keep-alive on all channels at least
  every 0.7 s between requests (`HEARTBEAT`), however long a job is. While a track plays or an idea is recorded, it does
  so about every 2 s (`CALM_HEARTBEAT`): an XL with 3.80 still answered with 3 s between them, but not with 5 or 8 s.
- A preset lists what each controller moves: 0 is none, 1 and 2 the expression pedals, then the footswitches, MIDI
  and snapshots. In all presets of a real XL there are 13 lists: footswitches 1 to 8 are 3 to 10, which their own lists
  confirm, snapshots are 12, and MIDI is 11. The USB library has the numbers of an HX
  Stomp, where MIDI is 8: on an XL that is footswitch 6. So `src/pedal/assigning.rs` counts the lists.
- A footswitch that switches a block is only in the footswitch's own list, with its name (14) and LED color (16, as in
  HX Edit's list). Both stay there after they are taken back: 13 and 15 say whether they count. Number 6 in what
  a switch does is the color of that type of effect, bright or dim, whatever color was chosen.
- Every kind of assignment was tried on a real XL in a blank slot: it was made within 0.3 s, and was the same after
  saving and loading. What a foot, a pedal or a MIDI cable then does was not tried.
- While it loads a preset it speaks of a block (49) before it says that it is done (4), and does not always say that
  it began (8). That is no edit.
- A preset showed unsaved changes several times on a real XL though nothing was different. Which announcement did that
  was not recorded. So `src/edits.rs` compares what plays with the preset as it was loaded and as it is stored, and
  takes back an edit that nothing shows, after a second look 0.4 s later. The log then says "Nothing is unsaved". What
  the app itself changed stays an edit.
- Undo writes the whole preset back as it was, as moving a block does. Turning one control without a pause of a second
  is one change. A/B writes the whole preset too. All of it was tried on a real XL, and worked. The version with the
  changes is then only in the server, which puts it back when it stops.
- Over USB it is also a sound card: 8 channels each way, 48 kHz, 32 bits. It sends nothing until it is sent something,
  so silence goes to it while the tuner listens. Channels 1 and 2 are its own sound, 5 and 6 the guitar as it comes in,
  and the others were empty.
- What a computer sends on the first two channels comes out with the guitar: chords and tones sent with
  `aplay` were heard through the amp. Only one program can send, so a track, the tuner and a recording take
  turns (`src/card.rs`).
- All eight channels come in one stream. Before the app could record, this was tried on a Raspberry Pi 3: channels 1, 2
  and 5 were written to its memory card for two minutes, with nothing reported lost, 7% of the processor in use, and no
  wait longer than 0.13 s. But sound was lost without a word: a Pi 3 loses 1 ms of it once to three times a second, also
  if nothing else runs. All channels are zero there. At its full speed it loses more.
- Each keep-alive during a recording costs the Pi 3 more: 2 to 5 ms in which pieces are missing and others are in the
  wrong order. Reading presets costs far more. So while `src/calm.rs` asks for it, keep-alives are fewer, and what
  nobody waits for is read later. `src/ideas/mend.rs` fills the gaps that are left, up to 6 ms. Of four recordings of
  20 s with the pedal at rest, two without the filling had 1.4 and 2.8 damaged spots a second, and two with it 0.2 and
  0.3. Now and then a stretch of up to 0.1 s is scrambled, nobody knows why, and that stays. In a recording of somebody
  playing for 22 s, 51 sudden jumps became 13, most of them where a string was picked.
- MIDI controller 68 on channel 1 opens its tuner, and also closes it. It only switches: the value says nothing. With
  the tuner open, channels 1 and 2 are silent (below -170 dB, else the noise is at about -90), and 5 and 6 go on. A loud
  strum can crackle when it is cut off. Once its tuner stayed open when told to close about a second after it opened, so
  the server listens for the sound to come back.
- While its tuner is used, an XL announces event 22 without the last value, several times in a row. That is unreadable,
  but nothing is wrong. Counting it as a fault once cost the connection each time the tuner opened.

## Not tried on a real pedal

The usual set of `tests/real/run.mjs` has passed on an XL with firmware 3.80, and so has `--only offline`, which sends
offline edits, also those for which the pedal builds the preset in a blank slot (`--try-offline-blocks`). Not tried yet:

- Using the pedal while an offline edit is being written, such as turning a knob or loading that slot, and sending
  presets with other blocks from an app
- Changing device settings and preset numbering (`--also settings`)
- Installing, renaming and deleting impulse responses (`--also irs`)
- Restoring settings, impulse responses and favorites
- Importing a whole setlist (**Import all**), and a real power cut while the app restores, imports or moves presets
- Moving a block to the other path while a footswitch or pedal is assigned to it
- Changing a block for another model: whether it keeps its footswitch, and stays off if it was off
- Recording ideas in the app (**Record**) for 15 minutes, while presets change, or with somebody playing since the gaps
  are filled. The longest one was a minute and a half, without anybody playing
- Copying ideas to a real S3 bucket, bringing them back from there, deleting them there, and recording while copying
  waits
- Playing a track since keep-alives are fewer meanwhile. That was only tried while recording
- What came after version 1.2.2, above all set lists, several tries, kept blocks, **Surprise me**, a preset for a track,
  the speed trainer, and the tuner's views **Strobe** and **Like the pedal**. Which arrow of the pedal's own tuner is
  lit when a string is too low is a guess. How much each of its large boxes stands for was measured from a picture
