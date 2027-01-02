// Takes the screenshots of the README and the manual again, from the pretend pedal, and writes docs/photo-credits.md:
// who made the photos that can be seen in them.
// From this folder's parent, after `cargo build`: node tools/screenshots.mjs

import { copyFile, cp, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const place = await mkdtemp(join(tmpdir(), "firewalker-shots-"));
const built = process.env.FIREWALKER
  ?? resolve("target", "debug", process.platform === "win32" ? "firewalker.exe" : "firewalker");
process.env.FIREWALKER = join(place, basename(built));
await copyFile(built, process.env.FIREWALKER);
for (const name of ["drawings", "photos", "sample-data", "real-names.json", "option-notes.json", "gear-notes.json"]) {
  await cp(name, join(place, name), { recursive: true });
}
const { startBrowser, startServer } = await import("../tests/app/browser.mjs");

let folder = "docs/screenshots";
await mkdir(folder, { recursive: true });
const song = await readFile("tests/fixtures/tone.mp3", "base64");
const server = await startServer();
const browser = await startBrowser();
const page = await browser.phone();

/** The photos of gear that were in view, each with the screenshots that show it. */
const seen = new Map();

async function shoot(name) {
  // What was tapped last looks as if the mouse was still on it.
  await page.ask("Input.dispatchMouseEvent", { type: "mouseMoved", x: 0, y: 0 });
  await page.until("every picture in view", () => [...document.querySelectorAll("img")].every((image) => {
    const { top, left } = image.getBoundingClientRect();
    return image.complete || !image.checkVisibility() || top > innerHeight || left > innerWidth;
  }));
  await sleep(500); // for anything that is still moving
  const { data } = await page.ask("Page.captureScreenshot", { format: "jpeg", quality: 85 });
  await writeFile(`${folder}/${name}.jpg`, Buffer.from(data, "base64"));
  const files = await page.run(() => [...document.querySelectorAll('img[src*="/pictures/"]')].filter((image) => {
    const { top, bottom, left, right } = image.getBoundingClientRect();
    return image.checkVisibility() && bottom > 0 && right > 0 && top < innerHeight && left < innerWidth;
  }).map((image) => decodeURIComponent(image.src.split("/pictures/")[1])));
  for (const file of files) seen.set(file, (seen.get(file) ?? new Set()).add(`${basename(folder)}/${name}.jpg`));
}

/** Their licenses ask for this. */
async function writeCredits() {
  const photos = JSON.parse(await readFile("photos/photos.json", "utf8"));
  const lines = photos.filter(({ file }) => seen.has(file)).map((photo) => {
    const { file, gear, shows, title, author, source, license, license_url: terms, changes } = photo;
    const where = [...seen.get(file)].sort()
      .map((shot) => `[${basename(shot)}](${shot})`).join(", ");
    const by = `${author}, ${terms ? `[${license}](${terms})` : license}`;
    const what = `${gear.join(", ")}${shows ? `. The photo shows ${shows}` : ""}`;
    return `| ${what} | [${title}](${source}) by ${by}${changes ? `. Changed: ${changes}` : ""} | ${where} |`;
  });
  await writeFile("docs/photo-credits.md", `# Photos in the screenshots

The screenshots of the app show photos of real gear, taken by other people. Each photo keeps its own license: this
project's does not cover it. A screenshot that shows a photo under CC BY-SA is, as a whole, under
[CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/), and not under this project's license. This does not
change the license of the app or of anything else here.

The app shows the photos smaller, sometimes only a part of one, and gray or darker when a block is off or a question is
open. Where all the photos in the app are from is in [photos](../photos/README.md). \`tools/screenshots.mjs\` writes
this list, so change it there.

| Gear | Photo and license | Screenshots |
|---|---|---|
${lines.join("\n")}
`);
}
/** Go to a page from the menu, and on to the rows after that. */
async function visit(...rows) {
  for (const row of rows) {
    if (row.startsWith("#menu-")) await page.goTo(row.slice(6));
    else await page.tap(row);
  }
  await page.run(() => scrollTo(0, 0));
}

/** What the manual shows and the README does not. */
async function shootManual() {
  folder = "docs/manual";
  await mkdir(folder, { recursive: true });
  await size(393, 852);
  await page.enter(server.address);
  await page.tap(".piece:has(#piece-2) .toggle");
  await page.run(() => edit({ type: "set_param", epoch: state.epoch, block: 2, param: 0, value: 0.7 }));
  await page.until("something to save", () => !$("open-save").hidden);
  await page.tap("#open-save");
  await page.until("what changed", () => $("save-changes").children.length);
  await shoot("save");
  await page.tap("#cancel-save");
  await page.tap("#piece-2 .all-amps");
  await shoot("choose-amp");
  await page.tap("#close-models");
  await page.run(() => openAssign(state.blocks.find((block) => block.id === 1)));
  await shoot("assign");
  await page.tap("#close-assign");
  await page.tap("#open-snapshot");
  await shoot("snapshot");
  await page.tap("#close-snapshot");
  await page.tap("#open-paths");
  await page.tap("#paths-blocks button:nth-child(3)");
  await shoot("paths");
  await page.tap("#cancel-paths");
  await page.movement(true);
  await page.run(() => send({ type: "add_setlist", name: "Friday with friends" }));
  await page.until("the set list", () => setlists.length);
  await page.run(() => ["Opener", "Slow one", "Two Amps", "Encore"].forEach((name, preset) => {
    send({ type: "add_song", setlist: setlists[0].id, name, preset });
  }));
  await page.until("its songs", () => setlists[0].songs.length === 4);
  await visit("#menu-setlists", "#setlist-list button");
  await shoot("set-list");
  await page.tap("#open-menu");
  await shoot("menu");
  await page.key("Escape");
  await visit("#menu-tuner");
  await page.until("a string in tune", () => $("tuner").classList.contains("right"));
  await shoot("tuner");
  await visit("#menu-system", "#open-look");
  await shoot("look");
  await page.tap("[data-look=board]");
  await visit("#menu-sound");
  await shoot("board");
  await visit("#menu-system", "#open-look");
  await page.tap("[data-look=stage]");
  await visit("#menu-sound");
  await shoot("stage");
  await visit("#menu-system", "#open-look");
  await page.tap("[data-look=cards]");
  await visit("#menu-system", "#open-settings");
  await page.until("the settings", () => document.querySelector("#settings-list select"));
  await shoot("device-settings");
  await visit("#menu-system", "#open-wifi");
  await page.until("the networks", () => $("networks").checkVisibility());
  await page.run(() => { $("own-address").textContent = "http://firewalker.local"; });
  await shoot("wifi");
  await page.run(() => {
    const ask = window.fetch;
    // As on a Raspberry Pi, with two tracks played in the last hour. Not every computer tells.
    const samples = Array.from({ length: 60 }, (_, i) => {
      const plays = (i > 14 && i < 20) || (i > 38 && i < 43);
      const wave = Math.sin(i * 1.7) + Math.sin(i * 0.6);
      return [(60 - i) * 60 - 30, (plays ? 9 : 1.5) + wave / 4, (plays ? 14 : 4) + wave,
        (plays ? 27 : 15) + i / 60, (plays ? 214 : 198) + wave * 2,
        (plays ? 54 : 47) + wave / 2];
    }).filter((_, i) => i < 24 || i > 31); // it was switched off for a while
    window.fetch = (path, options) => (path === "/usage/day"
      ? Promise.resolve(Response.json({ cores: 4, memory: 906, with_helpers: true, now: samples.at(-1), samples }))
      : ask(path, options));
  });
  await visit("#menu-system", "#open-usage");
  await page.until("the lines", () => $("trends").checkVisibility());
  await shoot("usage");
  await shootReal();
}

/** What only a real pedal has. The answers for it are made up here, and nothing is sent. */
async function shootReal() {
  await page.run(() => {
    const ask = window.fetch;
    const answers = {
      "/most-backups": { most: 10 },
      "/backups": [
        { id: "a", taken: 1766860000, replaced: false, full: true, presets: 41, slots: Array(128).fill("x"),
          settings: 180, responses: [1, 2, 3], favorites: [1] },
        { id: "b", taken: 1766850000, replaced: true, full: false, presets: 1, slots: ["01B"],
          settings: 0, responses: [], favorites: [] },
        { id: "c", taken: 1766770000, replaced: false, full: false, presets: 41, slots: Array(128).fill("x"),
          settings: 0, responses: [], favorites: [] },
      ],
      "/versions/0": [
        { id: "a", taken: 1766850000, name: "Glass Morning" }, { id: "b", taken: 1766440000, name: "Glass Evening" },
      ],
    };
    window.fetch = async (path, options) => (answers[path]
      ? new Response(JSON.stringify(answers[path])) : ask(path, options));
    send = () => true;
    const latest = 1766860000;
    const backups = { running: null, restoring: null, latest, problem: null, restored: null, version: 1 };
    receive({ ...heard.state, simulated: false, backups, type: "state" });
  });
  await visit("#menu-system", "#open-backups");
  await page.until("the backups", () => document.querySelectorAll("#backup-list button").length === 3);
  await shoot("backups");
  await visit("#menu-system", "#open-files");
  await shoot("files");
  await visit("#menu-sound");
  await page.tap("#open-versions");
  await page.until("the versions", () => $("version-list").children.length === 2);
  await page.tap("#version-list button:last-child");
  await shoot("version");
}

const size = (width, height) => page.ask(
  "Emulation.setDeviceMetricsOverride",
  { width, height, deviceScaleFactor: 2, mobile: true },
);

try {
  await size(393, 852);
  await page.open(server.address);
  await page.until("connected", () => !document.querySelector("#proceed").disabled);
  await shoot("start");
  await page.enter(server.address);
  await shoot("sound");
  await page.tap(".piece:has(#piece-2) .toggle");
  await page.run(() => document.querySelector(".piece:has(#piece-2)").scrollIntoView({ block: "start" }));
  await shoot("knobs");
  await page.run(() => scrollTo(0, 0));
  await page.goTo("presets");
  await shoot("presets");
  await page.goTo("gear");
  await page.run(() => { // those of the sample set all have a photo
    $("gear-type").value = [...$("gear-type").options].find((option) => option.text.startsWith("Amp")).value;
    $("gear-type").dispatchEvent(new Event("change"));
  });
  await shoot("gear");
  await page.run(() => {
    $("gear-type").value = $("gear-type").options[0].value;
    $("gear-type").dispatchEvent(new Event("change"));
  });
  await page.type("#gear-search", "minotaur");
  await page.tap(".gear > button");
  await page.until("what is known of it", () => document.querySelector(".story .note"));
  await shoot("details");
  await page.tap("#close-details");
  await page.goTo("tracks");
  await page.run((song) => {
    const files = new DataTransfer();
    const bytes = Uint8Array.from(atob(song), (letter) => letter.charCodeAt(0));
    for (const name of ["Slow blues in A", "Funk jam, 104 bpm", "Bossa in C"]) files.items.add(new File([bytes], name));
    $("track-files").files = files.files;
    $("track-files").dispatchEvent(new Event("change"));
  }, song);
  await page.until("three tracks", () => document.querySelectorAll(".track-row").length === 3 && !isAdding);
  await page.run(() => {
    // As if they were as long as real ones.
    const all = tracks.tracks.map((track, i) => ({ ...track, seconds: [245, 183, 214][i] }));
    const on = all.find((track) => track.name.startsWith("Slow"));
    on.loop = [72, 96];
    receive({ ...tracks, type: "tracks", tracks: all });
    receive({ type: "player", id: on.id, playing: true, at: 80, tempo: 100, problem: null });
    $("tracks-status").textContent = "";
    clearTimeout(clockTimer);
  });
  await shoot("tracks");
  await page.goTo("system");
  await shoot("system");
  await page.tap("#open-look");
  await page.tap("#open-colors");
  await page.until("the colors", () => !document.querySelector("#colors").hidden);
  await shoot("colors");
  await size(1180, 820);
  await page.goTo("sound");
  await shoot("ipad");
  await shootManual();
  await writeCredits();
} finally {
  await page.close();
  await browser.stop();
  await server.stop();
  await rm(place, { recursive: true, force: true, maxRetries: 10 });
}
