# Style of the app

How Firewalker looks, talks and behaves. It gets used on a dark stage, with a guitar on, by somebody
who has one hand free and no time. How the code is written is in [style-code.md](style-code.md).

## What comes first

1. **Never lose a sound.** Whatever cannot be undone is asked about first, and what it replaces is
   copied first.
2. **What is on screen is true.** It shows what the pedal says, not what somebody hoped for. If the
   connection is gone, it does not look as if it is there.
3. **It can be used without looking for long.** Big targets, few words, and things stay where they were.

## Words

- Short and plain, as to a friend: "Plug the pedal in." No technical words, no error codes.
- Say what happened, then what to do: "The server did not answer. Try again."
- Say it from the user's side: "Your unsaved changes will be lost."
- A button says what it does: **Save to 03B**, **Discard and load**. Not "OK" or "Yes".
  One that opens a choice names none of the choices, and ends in "…": **Save…**
- A question names the thing: "Remove Green Push?"
- Sentence case everywhere: "Back up presets". Sentences end with a period, buttons and titles do not.
- "…" for something still going on: "Saving…"
- The pedal's own words for the pedal's things: preset, snapshot, block, and `01A` for a slot.
- Say "server", never "backend" or "host", and "phone" also for a tablet.
- Real gear first, with "Helix: …" under it. With Line 6 names on, only Line 6's names and drawings,
  and no descriptions.
- What the menus are called follows the pedal's own screen. Lists of gear and the choices in a
  drop-down menu are in alphabetical order by the name shown. Only what has an order of its own keeps it:
  slots, places in the sound, notes, and steps from low to high such as note lengths.

## Colors

- Only the variables at the top of `web/app.css`. There are fifteen palettes, and each has to work.
- `--signal` is for what matters now: the main button, the slot, what is chosen. `--danger` is for losing something,
  and for mistakes, never for good news. `--red` is the same in every palette, and only for the Live page: **Rename**,
  **Delete…**, and a block that is off, on its card's **Off** button and in its light on the pedalboard. When the block
  is on, the button and the light have `--active`. That is the same as `--signal`, but green in the palettes where
  `--signal` is close to red. Each kind of block has its own color, the same everywhere. The tuner's view
  **Like the pedal** has fixed colors too, as the pedal's screen has.
- Text has a contrast of at least 4.5 to 1 with what is behind it, in every palette. A test checks it. So a small word
  in the color of a block is mixed with the color of the text.
- Color is never the only sign. What is off is also dashed and says "Off", what is chosen also has
  `aria-pressed` or `aria-current`.
- A new palette sets the eight colors of the surfaces and the signal. A light one also joins the list
  of light ones, which makes the rest darker. One whose signal is close to red also joins the list that makes
  `--active` green.
- The three striped palettes also have artwork, each a file of its own such as `stripes.svg`. They come
  first in the list. A phone where nothing was chosen has Ember.
  The artwork is only a frame or a strip. Words are never on top of it, and always have a plain ground.

## Layout

- One column on a phone, and nothing scrolls sideways but the row of blocks.
- It has to work at 320, 393, 820 and 1180 wide, and on a phone on its side. Go by the room there
  is, never by the device: an iPad app can be as narrow as a phone.

| From this width | What changes |
| --- | --- |
| 560 | Four presets in a row |
| 660 | Two columns of controls |
| 660, and 600 high | Dialogs float instead of filling the screen |
| 980, and 600 high | The preset stays on the left, the blocks are on the right |
| up to 480 high | Nothing sticks to the top |

- Keep clear of the notch and the bar at the bottom, with `env(safe-area-inset-…)`.
- Gaps are 8 px within a group and 20 px between groups. The page has 16 px at its sides.
- Corners are 12 px for buttons and fields, and 16 px for cards.
- Text is 17 px, small text no less than 13 px. Fields are never smaller than 16 px, or an iPhone zooms in.
- Names are as long as people make them. They wrap, and never push anything off the screen.

## Touch

- What can be tapped is at least 44 px high, and 48 px for what is used most.
- A knob moves from where it is, however far from it the finger lands. A touch alone changes nothing.
- A swipe scrolls. To move something, hold it for a moment first. A mouse does not have to wait.
- Whatever can be dragged can also be moved by tapping, for anyone who cannot drag.
- With a mouse, what can be clicked gets lighter under it, and what scrolls sideways has a scroll bar. This is only in
  the part of `app.css` for the mouse, as on a phone it would stay after a tap.
- Nothing moves under a finger: a redraw keeps buttons in place, and the list keeps its position. What
  comes and goes, such as the button to save, floats above the bar.

## Looks

- The Live page has three: cards, pedalboard and stage. The same elements are drawn for each, and `app.css` sets
  them apart with `data-look`. Something new on that page has to work in all three.
- On the board a tap on a pedal shows its knobs, and one on its footswitch switches it.
- On stage there is only what is needed while playing, and nothing there is smaller than 48 px.

## Movement

- It says something: where a page lies, which way the next preset was, what a tap opened. Never for show.
- It is short: `--quick` (0.15 s) for a color or a press, `--smooth` (0.26 s) for a page, a card or a dialog.
- Nobody waits for it. The app can be used while it moves, and a knob follows the finger at once.
- Pages come from the right if they are further down the menu, and otherwise from the left. Presets come from the side
  of their arrow. Dialogs come from below, and questions from where they are.
- Only what waits repeats, such as the dot while the pedal is looked for.
- The drifting stripes of the strobe tuner are a reading, not decoration, so they move even with reduced motion. The
  faster they pass, the more they blur. From three a second on, only a trace of them is left, as they would flicker.
- With reduced motion, or with **Transitions** off under Settings, then Look, there is none, and nothing is missing.
  It all goes in the part of `app.css` for movement, or through `slideIn`, `resize` and `blend` in
  `web/app/base.js`, which see to that.
- The tests run without it, except those about it. After a change here, also run them with `MOVEMENT=1`.

## For everyone

- Every control has a name that makes sense by itself: "Remove Green Push", not "Remove".
- Everything works from a keyboard, and what has the focus shows it. It is never lost with a button that goes away.
- News is read out when it changes, and not again when it does not.
- Pictures that only repeat the name next to them have an empty `alt`.

## Pages and dialogs

- The Live page (`#sound` in the code) comes first. The bar at the bottom is the same on every screen: the flame for the
  start page on the left, the menu on the right, and between them up to four pages that people choose themselves, at
  first Live, Presets, Tuner and Ideas. The menu keeps those, too. On a phone on its side that is less than 800 wide,
  these pages make way on Live for Undo, A/B and Save while those are shown. What is set up once is under Settings.
- The menu is a plain list with square corners, one page to a line, and no wider than its longest name. To add a page,
  put a link into `#menu` in `web/index.html`, and its name into `PAGES` in `web/app/pages.js`, in the same order.
- The address says which page is open, so going back works. Going back closes an open dialog first, and the page stays.
  Open a page with `openPage` or a plain link, never with `location.hash`: Safari on an iPhone then loads the whole app
  again.
- A dialog asks one thing, or shows one thing. The safe button comes first, the one that changes
  something second. It closes if the preset it was about is no longer playing.
- Something that takes long shows how far it is, and does not block the rest of the app.
- An empty page says why it is empty, and what to do about it.
