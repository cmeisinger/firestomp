// Tests the app on the owner's real pedal, through the server it is plugged into.
//
//     node tests/real/run.mjs http://the-server            shows what it would do, and changes nothing
//     node tests/real/run.mjs http://the-server --go CODE  does it, with the code from the plan
//
// More: `--only look,blocks` for some groups, `--also models,settings,irs,offline,hand` for those that take long, need
// something, or change more than two blank slots. `--only alike --keep FILE` writes down what the pedal answers, to
// compare the pretend ones with (see compare.mjs). Nothing here runs with the other tests.
// The owner says yes to each run beforehand.

import { createHash } from "node:crypto";
import { existsSync, writeFileSync } from "node:fs";

import { GROUPS } from "./checks.mjs";
import { Person, Skipped } from "./hand.mjs";
import { Lost, Phone, differences } from "./phone.mjs";
import { Recording } from "./recording.mjs";

const VALID = 15 * 60_000; // how long a code can be used
const FAVORITE_SLOT = 9; // 03B

const [address, ...options] = process.argv.slice(2);
const after = (name) => (options.includes(name) ? options[options.indexOf(name) + 1] : null);
const list = (name) => after(name)?.split(",") ?? [];

/** The groups to run, in their order. */
function chosen() {
  const [only, also] = [list("--only"), list("--also")];
  const unknown = [...only, ...also].filter((name) => !GROUPS[name]);
  if (unknown.length) throw new Error(`There is no group called ${unknown.join(", ")}.`);
  const isAsked = (name) => (GROUPS[name].also ? also.includes(name) || only.includes(name)
    : !only.length || only.includes(name));
  return Object.keys(GROUPS).filter(isAsked);
}

/**
 * Two blank slots: 03B if it is one, and the one after it that is, too. Blank is what has the name and no blocks. One
 * with a star or a note is left alone, as deleting what is in it takes those away.
 */
function blankSlots(slots) {
  const isBlank = (slot) => slot.name.trim() === "New Preset" && slot.blocks === 0 && !phone.marked.has(slot.index);
  const blank = slots.filter(isBlank).map((s) => s.index);
  const work = blank.includes(FAVORITE_SLOT) ? FAVORITE_SLOT : blank[0];
  const other = blank.find((index) => index > work) ?? blank.find((index) => index !== work);
  if (other === undefined) throw new Error("The pedal does not have two blank slots. Nothing was changed.");
  return { work, other };
}

/** Why this is no moment to test, if it is not. */
function whyNot({ simulated, read_only: isLocked, edited, backups, comparing }) {
  if (simulated || !backups) return "This server has a pretend pedal.";
  if (isLocked) return "This server only lets the pedal be looked at.";
  if (edited || comparing) return "The preset that is playing has unsaved changes. Save or drop them first.";
  if (backups.running !== null || backups.restoring !== null) return "A backup or a restore is going on.";
  return null;
}

/** A code for this plan at this time. Another plan, or another set of presets, has another one. */
function codeFor(time, slots, at, groups) {
  const all = JSON.stringify([time, address, at, groups, slots.map((s) => [s.name, s.bytes])]);
  return `${time.toString(36)}-${createHash("sha256").update(all).digest("hex").slice(0, 6)}`;
}

/** Whether somebody has seen this plan a short time ago. */
function isAgreed(code, ...plan) {
  const time = parseInt(code.split("-")[0], 36);
  const age = Date.now() - time;
  return age >= 0 && age < VALID && codeFor(time, ...plan) === code;
}

function showPlan(slots, at, groups, code) {
  const label = (index) => slots[index].label;
  console.log(`\nThis is the plan. Nothing has been changed.\n
  Pedal     ${phone.state.device}, firmware ${phone.state.firmware ?? "unknown"}
  Writes    only to ${label(at.work)} and ${label(at.other)}, which are blank, and empties them again
  Before    a full backup, and a copy of all 128 slots to compare with
  After     ${label(phone.state.preset)} plays again, and all 128 slots are compared
  Meanwhile the sound changes and stops: do not play, turn or step on anything, and leave the app alone\n`);
  if (groups.includes("hand")) console.log("            But while `hand` runs, do what it asks, and only that\n");
  for (const name of groups) {
    const { about, checks } = GROUPS[name];
    console.log(`  ${name.padEnd(9)} ${about} (${Object.keys(checks).length} checks)`);
  }
  const left = Object.keys(GROUPS).filter((name) => !groups.includes(name));
  if (left.length) console.log(`\n  Left out: ${left.join(", ")}`);
  console.log(`\nIf the owner agrees, within 15 minutes, add: --go ${code}\n`);
}

const phone = new Phone(address ?? "");
let isStopped = false;
const skipped = []; // the checks that nobody did

/** Make both slots as they were, with the first of them playing. */
async function putBack(at, backup) {
  for (const index of [at.work, at.other]) {
    const { version } = phone.state.backups;
    phone.send({ type: "restore", backup, parts: ["presets"], index, discard: true });
    await phone.until("the slot is as it was", ({ backups }) => (
      backups.version !== version && backups.restoring === null && backups.running === null
    ), 60_000);
    if (phone.state.backups.problem) throw new Error(phone.state.backups.problem);
    // If this slot plays, the pedal loads it again, and the server refuses another one until then.
    await phone.settle();
  }
  await phone.load(at.work);
}

/** Run every check of these groups, and give what went wrong. */
async function runAll(groups, on, backup) {
  const wrong = [];
  for (const group of groups) {
    console.log(`\n${group}`);
    for (const [name, check] of Object.entries(GROUPS[group].checks)) {
      if (isStopped) return [...wrong, "Stopped before the end."];
      const start = Date.now();
      const note = (sign, more = "") => {
        console.log(`  ${sign} ${name} (${((Date.now() - start) / 1000).toFixed(1)} s)${more}`);
      };
      try {
        await check(on);
        note("ok   ");
      } catch (error) {
        if (error instanceof Skipped) {
          note("left ", `: ${error.message}`);
          skipped.push(name);
          await putBack(on.at, backup);
          continue;
        }
        note("WRONG", `\n        ${error.message}`);
        wrong.push(`${group}: ${name}: ${error.message}`);
        if (error instanceof Lost) throw Object.assign(error, { wrong });
      }
      if (group !== "look") await putBack(on.at, backup);
    }
  }
  return wrong;
}

function showTimes() {
  console.log("\nHow long the pedal took, in ms: middle, longest, how often");
  for (const [kind, all] of phone.times) {
    const sorted = all.toSorted((a, b) => a - b).map(Math.round);
    console.log(`  ${kind.padEnd(27)} ${String(sorted[sorted.length >> 1]).padStart(6)} ${
      String(sorted.at(-1)).padStart(6)} ${String(sorted.length).padStart(5)}`);
  }
}

async function main() {
  if (!/^https?:\/\//.test(address ?? "")) throw new Error("Say which server, such as http://raspberrypi.local");
  const groups = chosen();
  const file = after("--keep");
  if (groups.includes("alike") && !file) throw new Error("Say where to keep what the pedal answers: --keep FILE");
  if (file && existsSync(file)) throw new Error(`There is a file ${file} already. Give another name.`);
  await phone.join();
  const why = whyNot(phone.state);
  if (why) throw new Error(why);
  // Each slot that is put back is copied first. The oldest would go for that, and even the one made at the start.
  const { most } = groups.join() === "look" ? {} : await phone.fetch("/most-backups");
  if (most) {
    throw new Error(`This server only keeps ${most} backups, and the tests make many, so older ones would go.`
      + " Nothing was changed. docs/developing.md says how to start another one for the tests.");
  }
  if (groups.includes("offline") && !(await phone.fetch("/offline-edits")).takes) {
    throw new Error("The server does not take offline edits. Start it with --try-offline-edits for that.");
  }
  const slots = await phone.slots();
  const at = blankSlots(slots);
  const code = after("--go");
  if (!code) {
    showPlan(slots, at, groups, codeFor(Date.now(), slots, at, groups));
    return 0;
  }
  if (!isAgreed(code, slots, at, groups)) {
    throw new Error("That code is not for this plan, or too old, or a preset was changed since. Show the plan again.");
  }

  const playing = phone.state.preset;
  console.log("Making a full backup…");
  await phone.job("Full backup", { type: "back_up", full: true });
  const [{ id: backup }] = (await phone.fetch("/backups")).filter((b) => b.full && !b.automatic && !b.replaced);
  console.log(`It is called ${backup}.`);
  // The name says blank, and so does the file. The pedal itself has the last word.
  for (const index of [at.other, at.work]) {
    await phone.load(index);
    if (phone.state.blocks.length) throw new Error(`${slots[index].label} has a sound. Nothing was changed.`);
  }
  // Also if the window is closed, or the connection to this computer breaks off.
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.on(signal, () => {
      isStopped = true;
      console.log("\nStopping after this check, and putting everything back…");
    });
  }
  process.stdout.on("error", () => {}); // nobody may be reading any more

  const models = await phone.fetch("/models");
  const recording = new Recording(phone, at);
  let wrong;
  try {
    const person = groups.includes("hand") ? new Person(phone) : null;
    if (person) person.slot = at.work;
    wrong = await runAll(groups, { phone, slots, at, models, backup, person, recording }, backup);
    await putBack(at, backup);
    await phone.load(playing);
  } catch (error) {
    const [work, other] = [at.work, at.other].map((index) => slots[index].label);
    console.log(`\nThe tests stopped: ${error.message}\nNothing more was written. ${work} and ${other} may hold a test`
      + ` sound. To put them back, restore these two slots from the backup ${backup}.`);
    return 1;
  } finally {
    if (file) {
      writeFileSync(file, `${recording}`, { flag: "wx" });
      console.log(`\nWhat the pedal answered is in ${file}.`);
    }
  }

  const changed = differences(slots, await phone.slots());
  // The newest one is what phones show offline, and it has a test sound now.
  if (groups.includes("offline")) {
    await phone.job("Backup of the presets", { type: "back_up", full: false })
      .catch(({ message }) => wrong.push(`The last backup was not made, so Offline shows a test sound: ${message}`));
  }
  showTimes();
  if (changed.length) wrong.push(...changed.map((c) => `Not as before: ${c}`));
  else console.log("\nAll 128 slots are exactly as before.");
  if (skipped.length) console.log(`\nNot tested: ${skipped.join("; ")}.`);
  console.log(wrong.length ? `\n${wrong.length} WRONG:\n  ${wrong.join("\n  ")}` : "\nEverything went well.");
  return wrong.length ? 1 : 0;
}

let result = 1;
try {
  result = await main();
} catch (error) {
  console.error(error.message);
}
if (phone.socket) phone.leave();
process.exit(result);
