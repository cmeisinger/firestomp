// Takes the README's screenshots again, from the pretend pedal.
// From this folder's parent, after `cargo build`: node tools/screenshots.mjs

import { copyFile, cp, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

// Without the photos, which would each need a credit beside the screenshot. There are drawings instead.
const place = await mkdtemp(join(tmpdir(), "firewalker-shots-"));
const built = process.env.FIREWALKER
  ?? resolve("target", "debug", process.platform === "win32" ? "firewalker.exe" : "firewalker");
process.env.FIREWALKER = join(place, basename(built));
await copyFile(built, process.env.FIREWALKER);
for (const name of ["sample-data", "real-names.json", "option-notes.json", "gear-notes.json"]) {
  await cp(name, join(place, name), { recursive: true });
}
const { startBrowser, startServer } = await import("../tests/app/browser.mjs");

const folder = "docs/screenshots";
await mkdir(folder, { recursive: true });
const song = await readFile("tests/fixtures/tone.mp3", "base64");
const server = await startServer();
const browser = await startBrowser();
const page = await browser.phone();

async function shoot(name) {
  await page.until("every picture in view", () => [...document.querySelectorAll("img")].every((image) => {
    const { top, left } = image.getBoundingClientRect();
    return image.complete || !image.checkVisibility() || top > innerHeight || left > innerWidth;
  }));
  await sleep(500); // for anything that is still moving
  const { data } = await page.ask("Page.captureScreenshot", { format: "jpeg", quality: 85 });
  await writeFile(`${folder}/${name}.jpg`, Buffer.from(data, "base64"));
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
  await page.tap("#tab-presets");
  await shoot("presets");
  await page.tap("#tab-gear");
  await shoot("gear");
  await page.type("#gear-search", "minotaur");
  await page.tap(".gear > button");
  await page.until("what is known of it", () => document.querySelector(".story .note"));
  await shoot("details");
  await page.tap("#close-details");
  await page.tap("#tab-tracks");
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
    receive({ type: "player", id: on.id, playing: true, at: 80, problem: null });
    $("tracks-status").textContent = "";
    clearTimeout(clockTimer);
  });
  await shoot("tracks");
  await page.tap("#tab-system");
  await shoot("system");
  await page.tap("#open-look");
  await page.tap("#open-colors");
  await page.until("the colors", () => !document.querySelector("#colors").hidden);
  await shoot("colors");
  await size(1180, 820);
  await page.tap("#tab-sound");
  await shoot("ipad");
} finally {
  await page.close();
  await browser.stop();
  await server.stop();
  await rm(place, { recursive: true, force: true, maxRetries: 10 });
}
