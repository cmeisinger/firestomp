// Shares the tests in app.test.mjs out over several browsers, then checks that
// between them they used every part of the app's script.
//
// Several computers can each do a share, and one of them puts it together:
//   node tests/app/run.mjs --share 1/2 one.json
//   node tests/app/run.mjs --join one.json two.json
//
// To run one test alone: node --test --test-name-pattern "a snapshot" tests/app/app.test.mjs

import { spawn } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { availableParallelism, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { Coverage } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const tests = join(here, "app.test.mjs");
// More browsers than this get in each other's way, and make quick things slow.
const browsers = Number(process.env.PARTS) || Math.min(8, Math.max(2, availableParallelism()));

/** Run one computer's share of the tests. Gives what came of it in each browser. */
async function runShare(share, shares) {
  const folder = await mkdtemp(join(tmpdir(), "firewalker-tests-"));
  const results = await Promise.all(Array.from({ length: browsers }, (_, browser) => new Promise((done) => {
    const covered = join(folder, `${browser}.json`);
    const part = `${(share - 1) * browsers + browser}/${shares * browsers}`;
    const child = spawn(process.execPath, ["--test", "--test-reporter=spec", tests], {
      env: { ...process.env, PART: part, COVERAGE: covered },
      stdio: ["ignore", "pipe", "inherit"],
    });
    let said = "";
    child.stdout.setEncoding("utf8").on("data", (text) => { said += text; });
    child.on("close", async (code) => {
      const count = (what) => Number(new RegExp(`^. ${what} (\\d+)`, "m").exec(said)?.[1] ?? 0);
      const ran = JSON.parse(await readFile(covered, "utf8").catch(() => "[]"));
      process.stdout.write(code ? said : said.slice(0, said.search(/^. tests /m)));
      done({ code, passed: count("pass"), ran });
    });
  })));
  await rm(folder, { recursive: true, force: true });
  return results;
}

/** How many tests there are. Counted in the file itself, so that none can be left out unnoticed. */
async function countWritten() {
  const text = await readFile(tests, "utf8");
  const screens = /const SCREENS = \{(.*?)\n\};/s.exec(text)[1].match(/\[\d+, \d+\]/g).length;
  return text.match(/^test\(/gm).length + text.match(/^ {2}test\(`it fits/gm).length * screens;
}

/** The app's script as build.rs puts it together, and which file and line each of its lines is from. */
async function readScript() {
  const folder = join(here, "..", "..", "web", "app");
  const order = (await readFile(join(folder, "order.txt"), "utf8")).trim().split(/\r?\n/);
  const texts = await Promise.all(order.map((name) => readFile(join(folder, `${name}.js`), "utf8")));
  const places = texts.flatMap((text, at) =>
    text.split("\n").slice(0, -1).map((_, line) => `${order[at]}.js:${line + 1}`));
  return { script: texts.join(""), places };
}

/** Whether all of the tests ran, passed, and used every part of the app's script. Says what is wrong. */
async function checkAll(results) {
  if (!results.every((result) => result.code === 0)) return false;
  const [passed, written] = [countPassed(results), await countWritten()];
  if (passed !== written) {
    console.error(`${written} tests are written, but ${passed} ran.`);
    return false;
  }
  const coverage = new Coverage();
  for (const { ran } of results) ran.forEach((did, at) => { coverage.ran[at] ||= Boolean(did); });
  // Only used behind a secure address, which the server does not have.
  const allowed = [/^\d+: \? "wss"$/];
  const { script, places } = await readScript();
  const missed = coverage.missed(script)
    .filter((piece) => !allowed.some((a) => a.test(piece)))
    .map((piece) => piece.replace(/^\d+/, (line) => places[line - 1]));
  if (missed.length) console.error("No test uses these parts of web/app:", missed);
  return !missed.length;
}

/** How many tests passed in all the browsers together. */
function countPassed(results) {
  return results.reduce((sum, result) => sum + result.passed, 0);
}

const started = Date.now();
const [mode, ...rest] = process.argv.slice(2);
let results;
let fine;
if (mode === "--share") {
  const [share, shares] = rest[0].split("/").map(Number);
  results = await runShare(share, shares);
  await writeFile(rest[1], JSON.stringify(results));
  fine = results.every((result) => result.code === 0 && result.passed > 0);
} else {
  results = mode === "--join"
    ? (await Promise.all(rest.map(async (file) => JSON.parse(await readFile(file, "utf8"))))).flat()
    : await runShare(1, 1);
  fine = await checkAll(results);
}
const seconds = ((Date.now() - started) / 1000).toFixed(0);
console.log(
  `${countPassed(results)} of ${await countWritten()} tests passed in ${seconds} s, `
    + `in ${results.length} browsers. ${fine ? "All fine" : "FAILED"}`,
);
process.exitCode = fine ? 0 : 1;
