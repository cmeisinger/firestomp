// What is tried on the real pedal about sending what was changed offline. It sends edits as a phone does, to the
// two slots in `at`. The server has to be started with `--try-offline-edits` for this.

import assert from "node:assert/strict";

import { build } from "./checks.mjs";
import { soundOf } from "./phone.mjs";

const TEMPO = 133;
const byName = (stored, name) => stored.blocks.findIndex((b) => b.name === name);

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

/** What each of the first two snapshots sounds like, with the work slot loaded. */
async function bothSnapshots({ phone, at }, play) {
  await phone.load(at.work);
  const first = soundOf(phone.state);
  await play(1);
  const second = soundOf(phone.state);
  await phone.load(at.work);
  return [first, second].map((sound) => JSON.parse(sound));
}

/** Turn the first knob of the first block, and set the tempo. */
function louder(stored) {
  const [param] = stored.blocks[0].params;
  param.value = param.min + (param.max - param.min) * 0.75;
  param.text = null;
  stored.tempo = TEMPO;
}

export const OFFLINE_CHECKS = {
  "only what was changed is different, also in a snapshot that did not play": async (on) => {
    const { phone, at } = on;
    const { play } = await prepare(on);
    const before = await bothSnapshots(on, play);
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
    // The phone may not have heard the answer, and sends the same again.
    const written = (await phone.slots())[at.work].bytes;
    assert.equal((await gets(phone, edit, "done")).fingerprint, fingerprint);
    assert.equal((await phone.slots())[at.work].bytes, written, "nothing is written twice");

    const after = await bothSnapshots(on, play);
    for (const [index, sound] of after.entries()) {
      const [id, value] = sound.shown[0].params[0];
      const { min, max } = edit.stored.blocks[0].params[0];
      assert.ok(Math.abs(value - edit.stored.blocks[0].params[0].value) <= (max - min) / 200, `${id} is ${value}`);
      assert.ok(Math.abs(sound.tempo - TEMPO) < 0.1, `the tempo is ${sound.tempo}`);
      assert.equal(sound.snapshots[2], "Solo");
      // All the rest is as it was.
      sound.shown[0].params[0][1] = before[index].shown[0].params[0][1];
      sound.tempo = before[index].tempo;
      sound.snapshots[2] = before[index].snapshots[2];
    }
    assert.deepEqual(after, before);
  },
  "a slot that was changed meanwhile, or that plays, is asked about first": async (on) => {
    const { phone, at } = on;
    await prepare(on);
    const { edited } = await copied(phone);
    const edit = edited(at.work, "older", louder);
    const before = (await phone.slots())[at.work].bytes;
    await gets(phone, edit, "ask", "playing");
    assert.equal((await phone.slots())[at.work].bytes, before, "nothing is written before the answer");

    phone.edit("set_tempo", { bpm: 90 });
    await phone.until("the tempo is 90", (s) => Math.abs(s.tempo - 90) < 0.1);
    await gets(phone, edit, "wait");
    await phone.save();
    const saved = (await phone.slots())[at.work].bytes;
    const { now } = await gets(phone, edit, "ask", "changed");
    assert.equal((await phone.slots())[at.work].bytes, saved, "what was saved since is still there");
    await gets(phone, { ...edit, replace: now.fingerprint, even_playing: true }, "done");
    await phone.until("it plays the new one", (s) => Math.abs(s.tempo - TEMPO) < 0.1 && !s.edited);
  },
  "both versions are kept, a copy is sent, and a preset is deleted": async (on) => {
    const { phone, at } = on;
    await prepare(on);
    const { own, edited } = await copied(phone);
    const both = edited(at.work, "both", louder);
    await gets(phone, { ...both, slot: at.work, only_if_blank: true }, "ask", "taken");
    await gets(phone, { ...both, slot: at.other, only_if_blank: true }, "done");
    const fingerprints = async () => (await copied(phone)).own.fingerprints;
    const then = await fingerprints();
    assert.equal(then[at.work], own.fingerprints[at.work], "the first one is as it was");
    const remove = { id: `trial delete ${Date.now()}`, slot: at.other, what: "delete", fingerprint: then[at.other] };
    await gets(phone, remove, "done");

    const copy = edited(at.work, "copy", (stored) => { stored.name = "Firewalker copy"; });
    Object.assign(copy, {
      slot: at.other, copied_from: own.fingerprints[at.work], base: own.stored[at.other],
      fingerprint: own.fingerprints[at.other],
    });
    await gets(phone, copy, "done");
    await phone.load(at.other);
    const sound = soundOf(phone.state);
    await phone.load(at.work);
    assert.equal(sound, soundOf(phone.state), "the copy sounds like the first one");
  },
  "a preset with a block less is refused": async (on) => {
    const { phone, at } = on;
    await prepare(on);
    const { edited } = await copied(phone);
    const before = (await phone.slots())[at.work].bytes;
    const edit = edited(at.work, "fewer", (stored) => {
      const index = byName(stored, "70s Chorus");
      assert.notEqual(index, -1, "the chorus is there");
      stored.blocks.splice(index, 1);
      for (const snapshot of stored.snapshots) snapshot.enabled.splice(index, 1);
    });
    await phone.load(at.other);
    await gets(phone, edit, "refused");
    assert.equal((await phone.slots())[at.work].bytes, before);
  },
};
