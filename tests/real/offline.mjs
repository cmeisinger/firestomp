// What is tried on the real pedal about sending what was changed offline. It sends edits as a phone does, to the
// two slots in `at`. The server has to be started with `--try-offline-edits` for this, and with
// `--try-offline-blocks` for what the pedal builds.

import assert from "node:assert/strict";

import { build } from "./checks.mjs";
import { Skipped } from "./hand.mjs";
import { soundOf } from "./phone.mjs";

const TEMPO = 133;

/** Send one edit, and give the answer. */
async function send(phone, edit, name) {
  const headers = { "X-Firewalker": "1", "Content-Type": "application/json" };
  const start = performance.now();
  const answer = await phone.fetch("/offline-edits", { method: "POST", headers, body: JSON.stringify(edit) });
  const kind = name ?? (answer.answer === "done" ? "Send an offline edit" : "Ask about an offline edit");
  phone.note(kind, performance.now() - start);
  await phone.settle();
  return answer;
}

/** It has to be answered like this. */
async function gets(phone, edit, wanted, why, name) {
  const answer = await send(phone, edit, name);
  assert.deepEqual([answer.answer, answer.why], [wanted, why], answer.words);
  return answer;
}

/** What a phone would have after a backup that is made now, and an edit of a slot with that. */
async function copied(phone) {
  await phone.job("Backup of the presets", { type: "back_up", full: false });
  const own = await phone.fetch("/own-presets");
  const edited = (slot, id, change) => {
    const stored = structuredClone(own.stored[slot]);
    change(stored);
    const unique = `trial ${id} ${Date.now()}`;
    return { id: unique, slot, what: "change", fingerprint: own.fingerprints[slot], base: own.stored[slot], stored };
  };
  return { own, edited };
}

/** A sound in the work slot with a knob that snapshots move, and a block that is off in the second one. */
async function prepare(on) {
  const { phone } = on;
  const [drive, amp] = await build(on);
  const knob = () => phone.state.blocks.find((b) => b.id === amp).params[2];
  const play = async (index) => {
    phone.edit("select_snapshot", { index });
    await phone.until(`snapshot ${index + 1} plays`, (s) => s.snapshot === index);
    await phone.settle();
  };
  phone.edit("assign_control", { block: amp, param: knob().id, controller: { kind: "snapshots" } });
  await phone.until("snapshots move it", (s) => s.assignments.some((a) => a.controller.kind === "snapshots"));
  await phone.settle();
  await play(1);
  const { min, max, id } = knob();
  const value = min + (max - min) * 0.875;
  phone.edit("set_param", { block: amp, param: id, value });
  await phone.until("it is turned in the second", () => Math.abs(knob().value - value) <= (max - min) / 200);
  phone.edit("set_enabled", { block: drive, enabled: false });
  await phone.until("the block is off in the second", (s) => !s.blocks.find((b) => b.id === drive).enabled);
  await play(0);
  await phone.save();
  return { play };
}

/** What the first two snapshots of a slot sound like. It plays afterwards. */
async function bothSnapshots(phone, slot, play) {
  await phone.load(slot);
  const first = soundOf(phone.state);
  await play(1);
  const second = soundOf(phone.state);
  await phone.load(slot);
  return [first, second].map((sound) => JSON.parse(sound));
}

/** Turn the first knob of the first block, and set the tempo. */
function louder(stored) {
  const [param] = stored.blocks[0].params;
  param.value = param.min + (param.max - param.min) * 0.75;
  param.text = null;
  stored.tempo = TEMPO;
}

/** Both snapshots have what `louder` did, and all the rest is as it was. */
function areLouder(after, before, { stored }) {
  const [{ value: wanted, min, max }] = stored.blocks[0].params;
  for (const [index, sound] of after.entries()) {
    const knob = sound.shown[0].params[0];
    assert.ok(Math.abs(knob[1] - wanted) <= (max - min) / 200, `the knob is ${knob[1]} and not ${wanted}`);
    assert.ok(Math.abs(sound.tempo - TEMPO) < 0.1, `the tempo is ${sound.tempo}`);
    [, knob[1]] = before[index].shown[0].params[0];
    sound.tempo = before[index].tempo;
  }
  assert.deepEqual(after, before);
}

/** The pedal's own bytes of a slot. */
const bytesOf = async (phone, slot) => (await phone.slots())[slot].bytes;

/** The copies of what was replaced, the newest first. */
const replacedOnes = async (phone) => (await phone.fetch("/backups")).filter((b) => b.replaced);

/** Whether this server has the pedal build presets with other blocks. */
const buildsBlocks = async (phone) => (await phone.fetch("/offline-edits")).blocks === true;

/** Leave a check out where the pedal builds nothing. */
async function needsBuilding(phone) {
  if (!(await buildsBlocks(phone))) throw new Skipped("the server was started without --try-offline-blocks");
}

/** The blocks that a phone can add, as it gets them: one by its name, and an amp with its cab. */
async function newBlocks(phone) {
  const { blocks } = await phone.fetch("/new-blocks");
  const called = (name) => {
    const found = Object.values(blocks).find(({ block }) => block.name === name);
    assert.ok(found, `there is no ${name}`);
    return { ...found.block, lane: 0 };
  };
  const amp = ({ models }, name, id, position) => {
    const { model, cab } = models.find((m) => m.name === name).choices.find((choice) => choice.cab);
    return [
      { ...blocks[model].block, id, lane: 0, position },
      { ...blocks[cab].block, id: id + 1, part_of: id, lane: 0, position: position + 1 },
    ];
  };
  return { called, amp };
}

/** Add a block to a stored preset, on in each snapshot. */
function put(stored, block) {
  stored.blocks.push(block);
  for (const { enabled } of stored.snapshots) enabled.push(true);
}

/** Take a block out of a stored preset, and give it. */
function take(stored, name) {
  const index = stored.blocks.findIndex((b) => b.name === name);
  assert.notEqual(index, -1, `${name} is there`);
  for (const { enabled } of stored.snapshots) enabled.splice(index, 1);
  return stored.blocks.splice(index, 1);
}

/** These blocks from left to right, without cabs. */
const inOrder = (blocks) => blocks.filter((b) => b.part_of === null).toSorted((a, b) => a.position - b.position);
/** The names of what plays, in that order. */
const row = (phone) => inOrder(phone.state.blocks).map((b) => b.name);

/** This slot plays as before, with nothing unsaved. */
async function isBack(phone, slot, played) {
  assert.deepEqual([phone.state.preset, soundOf(phone.state)], [slot, played], "what played is back");
  // The pedal can speak of a block after it was done. Then the app looks a few times whether anything is different.
  await phone.until("nothing of it is unsaved", () => !phone.state.edited, 5000);
}

/** The pedal builds this edit while another slot plays. It asks first, and only the slot of the edit is written. */
async function isBuilt({ phone }, edit, playing) {
  await phone.load(playing);
  const [before, played] = [await phone.slots(), soundOf(phone.state)];
  await gets(phone, edit, "ask", "building");
  await gets(phone, { ...edit, even_building: true, only_check: true }, "ready");
  assert.deepEqual(await phone.slots(), before, "nothing is written before the answer");
  await gets(phone, { ...edit, even_building: true }, "done", undefined, "Build and send an edit");
  await isBack(phone, playing, played);
  const after = await phone.slots();
  assert.notEqual(after[edit.slot].bytes, before[edit.slot].bytes);
  after[edit.slot] = before[edit.slot];
  assert.deepEqual(after, before, "no other slot was touched");
}

/** Each snapshot of the preset that was sent has the blocks on that it should. */
async function isOnWhere(phone, edit, play) {
  for (const [index, { enabled }] of edit.stored.snapshots.entries()) {
    // One that never played keeps what is on in the one before, so each comes after the first.
    await phone.load(edit.slot);
    if (index) await play(index);
    const all = edit.stored.blocks.map((block, i) => ({ ...block, enabled: enabled[i] }));
    const [found, wanted] = [phone.state.blocks, all].map((blocks) => (
      inOrder(blocks).map((b) => [b.name, b.position, b.enabled])));
    assert.deepEqual(found, wanted, `snapshot ${index + 1}`);
  }
}

export const OFFLINE_CHECKS = {
  "only what was changed is different, also in a snapshot that did not play": async (on) => {
    const { phone, at } = on;
    const { play } = await prepare(on);
    const before = await bothSnapshots(phone, at.work, play);
    assert.notDeepEqual(before[0].shown[1], before[1].shown[1], "snapshots move a knob of the amp");
    const { edited } = await copied(phone);
    await phone.load(at.other);
    const edit = edited(at.work, "change", (stored) => {
      louder(stored);
      stored.name = "Firewalker sent";
      stored.snapshots[2].name = "Solo";
    });
    const { fingerprint } = await gets(phone, edit, "done");
    assert.equal(phone.state.preset, at.other, "the other one still plays");
    assert.equal(phone.presets[at.work].name, "Firewalker sent");

    // The phone may not have heard the answer, and sends the same again. Writing it would make another copy.
    const [written, copies] = [await bytesOf(phone, at.work), (await replacedOnes(phone)).length];
    assert.equal((await gets(phone, edit, "done")).fingerprint, fingerprint);
    assert.equal(await bytesOf(phone, at.work), written);
    assert.equal((await replacedOnes(phone)).length, copies, "nothing is written twice");

    const after = await bothSnapshots(phone, at.work, play);
    for (const [index, sound] of after.entries()) {
      assert.equal(sound.snapshots[2], "Solo");
      sound.snapshots[2] = before[index].snapshots[2];
    }
    areLouder(after, before, edit);
  },
  "a slot that was changed meanwhile, or that plays, is asked about first": async (on) => {
    const { phone, at } = on;
    await prepare(on);
    const { edited } = await copied(phone);
    const edit = edited(at.work, "older", louder);
    const before = await bytesOf(phone, at.work);
    await gets(phone, edit, "ask", "playing");
    assert.equal(await bytesOf(phone, at.work), before, "nothing is written before the answer");

    phone.edit("set_tempo", { bpm: 90 });
    await phone.until("the tempo is 90", (s) => Math.abs(s.tempo - 90) < 0.1);
    assert.match((await gets(phone, edit, "wait")).words, /not saved/);
    assert.equal(await bytesOf(phone, at.work), before, "nothing is written while something is not saved");
    assert.ok(Math.abs(phone.state.tempo - 90) < 0.1 && phone.state.edited, "what is not saved is still there");
    await phone.save();
    const saved = await bytesOf(phone, at.work);
    const { now } = await gets(phone, edit, "ask", "changed");
    assert.equal(await bytesOf(phone, at.work), saved, "what was saved since is still there");

    const copies = (await replacedOnes(phone)).length;
    await gets(phone, { ...edit, replace: now.fingerprint, even_playing: true }, "done");
    await phone.until("it plays the new one", (s) => Math.abs(s.tempo - TEMPO) < 0.1 && !s.edited);
    const [newest, ...older] = await replacedOnes(phone);
    assert.equal(older.length, copies, "what was there is copied first, once");
    const restore = { type: "restore", backup: newest.id, parts: ["presets"], index: at.work, discard: true };
    await phone.job("Put back a version", restore);
    assert.equal(await bytesOf(phone, at.work), saved, "and that copy can be put back");
  },
  "both versions are kept, a copy is sent, and a preset is deleted": async (on) => {
    const { phone, at } = on;
    const { play } = await prepare(on);
    const before = await bothSnapshots(phone, at.work, play);
    const bytes = await bytesOf(phone, at.work);
    const { own, edited } = await copied(phone);
    const both = edited(at.work, "both", louder);
    await gets(phone, { ...both, only_if_blank: true }, "ask", "taken");
    const { fingerprint } = await gets(phone, { ...both, slot: at.other, only_if_blank: true }, "done");
    assert.equal(await bytesOf(phone, at.work), bytes, "the first one is as it was");
    areLouder(await bothSnapshots(phone, at.other, play), before, both);

    await phone.load(at.work);
    const remove = { id: `trial delete ${Date.now()}`, slot: at.other, what: "delete", fingerprint };
    const gone = await gets(phone, remove, "done");
    const { blocks, name } = (await phone.slots())[at.other];
    assert.deepEqual([name.trim(), blocks], ["New Preset", 0], "it is blank");

    const copy = edited(at.work, "copy", (stored) => { stored.name = "Firewalker copy"; });
    Object.assign(copy, {
      slot: at.other, copied_from: own.fingerprints[at.work], fingerprint: gone.fingerprint, base: own.stored[at.other],
    });
    await gets(phone, copy, "done");
    assert.equal(phone.presets[at.other].name, "Firewalker copy");
    assert.deepEqual(await bothSnapshots(phone, at.other, play), before, "the copy sounds like the first one");
    assert.equal(await bytesOf(phone, at.work), bytes);
  },
  "a preset with other blocks is built by the pedal, or refused": async (on) => {
    const { phone, at } = on;
    await prepare(on);
    const { edited } = await copied(phone);
    const minotaur = (await newBlocks(phone)).called("Minotaur");
    const edit = edited(at.work, "blocks", (stored) => {
      const [{ position }] = take(stored, "70s Chorus");
      put(stored, { ...minotaur, id: 90, position });
    });
    if (!(await buildsBlocks(phone))) {
      const before = await phone.slots();
      await phone.load(at.other);
      await gets(phone, edit, "refused");
      assert.deepEqual(await phone.slots(), before);
      return;
    }
    await isBuilt(on, edit, at.other);
    await phone.load(at.work);
    assert.deepEqual(row(phone), ["Scream 808", "WhoWatt 100", "Minotaur", "Transistor Tape"]);
    assert.ok(phone.state.assignments.some((a) => a.controller.kind === "snapshots"), "snapshots still move the amp");
  },
  "a new preset with an amp and its cab is built in an empty slot": async (on) => {
    const { phone, at } = on;
    await needsBuilding(phone);
    const { edited } = await copied(phone);
    const all = await newBlocks(phone);
    const edit = edited(at.other, "new", (stored) => {
      stored.name = "Firewalker new";
      put(stored, { ...all.called("Scream 808"), id: 90, position: 0 });
      for (const block of all.amp(on, "WhoWatt 100", 91, 2)) put(stored, block);
      louder(stored);
    });
    await isBuilt(on, edit, at.work);
    assert.equal(phone.presets[at.other].name, "Firewalker new");
    await phone.load(at.other);
    assert.deepEqual(row(phone), ["Scream 808", "WhoWatt 100"]);
    const [drive, amp] = row(phone).map((name) => phone.state.blocks.find((b) => b.name === name));
    assert.ok(phone.state.blocks.some((b) => b.part_of === amp.id), "the cab came with the amp");
    const [{ value: wanted, min, max }] = edit.stored.blocks[0].params;
    assert.ok(Math.abs(drive.params[0].value - wanted) <= (max - min) / 200, `the knob is ${drive.params[0].value}`);
    assert.ok(Math.abs(phone.state.tempo - TEMPO) < 0.1, `the tempo is ${phone.state.tempo}`);
  },
  "blocks are moved and removed, and snapshots still do what they did": async (on) => {
    const { phone, at } = on;
    await needsBuilding(phone);
    const { play } = await prepare(on);
    const before = await bothSnapshots(phone, at.work, play);
    const { edited } = await copied(phone);
    const edit = edited(at.work, "moved", (stored) => {
      take(stored, "70s Chorus");
      const called = (name) => stored.blocks.find((b) => b.name === name);
      const [first, last] = [called("Scream 808"), called("Transistor Tape")];
      [first.position, last.position] = [last.position, first.position];
    });
    await isBuilt(on, edit, at.other);
    const after = await bothSnapshots(phone, at.work, play);
    assert.deepEqual(row(phone), ["Transistor Tape", "WhoWatt 100", "Scream 808"]);
    const known = ({ shown }) => shown.filter((b) => b.name !== "70s Chorus")
      .map(({ name, enabled, params }) => ({ name, enabled, params }))
      .sort((a, b) => (a.name < b.name ? -1 : 1));
    for (const [index, sound] of after.entries()) {
      assert.deepEqual(known(sound), known(before[index]), `snapshot ${index + 1} sounds as it did`);
    }
  },
  "a block becomes another one, and keeps its footswitch and its snapshots": async (on) => {
    const { phone, at } = on;
    await needsBuilding(phone);
    const { play } = await prepare(on);
    const { id } = phone.state.blocks.find((b) => b.name === "Scream 808");
    const isOnSwitch = (s) => s.assignments.some((a) => (
      a.block === id && a.param === null && a.controller.kind === "footswitch" && a.controller.number === 2));
    phone.edit("assign_switch", { block: id, number: 2 });
    await phone.until("a footswitch switches it", isOnSwitch);
    await phone.settle();
    await phone.save();
    const { edited } = await copied(phone);
    const minotaur = (await newBlocks(phone)).called("Minotaur");
    const edit = edited(at.work, "another", (stored) => {
      const index = stored.blocks.findIndex((b) => b.id === id);
      stored.blocks[index] = { ...minotaur, id, position: stored.blocks[index].position };
    });
    await isBuilt(on, edit, at.other);
    const after = await bothSnapshots(phone, at.work, play);
    assert.deepEqual(row(phone), ["Minotaur", "WhoWatt 100", "70s Chorus", "Transistor Tape"]);
    assert.ok(isOnSwitch(phone.state), "the footswitch still switches it");
    const isOn = after.map(({ shown }) => shown.find((b) => b.name === "Minotaur").enabled);
    assert.deepEqual(isOn, [true, false], "it is off in the second snapshot, as the other one was");
  },
  "a new block is off in one snapshot that never played, and on in the others": async (on) => {
    const { phone, at } = on;
    await needsBuilding(phone);
    const { play } = await prepare(on);
    const { edited } = await copied(phone);
    const minotaur = (await newBlocks(phone)).called("Minotaur");
    const edit = edited(at.work, "one snapshot", (stored) => {
      put(stored, { ...minotaur, id: 90, position: 8 });
      stored.snapshots[3].enabled[stored.blocks.length - 1] = false;
    });
    await isBuilt(on, edit, at.other);
    await isOnWhere(phone, edit, play);
  },
  "a new block is on in one snapshot that never played, and off in the others": async (on) => {
    const { phone, at } = on;
    await needsBuilding(phone);
    const { play } = await prepare(on);
    const { edited } = await copied(phone);
    const minotaur = (await newBlocks(phone)).called("Minotaur");
    const edit = edited(at.work, "solo", (stored) => {
      put(stored, { ...minotaur, id: 90, position: 8 });
      for (const index of [0, 1, 2]) stored.snapshots[index].enabled[stored.blocks.length - 1] = false;
    });
    await isBuilt(on, edit, at.other);
    await isOnWhere(phone, edit, play);
  },
  "a preset that is too much for the pedal is refused, and nothing is written": async (on) => {
    const { phone, at } = on;
    await needsBuilding(phone);
    const { edited } = await copied(phone);
    const all = await newBlocks(phone);
    const edit = edited(at.other, "too much", (stored) => {
      stored.name = "Firewalker full";
      for (const place of [0, 1, 2, 3, 4, 5, 6, 7]) {
        for (const block of all.amp(on, "WhoWatt 100", 90 + 2 * place, 2 * place)) put(stored, block);
      }
    });
    await phone.load(at.work);
    const [before, played] = [await phone.slots(), soundOf(phone.state)];
    const { words } = await gets(phone, { ...edit, even_building: true }, "refused");
    assert.match(words, /no processing power left for WhoWatt 100/);
    await isBack(phone, at.work, played);
    assert.deepEqual(await phone.slots(), before, "nothing is written");
  },
};
