// Compares what the pedals answered to the same list of things.
//
//     node tests/real/compare.mjs real.json pretend.json…           says where each pretend one is wrong
//     node tests/real/compare.mjs --pretend one.json another.json   compares two pretend ones, and only fails if
//                                                                   something is not as listed in KNOWN below
//     node tests/real/compare.mjs --record http://localhost FILE    writes down what --simulate answers
//
// What the real pedal answers comes from `node tests/real/run.mjs … --only alike --keep FILE`, and so does what the
// pretend XL in tests/fake answers, as that looks real to the server (see tests/rehearsal.rs).

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";
import { pathToFileURL } from "node:url";

import { ALIKE_CHECKS } from "./alike.mjs";
import { Phone } from "./phone.mjs";
import { Recording, read } from "./recording.mjs";

/** What nobody has to correct, and why. All but the news is only so for `--simulate`. */
const MAY_DIFFER = [
  {
    what: "numbers of blocks and free places",
    why: "They only have to be different from each other. The app takes them as they come.",
    is: ({ about }) => /: number$|^numbers of the free places$/.test(about),
  },
  {
    what: "numbers of the columns",
    why: "--simulate counts columns, the pedal counts halves of them. Which block comes after which is compared.",
    is: ({ about }) => /: column$|^columns of /.test(about),
  },
];

/**
 * Ways in which the two pretend pedals are known to differ from each other. `first` is the pretend XL and `second` is
 * `--simulate`. Which one is right, a recording of the real one says. One that is not found any more has to be taken
 * out.
 */
const KNOWN = [];

/** The same for the real pedal and a pretend one. What is there only `sometimes` may stay when it is not found. */
const KNOWN_OF_THE_REAL_ONE = [
  {
    what: "after a preset changed places, the app says for a moment that the empty slot is in use. It has to look "
      + "into each slot again, and the real pedal takes longer to answer than a pretend one",
    sometimes: true,
    is: ({ step, about, first, second }) => (
      step === "change places again" && about === "the other test slot is unused" && first === false && second === true
    ),
  },
];

/** What this cannot say anything about, whatever it was given. */
const NEVER_COMPARED = [
  "the device settings, impulse responses, favorites and whatever the owner has in the other slots",
  "models other than the first two of each kind, and blocks that play impulse responses. Other wahs, whammies and "
    + "volume pedals may be given a footswitch or a pedal as well, which neither pretend one does",
  "what a wah, a whammy or a volume pedal is given in the place of another block",
  "whether something other than snapshots goes on moving a knob when its block gets another model",
  "the pedal's own bytes of a preset, only what the app and HX Edit's format make of them",
  "what somebody does on the pedal itself, with a foot, a pedal or a MIDI cable",
  "what it sounds like",
];

const show = (value) => (value === undefined ? "nothing" : JSON.stringify(value));

/** In which message each thing changed first. */
function firstNews(news) {
  const found = new Map();
  news.forEach((message, place) => {
    for (const key of message.split(", ")) if (!found.has(key)) found.set(key, place);
  });
  return found;
}

/**
 * What came in another order. One message can hold several changes or only one, as the time suits, so only what came
 * the other way round counts.
 */
function turnedAround(first, second) {
  const [a, b] = [firstNews(first), firstNews(second)];
  const both = [...a.keys()].filter((key) => b.has(key));
  return both.flatMap((one) => both.filter((other) => a.get(one) < a.get(other) && b.get(one) > b.get(other))
    .map((other) => [one, other]));
}

/** Every difference between what two pedals answered to one step: what it is about, and both answers. */
function inStep(first, second) {
  const found = [];
  const add = (about, a, b) => {
    if (JSON.stringify(a) !== JSON.stringify(b)) found.push({ about, first: a, second: b });
  };
  add("what is refused", first.said, second.said);
  add("whether it happened", first.missing ? "no" : "yes", second.missing ? "no" : "yes");
  const isRefused = [first, second].map(({ answer }) => answer?.refused);
  add("whether it is answered", ...isRefused.map((words) => words ?? "yes"));
  for (const part of isRefused.some(Boolean) ? ["now"] : ["answer", "now"]) {
    const [a, b] = [first[part] ?? {}, second[part] ?? {}];
    for (const key of new Set([...Object.keys(a), ...Object.keys(b)])) {
      add(key, a[key] ?? undefined, b[key] ?? undefined);
    }
  }
  const [news, others] = [first.news ?? [], second.news ?? []];
  for (const [one, other] of turnedAround(news, others)) {
    add("order of the news", `${one}, then ${other}`, `${other}, then ${one}`);
  }
  const isNewLoad = (all) => (firstNews(all).has("epoch") ? "yes" : "no");
  add("whether it counts as another load", isNewLoad(news), isNewLoad(others));
  return found;
}

/**
 * Every difference between two recordings, and what could not be compared. The same one is listed once, with where it
 * was first seen and in how many steps.
 */
export function compare(first, second) {
  const different = new Map();
  const left = [];
  let count = 0;
  for (const name of new Set([...Object.keys(first.parts), ...Object.keys(second.parts)])) {
    const [a, b] = [first.parts[name], second.parts[name]];
    const why = a?.left ?? b?.left ?? (a && b ? null : "only one of them did this");
    if (why) {
      left.push(`${name}: ${why}`);
      continue;
    }
    for (let place = 0; place < Math.max(a.steps.length, b.steps.length); place += 1) {
      const [step, other] = [a.steps[place], b.steps[place]];
      if (step?.what !== other?.what) {
        const what = `${name}, from step ${place + 1} on`;
        const found = { about: "what could be done next", first: step?.what, second: other?.what };
        different.set(what, { part: name, step: a.steps[place - 1]?.what ?? "the start", ...found, steps: 1 });
        left.push(`${what}: the two could not go on in the same way`);
        break;
      }
      count += 1;
      for (const found of inStep(step, other)) {
        const key = JSON.stringify(found);
        const one = different.get(key) ?? { part: name, step: step.what, ...found, steps: 0 };
        one.steps += 1;
        different.set(key, one);
      }
    }
  }
  return { different: [...different.values()], left, count };
}

/** Divide the differences into those that may be, those that are known, and the others. */
function sorted(different, isSimulated, known) {
  const may = isSimulated ? MAY_DIFFER : [];
  const lists = new Map([...may, ...known].map((rule) => [rule, []]));
  const rest = [];
  for (const one of different) {
    const rule = [...lists.keys()].find((r) => r.is(one));
    if (rule) lists.get(rule).push(one);
    else rest.push(one);
  }
  const of = (rules) => rules.map((rule) => ({ ...rule, all: lists.get(rule) }));
  return { may: of(may), known: of(known), rest };
}

/** How long both took over each kind of thing: the middle, in ms, and how often. */
function times(first, second) {
  const kinds = new Map();
  for (const [name, { steps }] of Object.entries(first.parts)) {
    for (const [place, { what, took, missing }] of steps.entries()) {
      const other = second.parts[name]?.steps[place];
      if (other?.what !== what || missing || other.missing) continue;
      const [kind] = what.split(" ");
      kinds.set(kind, [...kinds.get(kind) ?? [], [took, other.took]]);
    }
  }
  const middle = (all) => all.toSorted((a, b) => a - b)[all.length >> 1];
  return [...kinds].filter(([, all]) => all.length > 2)
    .map(([kind, all]) => [kind, middle(all.map(([a]) => a)), middle(all.map(([, b]) => b)), all.length]);
}

/** Say what is different between two of them. Gives whether that is as it should be. */
function report([nameA, first], [nameB, second], known) {
  const { different, left, count } = compare(first, second);
  const isSimulated = first.pedal.simulated !== second.pedal.simulated;
  const lists = sorted(different, isSimulated, known);
  const example = ({ part, step, about, steps, first: a, second: b }) => (
    `    ${part}: after "${step}"${steps > 1 ? `, and in ${steps - 1} more steps` : ""}\n`
    + `      ${about}\n        ${nameA}: ${show(a)}\n        ${nameB}: ${show(b)}`
  );
  const isHere = lists.known.filter(({ all }) => all.length);
  const isGone = lists.known.filter(({ all, sometimes }) => !all.length && !sometimes);
  console.log(`\n=== ${nameA} and ${nameB}: ${count} steps compared ===`);
  if (lists.rest.length) {
    console.log(`\nDIFFERENT, ${lists.rest.length} in all:\n${lists.rest.map(example).join("\n")}`);
  }
  if (isHere.length) console.log("\nDifferent, and known:");
  for (const { what, all } of isHere) console.log(`  - ${what}\n${example(all[0])}`);
  if (isGone.length) {
    console.log("\nNOT DIFFERENT ANY MORE. Take these out of KNOWN in tests/real/compare.mjs:");
    for (const { what } of isGone) console.log(`  - ${what}`);
  }
  console.log("\nMay differ:");
  for (const { what, why, all } of lists.may) console.log(`  - ${what} (${all.length} times). ${why}`);
  console.log("  - how long things take. The middle in ms, and how often:");
  for (const [kind, a, b, often] of times(first, second)) {
    console.log(`      ${kind.padEnd(10)} ${nameA} ${String(a).padStart(5)}   ${nameB} ${String(b).padStart(5)}`
      + `   ${String(often).padStart(3)}`);
  }
  console.log(`\nNot compared:\n${[...left, ...NEVER_COMPARED].map((what) => `  - ${what}`).join("\n")}`);
  const isFine = !lists.rest.length && !isGone.length;
  console.log(isFine ? "\nNothing else is different." : "\nThese two are not alike.");
  return isFine;
}

/** Do the list with `--simulate`, and give what it answers. */
async function answersOf(phone) {
  if (!phone.state.simulated) throw new Error("This is only for --simulate. For any other pedal, use run.mjs.");
  const [work, other] = phone.presets.filter((p) => p.unused).map((p) => p.index);
  const at = { work, other };
  const recording = new Recording(phone, at);
  phone.settle = recording.settle;
  // Nothing of anybody's is in these slots, so there is nothing to empty first.
  const on = { phone, at, recording, models: await phone.fetch("/models"), slots: phone.presets };
  for (const check of Object.values(ALIKE_CHECKS)) {
    await phone.load(work);
    await check(on);
    for (const index of [work, other]) {
      phone.send({ type: "delete_preset", index, name: phone.presets[index].name, discard: true });
      await phone.settle();
    }
  }
  return recording;
}

/** Write down what `--simulate` answers. */
async function record(address, file) {
  if (existsSync(file)) throw new Error(`There is a file ${file} already. Give another name.`);
  const phone = await new Phone(address).join();
  try {
    writeFileSync(file, `${await answersOf(phone)}`, { flag: "wx" });
  } finally {
    phone.leave(); // or this program never ends
  }
}

/** Whether everything is as it should be. */
async function main([first, ...more]) {
  if (first === "--record") {
    await record(...more);
    return true;
  }
  const isPretend = first === "--pretend";
  const files = isPretend ? more : [first, ...more];
  if (files.length < 2) throw new Error("Give two recordings or more. The first is the one to compare with.");
  const [one, ...others] = files.map((file) => [basename(file, ".json"), read(readFileSync(file, "utf8"))]);
  return others.map((other) => report(one, other, isPretend ? KNOWN : KNOWN_OF_THE_REAL_ONE)).every(Boolean);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.exitCode = await main(process.argv.slice(2)) ? 0 : 1;
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
