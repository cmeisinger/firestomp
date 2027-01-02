// What is tried on the real pedal. Every check begins with the work slot loaded as it is stored, and
// writes only to the two slots in `at`. What belongs to `also` changes more, and has to be asked for.

import assert from "node:assert/strict";
import { setTimeout as sleep } from "node:timers/promises";

import { ALIKE_CHECKS } from "./alike.mjs";
import { HAND_CHECKS } from "./hand.mjs";
import { OFFLINE_CHECKS } from "./offline.mjs";
import { soundOf } from "./phone.mjs";

const NAME = "Firewalker test";

/** The pedal keeps its own rounding. */
const isNear = (a, b, { min, max }) => Math.abs(a - b) <= (max - min) / 200;

const whole = (state) => state.blocks.filter((b) => b.part_of === null);
const blockOf = (phone, id) => phone.state.blocks.find((b) => b.id === id);

/** Put a model at the end of the row, and give the block it became. */
async function add({ phone, models }, name, choice = 0) {
  const model = models.find((m) => m.name === name);
  assert.ok(model, `there is no ${name}`);
  return addChoice(phone, model.choices[choice], name);
}

async function addChoice(phone, { model, cab }, name) {
  const before = new Set(phone.state.blocks.map((b) => b.id));
  const spot = phone.state.spots.at(-1).id;
  const isNew = (b) => b.part_of === null && !before.has(b.id);
  await phone.time(
    "Add a block",
    () => phone.edit("add_block", { spot, model, cab }),
    `${name} is there`,
    (s) => s.blocks.some(isNew),
  );
  return phone.state.blocks.find(isNew).id;
}

const remove = (phone, block) => phone.time(
  "Remove a block",
  () => phone.edit("remove_block", { block }),
  "the block is gone",
  () => !blockOf(phone, block),
);

const turn = (phone, block, param, value) => phone.time(
  "Turn a knob",
  () => phone.edit("set_param", { block, param: param.id, value }),
  `${param.name} is ${value}`,
  () => isNear(blockOf(phone, block).params.find((p) => p.id === param.id).value, value, param),
);

/** Save, load it again, and see whether the pedal has kept it. */
async function isKept({ phone, at }) {
  const before = soundOf(phone.state);
  await phone.save();
  await phone.load(at.work);
  assert.equal(soundOf(phone.state), before, "the same after saving and loading");
}

/** A sound with something of most kinds in it, saved in the work slot. */
export async function build(on) {
  const { phone } = on;
  const ids = [];
  for (const name of ["Scream 808", "WhoWatt 100", "70s Chorus", "Transistor Tape"]) ids.push(await add(on, name));
  await phone.save(); // only what is stored can have a name
  phone.edit("rename", { name: NAME });
  await phone.until("it has its name", () => phone.presets[on.at.work].name === NAME);
  await isKept(on);
  return ids;
}

const TIMES = 15; // how often to measure one thing, for a middle that means something
const TAPS = 5; // in a row. An odd number, so that each row ends the other way
const TAP = 150; // ms between two quick taps of a finger. Never less: this must not look for the pedal's limit

/** Tap quickly without waiting for answers, then see whether the last one won, and when it last changed. */
async function tapQuickly(phone, kind, values, tap, now) {
  let sent = 0;
  let changed = 0;
  let last = now();
  const look = () => {
    if (now() === last) return;
    last = now();
    changed = performance.now();
  };
  const wait = async (time) => {
    const end = performance.now() + time;
    while (performance.now() < end) {
      await phone.news();
      if (phone.errors.length) throw new Error(`A quick tap was refused: ${phone.errors.shift()}`);
      look();
    }
  };
  for (const value of values) {
    tap(value);
    sent = performance.now();
    await wait(TAP);
  }
  const wanted = values.at(-1);
  await phone.until(`the last of ${values.length} quick taps wins`, () => {
    look();
    return last === wanted;
  });
  await wait(1000); // one from before could still arrive
  assert.equal(last, wanted, "the last tap wins, and nothing comes after it");
  phone.note(kind, Math.max(0, changed - sent));
}

export const GROUPS = {
  look: {
    about: "Reads every preset, setting, IR and picture list. Changes nothing.",
    checks: {
      "every slot can be read, and twice the same": async ({ phone, slots }) => {
        assert.equal(slots.length, 128);
        const again = await phone.slots();
        assert.deepEqual(again, slots);
      },
      "every slot can be exported by itself, just as in the setlist": async ({ phone, slots }) => {
        for (const slot of slots.filter((s) => s.bytes)) {
          const file = await phone.fetch(`/presets/${slot.index}`);
          assert.equal(file.data.firewalker, slot.bytes, slot.label);
        }
      },
      "the backup made at the start has every slot": async ({ phone, backup, slots }) => {
        const kept = await phone.fetch(`/backups/${encodeURIComponent(backup)}`);
        assert.deepEqual(kept.map((k) => k.name), slots.map((s) => s.name));
      },
      "the settings that the app shows are ones it knows": async ({ phone }) => {
        phone.send({ type: "read_settings" });
        await phone.settle();
        const shown = await phone.fetch("/settings");
        const wrong = shown.filter(({ id, choices }) => phone.state.settings[id] >= choices.length);
        assert.deepEqual(wrong, []);
      },
      "every slot has a list of earlier versions": async ({ phone, at }) => {
        for (const index of [at.work, 0, 127]) assert.ok(Array.isArray(await phone.fetch(`/versions/${index}`)));
      },
    },
  },
  blocks: {
    about: "Adds, turns, switches, swaps, moves and removes blocks. Saves in the work slot.",
    checks: {
      "a block of each kind is added and removed": async (on) => {
        for (const name of ["Scream 808", "70s Chorus", "Transistor Tape", "WhoWatt 100"]) {
          await remove(on.phone, await add(on, name));
        }
        assert.deepEqual(on.phone.state.blocks, []);
      },
      "an amp brings its cab, and takes it along": async (on) => {
        const amp = await add(on, "WhoWatt 100");
        assert.equal(on.phone.state.blocks.filter((b) => b.part_of === amp).length, 1);
        await remove(on.phone, amp);
        assert.deepEqual(on.phone.state.blocks, []);
      },
      "every knob goes to both ends": async (on) => {
        const { phone } = on;
        for (const name of ["Scream 808", "WhoWatt 100", "Transistor Tape"]) {
          const id = await add(on, name);
          for (const param of blockOf(phone, id).params) {
            for (const value of [param.max, param.min]) await turn(phone, id, param, value);
          }
          await remove(phone, id);
        }
      },
      "a value outside a knob's range is refused": async (on) => {
        const id = await add(on, "Scream 808");
        const [param] = blockOf(on.phone, id).params;
        await on.phone.refused(
          () => on.phone.edit("set_param", { block: id, param: param.id, value: param.max + 1 }),
          /must be between/,
        );
      },
      "blocks are switched, moved and swapped, and kept": async (on) => {
        const { phone, models } = on;
        const [drive, , chorus, delay] = await build(on);
        await phone.time(
          "Switch a block",
          () => phone.edit("set_enabled", { block: drive, enabled: false }),
          "it is off",
          () => !blockOf(phone, drive).enabled,
        );
        const order = () => whole(phone.state).toSorted((a, b) => a.position - b.position).map((b) => b.name);
        const [first] = order();
        phone.edit("move_block", { block: drive, to: chorus });
        await phone.until("it has moved", () => order()[0] !== first);
        assert.equal(blockOf(phone, drive)?.enabled ?? whole(phone.state).find((b) => b.name === first).enabled, false);
        const other = models.find((m) => m.name === "Simple Delay");
        const last = whole(phone.state).find((b) => b.name === blockOf(phone, delay).name).id;
        phone.edit("change_block", { block: last, model: other.choices[0].model, cab: null });
        await phone.until("it is another delay", (s) => s.blocks.some((b) => b.name === "Simple Delay"));
        await phone.settle();
        await isKept(on);
      },
      "no more than eight blocks fit": async (on) => {
        for (let i = 0; i < 8; i += 1) await add(on, "Scream 808");
        assert.deepEqual(on.phone.state.spots, []);
      },
      "blocks are divided over two paths, and put on one again": async (on) => {
        const { phone } = on;
        const [, , chorus] = await build(on);
        phone.edit("set_paths", { paths: { second: [chorus], split: 1, join: 2 } });
        await phone.until("there are two paths", (s) => s.fork && s.blocks.some((b) => b.lane === 1));
        await phone.settle();
        await isKept(on);
        phone.edit("set_paths", { paths: { second: [], split: 0, join: 0 } });
        await phone.until("there is one path", (s) => !s.fork && s.blocks.every((b) => b.lane === 0));
        await phone.settle();
        await isKept(on);
      },
    },
  },
  playing: {
    about: "Tempo, snapshots, and what footswitches, pedals and MIDI do. Saves in the work slot.",
    checks: {
      "the tempo is set and kept": async (on) => {
        await build(on);
        for (const bpm of [40, 240, 97]) {
          on.phone.edit("set_tempo", { bpm });
          await on.phone.until(`it is ${bpm}`, (s) => Math.abs(s.tempo - bpm) < 0.1);
        }
        await isKept(on);
      },
      "each snapshot has its own blocks on, and is renamed and copied": async (on) => {
        const { phone } = on;
        const [drive] = await build(on);
        const select = (index) => phone.time(
          "Change snapshot",
          () => phone.edit("select_snapshot", { index }),
          `snapshot ${index + 1} plays`,
          (s) => s.snapshot === index,
        );
        await select(1);
        await phone.settle();
        phone.edit("set_enabled", { block: drive, enabled: false });
        await phone.until("it is off", () => !blockOf(phone, drive).enabled);
        await select(0);
        await phone.until("it is on in the first", () => blockOf(phone, drive).enabled);
        phone.edit("rename_snapshot", { index: 2, name: "Third" });
        await phone.until("it has its name", (s) => s.snapshots[2] === "Third");
        await phone.settle();
        phone.edit("copy_snapshot", { from: 1, to: 2 });
        await phone.settle();
        await select(2);
        await phone.until("it is off in the copy, too", () => !blockOf(phone, drive).enabled);
        await select(0);
        await phone.settle();
        await isKept(on);
      },
      "footswitches, pedals, MIDI and snapshots are assigned and taken back": async (on) => {
        const { phone } = on;
        const [drive, amp] = await build(on);
        const has = (block, kind) => (
          phone.state.assignments.some((a) => a.block === block && a.controller.kind === kind)
        );
        phone.edit("assign_switch", { block: drive, number: 4 });
        await phone.until("a footswitch has it", () => has(drive, "footswitch"));
        await phone.settle();
        phone.edit("set_footswitch", { footswitch: { number: 4, name: "Test", momentary: true, color: 2 } });
        await phone.until("it has a name", (s) => s.footswitches.some((f) => f.number === 4 && f.name === "Test"));
        await phone.settle();
        const [first, second, third] = blockOf(phone, amp).params;
        for (const [param, controller] of [
          [first, { kind: "pedal", number: 1 }],
          [second, { kind: "midi", number: 20 }],
          [third, { kind: "snapshots" }],
        ]) {
          phone.edit("assign_control", { block: amp, param: param.id, controller });
          await phone.until(`${controller.kind} moves it`, () => has(amp, controller.kind));
          await phone.settle();
        }
        const middle = (first.min + first.max) / 2;
        phone.edit("set_travel", { block: amp, param: first.id, end: "max", value: middle });
        await phone.until("it goes half the way", (s) => (
          s.assignments.some((a) => a.param === first.id && a.travel && isNear(a.travel.max, middle, first))
        ));
        await phone.settle();
        await isKept(on);
        for (const param of [first, second, third]) {
          phone.edit("assign_control", { block: amp, param: param.id, controller: null });
          await phone.until("nothing moves it", (s) => (
            !s.assignments.some((a) => a.block === amp && a.param === param.id)
          ));
          await phone.settle();
        }
        phone.edit("assign_switch", { block: drive, number: null });
        await phone.until("nothing switches it", (s) => !s.assignments.length);
        await phone.settle();
        await isKept(on);
      },
    },
  },
  changes: {
    about: "Undo, redo, A/B, and what is refused with changes that are not saved. Saves in the work slot.",
    checks: {
      "changes are taken back one by one, and made again": async (on) => {
        const { phone } = on;
        const [drive] = await build(on);
        const sounds = [soundOf(phone.state)];
        for (const param of blockOf(phone, drive).params.slice(0, 2)) {
          await turn(phone, drive, param, param.value > param.min ? param.min : param.max);
          await sleep(1500); // turning without a pause is one change
          sounds.push(soundOf(phone.state));
        }
        for (const [type, wanted] of [["undo", 1], ["undo", 0], ["redo", 1], ["redo", 2]]) {
          const isDone = (s) => soundOf(s) === sounds[wanted];
          await phone.time("Undo or redo", () => phone.edit(type), `${type} is done`, isDone);
          await phone.settle();
        }
        assert.equal(phone.state.can_redo, false);
      },
      "A/B plays the saved version, and then the changes again": async (on) => {
        const { phone } = on;
        const [drive] = await build(on);
        const saved = soundOf(phone.state);
        phone.edit("set_enabled", { block: drive, enabled: false });
        await phone.until("it is off", () => !blockOf(phone, drive).enabled);
        await phone.settle();
        const changed = soundOf(phone.state);
        phone.edit("compare", { saved: true });
        await phone.until("the saved one plays", (s) => s.comparing && soundOf(s) === saved);
        await phone.settle();
        phone.edit("compare", { saved: false });
        await phone.until("the changes are back", (s) => !s.comparing && soundOf(s) === changed);
      },
      "loading another preset with changes is refused without a yes": async (on) => {
        const { phone, at } = on;
        const id = await add(on, "Scream 808");
        await phone.refused(() => phone.send({ type: "select_preset", index: at.other }), /unsaved changes/);
        assert.ok(blockOf(phone, id), "they are still there");
      },
      "an edit meant for an earlier preset is refused": async (on) => {
        const { phone } = on;
        await phone.refused(
          () => phone.send({ type: "set_tempo", epoch: phone.state.epoch - 1, bpm: 60 }),
          /was not applied/,
        );
      },
    },
  },
  slots: {
    about: "Renames, copies, moves, deletes and restores presets, in the two slots only.",
    checks: {
      "a preset is copied to a blank slot, and never over a sound": async (on) => {
        const { phone, at } = on;
        await build(on);
        const copy = { type: "copy_preset", from: at.work, to: at.other, name: NAME };
        await phone.job("Copy to a slot", copy);
        const slots = await phone.slots();
        assert.equal(slots[at.other].bytes, slots[at.work].bytes);
        assert.equal(slots[at.other].name, NAME);
        await phone.refused(() => phone.send(copy), /There is a sound in/);
      },
      "a preset changes places with a blank one, and goes on playing": async (on) => {
        const { phone, at } = on;
        await build(on);
        const sound = soundOf(phone.state);
        const move = { type: "move_preset", from: at.work, to: at.other, swap: true, name: NAME };
        await phone.job("Move to a slot", move);
        assert.equal(phone.state.preset, at.other);
        assert.equal(soundOf(phone.state), sound);
        await phone.job("Move to a slot", { ...move, from: at.other, to: at.work });
        assert.equal(phone.presets[at.work].name, NAME);
      },
      "an earlier version is put back": async (on) => {
        const { phone, at } = on;
        const [drive] = await build(on);
        const first = (await phone.slots())[at.work].bytes;
        const [param] = blockOf(phone, drive).params;
        await turn(phone, drive, param, param.value > param.min ? param.min : param.max);
        await phone.settle();
        await phone.save();
        const [newest] = await phone.fetch(`/versions/${at.work}`);
        const restore = { type: "restore", backup: newest.id, parts: ["presets"], index: at.work };
        await phone.job("Put back a version", restore);
        assert.equal((await phone.slots())[at.work].bytes, first);
      },
      "a preset is exported, deleted and imported, just as it was": async (on) => {
        const { phone, at } = on;
        await build(on);
        const before = (await phone.slots())[at.work].bytes;
        const file = await phone.fetch(`/presets/${at.work}`);
        phone.send({ type: "delete_preset", index: at.work, name: NAME, discard: true });
        await phone.until("it is deleted", () => phone.presets[at.work].name !== NAME);
        await phone.settle();
        const opened = await phone.fetch("/files", { method: "POST", body: JSON.stringify(file) });
        const command = { type: "import", file: opened.id, preset: 0, slot: at.work, discard: true };
        await phone.job("Import a preset", command);
        assert.equal((await phone.slots())[at.work].bytes, before);
      },
      "a file without the pedal's own bytes is put together": async (on) => {
        const { phone, at } = on;
        await build(on);
        const sound = whole(phone.state).map((b) => b.name);
        const file = await phone.fetch(`/presets/${at.work}`);
        delete file.data.firewalker;
        const opened = await phone.fetch("/files", { method: "POST", body: JSON.stringify(file) });
        const command = { type: "import", file: opened.id, preset: 0, slot: at.work, discard: true };
        await phone.job("Import a preset by HX Edit", command);
        await phone.load(at.work);
        assert.deepEqual(whole(phone.state).map((b) => b.name), sound);
      },
      "a slot that got another preset meanwhile is left alone": async ({ phone, at }) => {
        const index = at.work;
        const command = { type: "delete_preset", index, name: "Not this" };
        await phone.refused(() => phone.send(command), /Nothing was deleted/);
      },
    },
  },
  speed: {
    about: "Measures each thing many times, and quick taps. Loads up to 20 other presets, which are heard."
      + " Saves in the work slot.",
    checks: {
      "loading twenty presets one after the other": async ({ phone, slots, at }) => {
        const used = slots.filter((s) => s.blocks).slice(0, 20);
        for (const { index } of used) await phone.load(index, "Load one with a sound");
        await phone.load(at.work);
      },
      "blocks, knobs and snapshots, one at a time": async (on) => {
        const { phone } = on;
        const [drive] = await build(on);
        const [param] = blockOf(phone, drive).params;
        for (let i = 0; i < TIMES; i += 1) {
          const enabled = i % 2 === 1;
          await phone.time(
            "Switch a block",
            () => phone.edit("set_enabled", { block: drive, enabled }),
            `it is ${enabled ? "on" : "off"}`,
            () => blockOf(phone, drive).enabled === enabled,
          );
          await phone.settle();
          await turn(phone, drive, param, i % 2 ? param.min : param.max);
          await phone.settle();
          const index = (i + 1) % 3;
          await phone.time(
            "Change snapshot",
            () => phone.edit("select_snapshot", { index }),
            `snapshot ${index + 1} plays`,
            (s) => s.snapshot === index,
          );
          await phone.settle();
        }
      },
      "moving a block and undoing it, one at a time": async (on) => {
        const { phone } = on;
        await build(on);
        const order = (s) => whole(s).toSorted((a, b) => a.position - b.position);
        const names = (s) => order(s).map((b) => b.name).join();
        const before = names(phone.state);
        for (let i = 0; i < TIMES; i += 1) {
          const [first, , third] = order(phone.state);
          await phone.time(
            "Move a block",
            () => phone.edit("move_block", { block: first.id, to: third.id }),
            "it has moved",
            (s) => names(s) !== before,
          );
          await phone.settle();
          await phone.time("Undo a move", () => phone.edit("undo"), "it is back", (s) => names(s) === before);
          await phone.settle();
        }
      },
      "the last of several quick taps wins": async (on) => {
        const { phone } = on;
        const [drive] = await build(on);
        const isOn = () => blockOf(phone, drive).enabled;
        for (let row = 0; row < 6; row += 1) {
          const taps = Array.from({ length: TAPS }, (_, i) => (row + i) % 2 === 1);
          const tap = (enabled) => phone.edit("set_enabled", { block: drive, enabled });
          await tapQuickly(phone, "After quick taps on a block", taps, tap, isOn);
        }
        for (let row = 0; row < 6; row += 1) {
          const taps = Array.from({ length: TAPS }, (_, i) => (phone.state.snapshot + i + 1) % 3);
          const tap = (index) => phone.edit("select_snapshot", { index });
          await tapQuickly(phone, "After quick snapshots", taps, tap, () => phone.state.snapshot);
        }
        await isKept(on); // what the app shows is what the pedal has
      },
      "a knob turned for ten seconds ends where it was left": async (on) => {
        const { phone } = on;
        const id = await add(on, "Scream 808");
        const [param] = blockOf(phone, id).params;
        const value = (i) => param.min + (param.max - param.min) * (Math.sin(i / 8) + 1) / 2;
        for (let i = 0; i < 250; i += 1) {
          phone.edit("set_param", { block: id, param: param.id, value: value(i) });
          await sleep(40); // as often as the app does
        }
        await turn(phone, id, param, param.max);
        await phone.settle();
        assert.ok(isNear(blockOf(phone, id).params[0].value, param.max, param));
      },
    },
  },
  hand: {
    also: true,
    about: "Asks you to do things on your own phone, and watches the pedal. Takes about 25 minutes of your time.",
    checks: HAND_CHECKS,
  },
  alike: {
    also: true,
    about: "Does a long list of things in the two slots, and writes down what the pedal answers, to compare the"
      + " pretend ones with.",
    checks: ALIKE_CHECKS,
  },
  models: {
    also: true,
    about: "Adds every amp and effect once and removes it again. Saves nothing. Takes a quarter of an hour.",
    checks: {
      "every model can be added": async ({ phone, models }) => {
        const wrong = [];
        for (const { name, category, choices } of models) {
          for (const choice of choices) {
            try {
              const id = await addChoice(phone, choice, name);
              const { params } = blockOf(phone, id);
              const isOut = (p) => p.value < p.min - (p.max - p.min) / 200 || p.value > p.max + (p.max - p.min) / 200;
              for (const p of params.filter(isOut)) wrong.push(`${category} ${name}: ${p.name} is ${p.value}`);
              await remove(phone, id);
            } catch (error) {
              if (error.constructor.name === "Lost") throw error;
              wrong.push(`${category} ${name} (${choice.label}): ${error.message}`);
              await phone.load(phone.state.preset);
            }
          }
        }
        assert.deepEqual(wrong, []);
      },
    },
  },
  settings: {
    also: true,
    about: "Gives each device setting every choice it has, and puts each back. These are not in a preset.",
    checks: {
      "every choice of every setting is taken, and the old one put back": async ({ phone }) => {
        phone.send({ type: "read_settings" });
        await phone.settle();
        const shown = await phone.fetch("/settings");
        const wrong = [];
        for (const { id, name, choices } of shown) {
          const before = phone.state.settings[id];
          if (before === undefined) continue;
          const set = async (value) => {
            phone.send({ type: "set_setting", setting: id, value });
            await phone.until(`${name} is ${choices[value]}`, (s) => s.settings[id] === value);
          };
          try {
            for (let value = 0; value < choices.length; value += 1) if (value !== before) await set(value);
          } catch (error) {
            if (error.constructor.name === "Lost") throw error;
            wrong.push(`${name}: ${error.message}`);
          }
          await set(before);
        }
        assert.deepEqual(wrong, []);
      },
    },
  },
  offline: {
    also: true,
    about: "Sends made-up offline edits, as a phone would. Saves in both slots, and makes some more backups."
      + " If the server takes other blocks, the pedal builds a preset in a third blank slot, where nothing is saved.",
    checks: OFFLINE_CHECKS,
  },
  irs: {
    also: true,
    about: "Adds a short impulse response in a free slot, renames it and deletes it. These are not in a preset.",
    checks: {
      "an impulse response is added, renamed and deleted": async ({ phone }) => {
        phone.send({ type: "read_responses" });
        await phone.settle();
        const before = JSON.stringify(phone.state.responses);
        const used = new Set(phone.state.responses.map((r) => r.slot));
        const slot = [...Array(128).keys()].findLast((i) => !used.has(i));
        assert.notEqual(slot, undefined, "no slot is free");
        const { id } = await phone.fetch("/responses?side=left", { method: "POST", body: shortSound() });
        const files = [{ file: id, slot, name: "Firewalker test" }];
        await phone.job("Add an IR", { type: "install_responses", files });
        const called = (name) => (s) => s.responses.some((r) => r.slot === slot && r.name === name);
        await phone.until("it is listed", called("Firewalker test"));
        phone.send({ type: "rename_response", slot, was: "Firewalker test", name: "Firewalker test 2" });
        await phone.until("it has another name", called("Firewalker test 2"));
        phone.send({ type: "delete_response", slot, name: "Firewalker test 2" });
        await phone.until("it is gone", (s) => JSON.stringify(s.responses) === before);
      },
    },
  },
};

/** A sound file of one click: 48 kHz, 16 bits, one side. */
function shortSound() {
  const samples = 64;
  const file = Buffer.alloc(44 + samples * 2);
  file.write("RIFF", 0);
  file.writeUInt32LE(36 + samples * 2, 4);
  file.write("WAVEfmt ", 8);
  file.writeUInt32LE(16, 16);
  file.writeUInt16LE(1, 20);
  file.writeUInt16LE(1, 22);
  file.writeUInt32LE(48_000, 24);
  file.writeUInt32LE(96_000, 28);
  file.writeUInt16LE(2, 32);
  file.writeUInt16LE(16, 34);
  file.write("data", 36);
  file.writeUInt32LE(samples * 2, 40);
  file.writeInt16LE(16_000, 44);
  return file;
}
