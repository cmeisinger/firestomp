// Talks to a running server as a phone does, and waits for what it says.

import { setTimeout as sleep } from "node:timers/promises";
import { inflateSync } from "node:zlib";

/** The pedal or the server is gone. Nothing more is written after this. */
export class Lost extends Error {}

/** How long the pedal may take over one thing. */
const PATIENCE = 20_000;

export class Phone {
  constructor(address) {
    this.address = address.replace(/\/+$/, "");
    this.state = null;
    this.presets = [];
    this.errors = [];
    this.isClosed = false;
    this.times = new Map(); // how long each kind of thing took, in ms
    this.wake = () => {}; // has whoever waits for news look at once
    this.onNews = () => {}; // hears every message, and the state before it
    this.marked = new Set(); // the slots with a star or a note
  }

  /** Connect, and read what every phone is told at first. */
  async join() {
    this.socket = new WebSocket(`${this.address.replace(/^http/, "ws")}/live`);
    this.socket.onmessage = ({ data }) => this.receive(JSON.parse(data));
    this.socket.onclose = this.socket.onerror = () => { this.isClosed = true; };
    await this.until("the server answers", () => this.state && this.presets.length);
    return this;
  }

  receive(message) {
    const before = this.state;
    if (message.type === "state") this.state = message;
    if (message.type === "presets") this.presets = message.presets;
    if (message.type === "error") this.errors.push(message.message);
    // Emptying a slot takes its note away, and no backup brings that back.
    if (message.type === "favorites") for (const index of message.presets) this.marked.add(index);
    if (message.type === "notes") for (const index of Object.keys(message.notes)) this.marked.add(Number(index));
    this.onNews(message, before);
    this.wake();
  }

  /** Wait for the next news, or a moment, as a lost connection is none. */
  news() {
    return Promise.race([new Promise((done) => { this.wake = done; }), sleep(20)]);
  }

  /** Remember that this kind of thing took so long, in ms. */
  note(kind, took) {
    this.times.set(kind, [...this.times.get(kind) ?? [], took]);
  }

  leave() {
    this.socket.onclose = null;
    this.socket.close();
  }

  /** Wait until `check` gives something, and give that. */
  async until(what, check, patience = PATIENCE) {
    const end = Date.now() + patience;
    for (;;) {
      if (this.isClosed) throw new Lost(`The server is gone, while waiting until ${what}`);
      if (this.state?.problem) throw new Lost(`${this.state.problem} That was while waiting until ${what}`);
      const found = check(this.state);
      if (found) return found;
      if (this.errors.length) throw new Error(`Refused: ${this.errors.shift()} It was to be so that ${what}`);
      if (Date.now() > end) throw new Error(`It did not happen in ${patience / 1000} s that ${what}`);
      await this.news();
    }
  }

  send(command) {
    this.errors.length = 0;
    this.socket.send(JSON.stringify(command));
  }

  /** Send an edit of the preset that is playing. */
  edit(type, more = {}) {
    this.send({ type, epoch: this.state.epoch, ...more });
  }

  /** Do something, wait until it is seen, and note how long that took under `kind`. */
  async time(kind, act, what, check) {
    const start = performance.now();
    act();
    await this.until(what, check);
    this.note(kind, performance.now() - start);
  }

  /** Something that has to be refused, and with these words. */
  async refused(act, words) {
    act();
    const end = Date.now() + PATIENCE;
    while (!this.errors.length) {
      if (this.isClosed || Date.now() > end) throw new Error(`Not refused: ${words}`);
      await this.news();
    }
    const said = this.errors.shift();
    if (!words.test(said)) throw new Error(`Refused with other words: ${said}`);
    await this.settle(); // the refusal comes before the state that goes with it
  }

  /** Load a preset, and lose what is not saved of the one before. */
  async load(index, kind = "Load a preset") {
    const { epoch } = this.state;
    await this.time(
      kind,
      () => this.send({ type: "select_preset", index, discard: true }),
      `slot ${index} plays`,
      (s) => s.preset === index && s.epoch !== epoch,
    );
    await this.settle();
  }

  /** Time for anything that is still on its way: the pedal tells of some changes a moment later. */
  settle = () => sleep(700);

  async save() {
    await this.time("Save", () => this.edit("save"), "it is saved", (s) => !s.edited);
    await this.settle();
  }

  /** Start a job that writes slots, and wait until it is over. */
  async job(kind, command) {
    const { version } = this.state.backups;
    const isOver = ({ backups }) => backups.version !== version && backups.running === null
      && backups.restoring === null;
    const start = performance.now();
    this.send(command);
    await this.until(`${command.type} is done`, isOver, 180_000);
    this.note(kind, performance.now() - start);
    const { problem } = this.state.backups;
    if (problem) throw new Error(problem);
    await this.settle();
  }

  async fetch(path, options) {
    const headers = { "X-Firewalker": "1" };
    const signal = AbortSignal.timeout(180_000);
    const response = await fetch(`${this.address}${path}`, { signal, headers, ...options });
    const text = await response.text();
    if (!response.ok) throw new Error(`${path}: ${response.status} ${text}`);
    return JSON.parse(text); // spaces before it are fine
  }

  /** Every slot as it is stored: the name, the pedal's own bytes, and how many blocks it has. */
  async slots() {
    const file = await this.fetch("/setlist");
    const { presets } = JSON.parse(inflateSync(Buffer.from(file.encoded_data, "base64")));
    return presets.map((preset, index) => ({
      index,
      label: this.presets[index].label,
      name: this.presets[index].name,
      bytes: preset.firewalker ?? null,
      blocks: blocksIn(preset.tone),
    }));
  }
}

/** How many blocks a preset in a file has. */
function blocksIn(tone = {}) {
  const paths = Object.entries(tone).filter(([key]) => /^dsp\d$/.test(key));
  return paths.flatMap(([, path]) => Object.keys(path)).filter((key) => /^block\d+$/.test(key)).length;
}

/** What is different between two readings of all slots, in words. */
export function differences(before, after) {
  const isSame = (a, b) => a.name === b.name && a.bytes === b.bytes;
  return before.filter((slot, i) => !isSame(slot, after[i])).map(({ label, name, index }) => (
    `${label} had "${name}" and has "${after[index].name}"${after[index].name === name ? ", but sounds different" : ""}`
  ));
}

/** What a preset sounds like, as the app shows it. Two that are the same give the same text. */
export function soundOf({ blocks, tempo, snapshots, fork, assignments, footswitches }) {
  const round = (value) => (typeof value === "number" ? Math.round(value * 1e4) / 1e4 : value);
  const shown = blocks.map(({ id, lane, position, name, enabled, params }) => (
    { id, lane, position, name, enabled, params: params.map((p) => [p.id, p.value]) }
  ));
  return JSON.stringify({ shown, tempo, snapshots, fork, assignments, footswitches }, (_, value) => round(value));
}
