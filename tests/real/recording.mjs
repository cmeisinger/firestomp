// Writes down what a pedal answers to a list of things, in a form that can be compared with what another one
// answers. It only takes what is named here, and only while one of the two test slots plays, so that nothing of
// the owner's gets into it: no other preset, no setting, no impulse response, no serial number or address.

import { setTimeout as sleep } from "node:timers/promises";

import { Lost } from "./phone.mjs";

/** What a step waits for that should be refused. */
export const REFUSED = () => false;

const FORMAT = 1; // goes up when older recordings can no longer be compared
/**
 * How long to wait for what should happen, before writing down that it did not, and how long without news until nothing
 * more is on its way, in ms. The app reads a pedal again up to 400 ms after a change, and the other tests wait as long
 * as this, too. With `--simulate` everything is there at once.
 */
const REAL = { patience: 15_000, quiet: 700 };
const SIMULATED = { patience: 2_000, quiet: 150 };
const LONGEST = 10_000; // ms to wait for that quiet

/** The parts of the state that belong to the preset that is playing. */
const SOUND = ["tempo", "snapshot", "snapshots", "blocks", "spots", "fork", "assignments", "footswitches"];
/** What the app knows about it besides. */
const ABOUT = ["epoch", "preset", "edited", "comparing", "can_undo", "can_redo"];

const round = (value) => (typeof value === "number" ? Math.round(value * 1e5) / 1e5 : value);

/** The blocks with what each is called here: its model, with a number if there are more, in the order of the signal. */
function named(blocks) {
  const count = new Map();
  const order = blocks.toSorted((a, b) => a.lane - b.lane || a.position - b.position || a.id - b.id);
  return order.map((block) => {
    count.set(block.name, (count.get(block.name) ?? 0) + 1);
    const number = count.get(block.name);
    return { ...block, called: number > 1 ? `${block.name} (${number})` : block.name };
  });
}

const controllerIn = ({ kind, number }) => (number === undefined ? kind : `${kind} ${number}`);

/** Where something is, by the block before it. The numbers of the columns are not the same in every pedal. */
function after(blocks, lane, position) {
  const before = blocks.filter((b) => b.part_of === null && b.lane === lane && b.position < position);
  return before.length ? `after ${before.at(-1).called}` : "at the start";
}

/** Everything about a sound, as a flat list of what it is and how it is. */
function soundIn({ tempo, snapshot, snapshots, blocks: all, spots, fork, assignments, footswitches }) {
  const blocks = named(all);
  const nameOf = (id) => blocks.find((b) => b.id === id)?.called;
  const lane = (number) => blocks.filter((b) => b.lane === number).map((b) => b.called);
  const found = {
    "tempo": round(tempo),
    "snapshot that plays": snapshot + 1,
    "first path": lane(0),
    "second path": lane(1),
    "where the paths part": fork ? after(blocks, 0, fork.split) : "nowhere",
    "where they meet": fork ? after(blocks, 0, fork.join) : "nowhere",
    "columns of the second path": fork ? [fork.split, fork.join] : null,
    "footswitches in use": footswitches.map((f) => f.number),
    "blocks with the number of another": blocks.filter((b) => nameOf(b.id) !== b.called).map((b) => b.called),
  };
  if (spots) {
    found["free places"] = spots.map((s) => `path ${s.lane + 1}, ${after(blocks, s.lane, s.position)}`);
    found["columns of the free places"] = spots.map((s) => s.position);
    found["numbers of the free places"] = spots.map((s) => s.id);
  }
  snapshots.forEach((name, i) => { found[`name of snapshot ${i + 1}`] = name; });
  for (const { called: name, id, position, enabled, part_of: amp, category, params } of blocks) {
    found[`${name}: number`] = id;
    found[`${name}: column`] = position;
    found[`${name}: on`] = enabled;
    found[`${name}: part of`] = amp === null ? null : nameOf(amp);
    found[`${name}: kind`] = category;
    for (const { id: number, name: control, value, text, min, max, step, unit, options } of params) {
      found[`${name}, ${control}: value`] = round(value);
      found[`${name}, ${control}: in words`] = text;
      found[`${name}, ${control}: limits`] = [number, round(min), round(max), round(step), unit, ...options];
    }
  }
  for (const { block, param, controller, travel } of assignments) {
    const params = blocks.find((b) => b.id === block)?.params ?? [];
    const control = param === null ? "" : `, ${params.find((p) => p.id === param)?.name}`;
    const what = `${nameOf(block)}${control}: moved by ${controllerIn(controller)}`;
    found[what] = travel ? [round(travel.min), round(travel.max), travel.min_text, travel.max_text] : true;
  }
  for (const { number, name, momentary, color } of footswitches) {
    found[`footswitch ${number}`] = [name, momentary ? "momentary" : "latching", color];
  }
  return found;
}

/** A list within lists as a flat one. */
function flat(value, path = "", found = {}) {
  const isList = Array.isArray(value) && value.every((v) => v === null || typeof v !== "object");
  if (isList) found[path] = value.map(round);
  else if (value === null || typeof value !== "object") found[path] = round(value);
  else for (const [key, inside] of Object.entries(value)) flat(inside, path ? `${path}.${key}` : key, found);
  return found;
}

/** Only what is different from `before`. What is gone is `null`. */
function changesIn(before, now) {
  const changed = {};
  for (const [key, value] of Object.entries(now)) {
    if (JSON.stringify(before[key]) !== JSON.stringify(value)) changed[key] = value;
  }
  for (const key of Object.keys(before)) if (!(key in now)) changed[key] = null;
  return changed;
}

export class Recording {
  /** `at` has the two slots that may be written. Nothing is taken while another one plays. */
  constructor(phone, at) {
    const { device, firmware, simulated } = phone.state;
    this.phone = phone;
    this.at = at;
    this.pedal = { device, firmware, simulated };
    this.waits = simulated ? SIMULATED : REAL;
    this.parts = {};
    this.part = null;
  }

  /** Time for anything that is still on its way. */
  settle = () => sleep(this.waits.quiet);

  /** Begin with another part of the list. Each stands on its own, so that one mistake does not spoil the rest. */
  begin(name) {
    this.part = { steps: [] };
    this.parts[name] = this.part;
    this.before = {};
  }

  /** Say why a part cannot be done with this pedal. */
  leave(name, why) {
    this.parts[name] = { left: why, steps: [] };
  }

  /** What a slot is called here. */
  slotName(index) {
    if (index === this.at.work) return "the test slot";
    if (index === this.at.other) return "the other test slot";
    throw new Lost("Another preset is playing, which the tests did not load. Nothing of it was written down.");
  }

  /** Words from the server, without the numbers of the owner's slots. */
  words(text) {
    let found = text;
    for (const index of [this.at.work, this.at.other]) {
      found = found.replaceAll(this.phone.presets[index].label, `(${this.slotName(index)})`);
    }
    return found;
  }

  /** How everything is now. */
  now() {
    const { state, presets } = this.phone;
    const found = { "slot that plays": this.slotName(state.preset), ...soundIn(state) };
    for (const key of ["edited", "comparing", "can_undo", "can_redo"]) found[key] = state[key];
    for (const index of [this.at.work, this.at.other]) {
      const { name, unused } = presets[index];
      found[`name of ${this.slotName(index)}`] = name;
      found[`${this.slotName(index)} is unused`] = unused;
    }
    return found;
  }

  /**
   * Do something, wait until `isDone` and then until it is quiet, and write down what the pedal said. If it never
   * comes to that, that is an answer, too. `REFUSED` is for what should not happen at all.
   */
  async step(what, act, isDone) {
    const { phone } = this;
    const news = [];
    let said = null;
    let last = 0;
    let isSeen = false;
    const start = performance.now();
    phone.onNews = (message, before) => {
      if (message.type === "error") said ??= this.words(message.message);
      if (message.type !== "state") return;
      const changed = [...ABOUT, ...SOUND].filter((key) => (
        JSON.stringify(message[key]) !== JSON.stringify(before[key])
      ));
      if (!changed.length) return;
      last = performance.now();
      news.push(changed.join(", "));
    };
    try {
      act();
      while (said === null && performance.now() - start < this.waits.patience) {
        this.look();
        if (isDone ? isDone(phone.state) : news.length) {
          isSeen = true;
          break;
        }
        await phone.news();
      }
      const took = Math.round(performance.now() - start);
      const end = performance.now() + LONGEST;
      do {
        await sleep(20);
        this.look();
      } while (performance.now() - Math.max(last, start + took) < this.waits.quiet && performance.now() < end);
      const isMissing = !isSeen && said === null && isDone !== REFUSED;
      this.write({ what, took, news, ...said !== null && { said }, ...isMissing && { missing: true } });
    } finally {
      phone.onNews = () => {};
    }
  }

  /** Stop if the pedal is gone. */
  look() {
    if (this.phone.isClosed) throw new Lost("The server is gone");
    if (this.phone.state.problem) throw new Lost(this.phone.state.problem);
  }

  /** Ask for something that is not in the state, and write down the answer. `read` picks what to keep of it. */
  async ask(what, path, read, options) {
    const start = performance.now();
    let answer;
    try {
      answer = flat(read(await this.phone.fetch(path, options)));
    } catch (error) {
      if (error instanceof Lost) throw error;
      answer = { refused: this.words(error.message.replace(/^\S+: /, "")) };
    }
    this.write({ what, took: Math.round(performance.now() - start), answer });
  }

  write(step) {
    const now = this.now();
    this.part.steps.push({ ...step, changed: changesIn(this.before, now) });
    this.before = now;
  }

  toString() {
    const { pedal, parts } = this;
    return `${JSON.stringify({ format: FORMAT, pedal, parts }, null, 1)}\n`;
  }
}

/** The stored version of a sound, to write down. */
export const storedSound = (saved) => soundIn(saved);

/** Read a recording, and give each step everything as it was after it, not only what changed. */
export function read(text) {
  const recording = JSON.parse(text);
  if (recording.format !== FORMAT) {
    throw new Error("This recording is from another version of the tests. Make a new one.");
  }
  for (const { steps } of Object.values(recording.parts)) {
    let now = {};
    for (const step of steps) {
      now = { ...now, ...step.changed };
      // What is gone is as if it had never been there.
      for (const [key, value] of Object.entries(step.changed)) if (value === null) delete now[key];
      step.now = now;
    }
  }
  return recording;
}
