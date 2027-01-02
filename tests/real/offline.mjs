// What is tried on the real pedal about sending what was changed offline. It sends edits as a phone does, to the
// two slots in `at`. The server has to be started with `--try-offline-edits` for this.

import assert from "node:assert/strict";

import { build } from "./checks.mjs";
import { soundOf } from "./phone.mjs";

const TEMPO = 133;

/** Send one edit, and give the answer. */
async function send(phone, edit) {
  const headers = { "X-Firewalker": "1", "Content-Type": "application/json" };
  const start = performance.now();
  const answer = await phone.fetch("/offline-edits", { method: "POST", headers, body: JSON.stringify(edit) });
  const kind = answer.answer === "done" ? "Send an offline edit" : "Ask about an offline edit";
  phone.note(kind, performance.now() - start);
  await phone.settle();
  return answer;
}

/** It has to be answered like this. */
async function gets(phone, edit, wanted, why) {
  const answer = await send(phone, edit);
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
    const { blocks: takesBlocks } = await phone.fetch("/offline-edits");
    const { blocks: all } = await phone.fetch("/new-blocks");
    const fresh = Object.values(all).find(({ block }) => block.name === "Minotaur").block;
    const { edited } = await copied(phone);
    const before = await phone.slots();
    const edit = edited(at.work, "blocks", (stored) => {
      const index = stored.blocks.findIndex((b) => b.name === "70s Chorus");
      assert.notEqual(index, -1, "the chorus is there");
      const [{ position }] = stored.blocks.splice(index, 1);
      stored.blocks.push({ ...fresh, id: 90, lane: 0, position, enabled: true });
      for (const { enabled } of stored.snapshots) {
        enabled.splice(index, 1);
        enabled.push(true);
      }
    });
    await phone.load(at.other);
    if (!takesBlocks) {
      await gets(phone, edit, "refused");
      assert.deepEqual(await phone.slots(), before);
      return;
    }
    const played = soundOf(phone.state);
    await gets(phone, edit, "ask", "building");
    await gets(phone, { ...edit, even_building: true, only_check: true }, "ready");
    assert.deepEqual(await phone.slots(), before, "nothing is written before the answer");
    await gets(phone, { ...edit, even_building: true }, "done");
    assert.deepEqual([phone.state.preset, soundOf(phone.state)], [at.other, played], "what played is back");
    assert.ok(!phone.state.edited, "and nothing of it is unsaved");
    const after = await phone.slots();
    assert.notEqual(after[at.work].bytes, before[at.work].bytes);
    after[at.work] = before[at.work];
    assert.deepEqual(after, before, "no other slot was touched");
    await phone.load(at.work);
    const names = phone.state.blocks.map(({ name }) => name);
    assert.ok(names.includes("Minotaur") && !names.includes("70s Chorus"), names.join());
    assert.ok(phone.state.assignments.some((a) => a.controller.kind === "snapshots"), "snapshots still move the amp");
  },
};
