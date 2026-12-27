// What only a real phone in somebody's hand can show: touch, the keyboard, the lock and the Wi-Fi. Each check
// says what to do. Where the pedal shows whether it worked, that is what counts, and else the person is asked.

import assert from "node:assert/strict";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";

import { Lost } from "./phone.mjs";

/** The person had a reason not to do this one. It is no mistake, but it was not tested either. */
export class Skipped extends Error {}

/** How long somebody may take over one thing. */
const PATIENCE = 5 * 60_000;
const ANSWERS = "y = yes, n = no, s = skip";

/** Whoever holds the phone, and answers at the computer. */
export class Person {
  constructor(phone, input = process.stdin) {
    this.phone = phone;
    this.answers = [];
    this.slot = null; // the only one that may play meanwhile, once that is known
    this.isGone = false;
    const lines = createInterface({ input });
    lines.on("line", (line) => this.answers.push(line.trim()));
    lines.on("close", () => { this.isGone = true; });
    // It would keep Ctrl+C to itself, and then nothing would be put back.
    lines.on("SIGINT", () => process.emit("SIGINT"));
    process.on("SIGINT", () => { this.isGone = true; });
  }

  /** The next answer, `undefined` if there is none yet. */
  answer() {
    if (this.phone.isClosed) throw new Lost("The server is gone");
    if (this.phone.state.problem) throw new Lost(this.phone.state.problem);
    // One wrong tap on an arrow is enough, and what comes next would be done to somebody's own sound.
    if (this.slot !== null && this.phone.state.preset !== this.slot) {
      throw new Error("Another preset is playing. Change nothing on the phone until the next step.");
    }
    if (this.answers.length) return this.answers.shift();
    if (this.isGone) throw new Skipped("nobody is there to answer");
    return undefined;
  }

  /** Have something done on the phone, and wait until the pedal shows it. */
  async does(what, check) {
    console.log(`\n      DO    ${what}\n            (it goes on by itself; n = it does not work, s = skip)`);
    const end = Date.now() + PATIENCE;
    this.answers.length = 0; // what was typed before was not about this
    for (;;) {
      const answer = this.answer();
      if (check(this.phone.state)) break;
      if (/^s/i.test(answer)) throw new Skipped("skipped");
      if (/^n/i.test(answer)) throw new Error(`It does not work: ${what} ${answer.slice(1).trim()}`);
      if (Date.now() > end) throw new Error(`The pedal has not shown it in ${PATIENCE / 60_000} minutes: ${what}`);
      await sleep(50);
    }
    console.log("            Seen on the pedal.");
  }

  /** Ask what only somebody's eyes and ears can tell. After a no, more can be said on the same line. */
  async sees(question) {
    console.log(`\n      LOOK  ${question}\n            (${ANSWERS}; after n, say what you saw)`);
    this.answers.length = 0;
    for (;;) {
      const answer = this.answer();
      if (/^y/i.test(answer)) return;
      if (/^s/i.test(answer)) throw new Skipped("skipped");
      if (/^n/i.test(answer)) throw new Error(`No: ${question} ${answer.slice(1).trim()}`);
      if (answer !== undefined) console.log(`            ${ANSWERS}`);
      await sleep(50);
    }
  }
}

const whole = ({ blocks }) => blocks.filter((b) => b.part_of === null).toSorted((a, b) => a.position - b.position);
const called = (state, name) => state.blocks.find((b) => b.name === name);

/** Two effects in the empty slot, to have something to touch. They are not saved. */
async function prepare({ phone, models }) {
  for (const name of ["Scream 808", "70s Chorus"]) {
    const { model, cab } = models.find((m) => m.name === name).choices[0];
    phone.edit("add_block", { spot: phone.state.spots.at(-1).id, model, cab });
    await phone.until(`${name} is there`, (state) => called(state, name));
    await phone.settle();
  }
}

export const HAND_CHECKS = {
  "the app opens and shows what plays": async (on) => {
    await prepare(on);
    await on.person.sees(`Open ${on.phone.address} on the phone and tap Continue.`
      + " If you changed them, choose Cards and the real names in Settings, Look for these tests. Go to Live."
      + " Does it show two blocks, an Ibanez Tube Screamer and a BOSS chorus, with pictures?");
  },
  "a tap in the row switches a block": async (on) => {
    await prepare(on);
    await on.person.does("In the row of pictures, tap the Tube Screamer.", (s) => !called(s, "Scream 808").enabled);
    await on.person.does("Tap it again.", (s) => called(s, "Scream 808").enabled);
  },
  "a knob follows a finger": async (on) => {
    await prepare(on);
    const { max } = called(on.phone.state, "Scream 808").params[0];
    await on.person.does(
      "Open the Tube Screamer's card below the row, and drag its first knob all the way to the right.",
      (s) => called(s, "Scream 808").params[0].value === max,
    );
    await on.person.sees("Did it follow your finger evenly, without jumping, and without the page moving?");
    await on.person.sees("Drag slowly up and down over the knobs. Does the page scroll, and do the knobs stay?");
  },
  "a block is dragged to another place": async (on) => {
    await prepare(on);
    await on.person.does(
      "In the row, press and hold the Tube Screamer until it lifts. Drag it behind the chorus and let go.",
      (s) => whole(s)[0]?.name === "70s Chorus" && whole(s).length === 2,
    );
    await on.person.sees("Was it easy, with no menu, no selected text and no picture opening instead?");
  },
  "something is found with the phone's keyboard": async (on) => {
    await prepare(on);
    await on.person.does("Tap the first + in the row, search for klon, and add it.", (s) => called(s, "Minotaur"));
    await on.person.sees("Could you see what you typed and what was found while the keyboard was open?");
    await on.person.does("Tap Undo, the arrow at the bottom left.", (s) => !called(s, "Minotaur"));
  },
  "an apostrophe is typed in a name": async (on) => {
    const { phone, at, person } = on;
    await prepare(on);
    await phone.save(); // only what is stored can have a name
    // An iPhone types a curly one, which the pedal cannot show.
    await person.does("Tap Rename, further down, and call it: Dad's test", () => (
      phone.presets[at.work].name === "Dad's test"
    ));
  },
  "unsaved changes are not lost by a wrong tap": async (on) => {
    await prepare(on);
    const { preset } = on.phone.state;
    await on.person.sees("Tap the arrow to the next preset. Are you asked whether to save your changes first?");
    await on.person.sees("Tap Stay here. Are both blocks still there?");
    assert.equal(on.phone.state.preset, preset, "another preset was loaded");
    assert.equal(whole(on.phone.state).length, 2, "the blocks are gone");
  },
  "every page opens and stays open": async (on) => {
    // Safari loaded the whole app again a moment after a tap once.
    await on.person.sees("Tap Presets, Gear, Settings and Live, one after the other, and wait 3 seconds on each."
      + " Does each stay open, without going back to the page with the flame?");
    await on.person.sees("Go to Gear and scroll fast to the end. Do the pictures come, and is it smooth?");
    await on.person.sees("Is everything clear of the camera, the round corners and the bar at the bottom?");
  },
  "it fits when the phone is turned": async (on) => {
    await prepare(on);
    await on.person.sees("Turn the phone on its side and back. Can everything be read and reached both times?");
  },
  "it comes back after the phone was locked": async (on) => {
    await prepare(on);
    await on.person.sees("Go to Live. Lock the phone, wait 30 seconds, and unlock it."
      + " Is it on the same page and ready within about 2 seconds?");
    await on.person.does("Tap the Tube Screamer in the row.", (s) => !called(s, "Scream 808").enabled);
  },
  "the screen stays on while playing": async (on) => {
    // Browsers only allow it there.
    if (!on.phone.address.startsWith("https:")) throw new Skipped("only an https address can keep the screen on");
    await prepare(on);
    await on.person.sees("Go to Live, and put the phone down. Do not touch it for a minute longer than it takes"
      + " to go dark by itself (Settings, Display, Auto-Lock). Is the screen still on?");
    await on.person.sees("Now open Settings and wait as long again. Does the screen go dark there? (s = skip)");
  },
  "it says when the Wi-Fi is gone, and comes back": async (on) => {
    await prepare(on);
    // In one go, as the app only goes back to the same page within a minute.
    await on.person.sees("Do all of this before you answer. Go to Live and turn on airplane mode, with Wi-Fi off."
      + " Within about 3 seconds the app should say that it waits for the server. After 20 seconds, turn airplane"
      + " mode off again. Did it say so, and is it back on Live by itself?");
    await on.person.does("Tap the Tube Screamer in the row.", (s) => !called(s, "Scream 808").enabled);
  },
  "the phone follows the pedal": async (on) => {
    await prepare(on);
    const { snapshot } = on.phone.state;
    const knobs = JSON.stringify(called(on.phone.state, "Scream 808").params.map((p) => p.value));
    await on.person.does(
      "On the pedal itself, turn a knob of the Tube Screamer, under its screen.",
      (s) => JSON.stringify(called(s, "Scream 808").params.map((p) => p.value)) !== knobs || s.snapshot !== snapshot,
    );
    await on.person.sees("Open its card on the phone. Does it show the same value as the pedal?");
  },
  "you hear what the phone does": async (on) => {
    await prepare(on);
    await on.person.sees("Turn the amplifier down first. Play, and switch the Tube Screamer on and off on the"
      + " phone. Does the sound follow at once, without a gap or a click that bothers you?");
  },
  "it works from the Home Screen": async (on) => {
    await on.person.sees("Add the app to the Home Screen (Share, Add to Home Screen) and open it from there."
      + " Does it fill the screen, without the browser's bars, and connect? (s if you do not want it there)");
  },
};
