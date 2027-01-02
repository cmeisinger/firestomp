// Runs the app in a real browser, against the real server with its pretend pedal.
// Needs Chrome or Edge, and nothing else: it speaks the browser's own protocol.

import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { copyFile, link, mkdir, mkdtemp, readFile, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const exe = process.platform === "win32" ? "firewalker.exe" : "firewalker";
const PROGRAM = resolve(process.env.FIREWALKER ?? join("target", "debug", exe));
const BROWSERS = [
  process.env.BROWSER,
  "/usr/bin/google-chrome",
  "/usr/bin/chromium",
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
  "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
];
/** Long enough for a slow computer. Nothing waits this long when all is well. */
const PATIENCE = 10000;
/** Starting Chrome for the first time has taken GitHub's computers over 10 s. */
const START = 60000;

export async function until(what, check, patience = PATIENCE) {
  const giveUp = Date.now() + patience;
  for (;;) {
    const found = await check();
    if (found) return found;
    if (Date.now() > giveUp) throw new Error(`Never happened: ${what}`);
    await sleep(20);
  }
}

async function freePort() {
  const server = createServer();
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  const { port } = server.address();
  await new Promise((done) => server.close(done));
  return port;
}

async function stop(child) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const gone = new Promise((done) => child.once("exit", done));
  child.kill();
  await gone;
}

/** Always `--simulate`, so a pedal that is plugged in is never touched. */
async function launch(program, port, more) {
  const child = spawn(
    program,
    ["--simulate", "--listen", `127.0.0.1:${port}`, ...more],
    { stdio: ["ignore", "pipe", "inherit"] },
  );
  let said = "";
  child.stdout.on("data", (text) => { said += text; });
  await until("the server starts", () => {
    if (child.exitCode !== null) throw new Error(`The server stopped: ${said}`);
    return said.includes("Ready at");
  });
  return child;
}

/** What the app needs beside Line 6's files. */
const OURS = ["real-names.json", "option-notes.json", "gear-notes.json"];

/** On this port, or on any that is free. With `asks`, it has nothing about the gear, and asks for Line 6's files. */
export async function startServer({ port, bare = false, asks = false } = {}) {
  let folder = null;
  let program = PROGRAM;
  if (bare || asks) {
    // Away from line6-data and sample-data, as where neither is there.
    folder = await mkdtemp(join(tmpdir(), "firewalker-bare-"));
    program = join(folder, exe);
    // Not a copy where it can be helped: several at once keep a slow disk busy, and a test that waits for it gives up.
    await link(PROGRAM, program).catch(() => copyFile(PROGRAM, program));
    if (asks) for (const name of OURS) await copyFile(name, join(folder, name));
  }
  let child = null;
  // Tests run side by side, and another one can take a free port before the server does.
  for (let tries = port ? 1 : 3; !child; tries -= 1) {
    const at = port ?? await freePort();
    child = await launch(program, at, asks ? ["--no-practice-set"] : []).catch((error) => {
      if (tries <= 1) throw error;
    });
    if (child) port = at;
  }
  return {
    port,
    folder,
    address: `http://127.0.0.1:${port}/`,
    async stop() {
      await stop(child);
      if (folder) await rm(folder, { recursive: true, force: true, maxRetries: 10 });
    },
  };
}

/** Each browser folder has a port of this computer, and whoever listens there may use it. That is over by itself with
 *  the program, however it ends. */
const FIRST_FOLDER = 47110;
const MOST_FOLDERS = 60;
/** How Chrome ends if another one still runs in its folder. */
const IN_USE = 21;

/** Listen at this port, unless somebody else does. */
async function claim(port) {
  const server = createServer();
  const isOurs = await new Promise((done) => {
    server.once("error", () => done(false));
    server.listen({ port, host: "127.0.0.1", exclusive: true }, () => done(true));
  });
  if (!isOurs) return null;
  server.unref();
  return () => new Promise((done) => server.close(done));
}

/** Start the browser in a folder that nobody else uses now. The folders stay for the next time: a virus scanner can
 *  refuse to have what a browser wrote deleted, and a new one for each run once filled 40 GB. */
async function launchBrowser(program) {
  for (let number = 1; number <= MOST_FOLDERS; number += 1) {
    const giveBack = await claim(FIRST_FOLDER + number);
    if (!giveBack) continue;
    const profile = join(tmpdir(), "firewalker-browsers", String(number));
    const told = join(profile, "DevToolsActivePort"); // where it can be reached
    await mkdir(profile, { recursive: true });
    if (await rm(told, { force: true }).catch(() => true)) { // held on to, so not ours to use
      await giveBack();
      continue;
    }
    const child = spawn(program, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
      "--no-first-run", "--no-default-browser-check", "--disable-gpu", "about:blank"], { stdio: "ignore" });
    try {
      const address = await until("the browser starts", async () => {
        if (child.exitCode === IN_USE) return "in use";
        if (child.exitCode !== null) throw new Error(`The browser stopped, with ${child.exitCode}`);
        const [port, path] = (await readFile(told, "utf8").catch(() => "")).split("\n");
        return path && `ws://127.0.0.1:${port}${path}`;
      }, START);
      if (address !== "in use") return { child, address, giveBack };
    } catch (error) {
      // Left running, it would keep the tests from ever ending.
      await stop(child);
      await giveBack();
      throw error;
    }
    await giveBack(); // left from a run that was stopped
  }
  throw new Error("Every browser folder is in use");
}

export async function startBrowser() {
  const program = BROWSERS.find((path) => path && existsSync(path));
  if (!program) throw new Error("No Chrome or Edge found. Set BROWSER to where one is.");
  const { child, address, giveBack } = await launchBrowser(program);
  const socket = new WebSocket(address);
  try {
    await new Promise(
      (done, fail) => { socket.onopen = done; socket.onerror = () => fail(new Error("The browser does not answer")); },
    );
  } catch (error) {
    await stop(child);
    await giveBack();
    throw error;
  }

  let last = 0;
  const waiting = new Map();
  const listeners = new Map();
  socket.onmessage = ({ data }) => {
    const { id, sessionId, method, params, result, error } = JSON.parse(data);
    if (method) {
      listeners.get(sessionId)?.(method, params);
      return;
    }
    if (!waiting.has(id)) return;
    const { done, fail } = waiting.get(id);
    waiting.delete(id);
    if (error) fail(new Error(error.message));
    else done(result);
  };
  // Without a limit, a browser that has died would be waited for forever.
  const ask = (method, params = {}, sessionId) => new Promise((done, fail) => {
    const id = ++last;
    const limit = setTimeout(
      () => { waiting.delete(id); fail(new Error(`The browser did not answer ${method}`)); },
      START,
    );
    const answered = (then) => (value) => { clearTimeout(limit); then(value); };
    waiting.set(id, { done: answered(done), fail: answered(fail) });
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
  const coverage = new Coverage();
  return {
    coverage,
    /** A phone of its own, that remembers nothing from another one. */
    async phone() {
      const { browserContextId } = await ask("Target.createBrowserContext");
      const { targetId } = await ask("Target.createTarget", { url: "about:blank", browserContextId });
      const { sessionId } = await ask("Target.attachToTarget", { targetId, flatten: true });
      const page = new Page((method, params) => ask(method, params, sessionId), coverage,
        () => ask("Target.disposeBrowserContext", { browserContextId }));
      listeners.set(sessionId, (method, params) => page.hear(method, params));
      await page.prepare();
      return page;
    },
    async stop() {
      ask("Browser.close").catch(() => {});
      await until("the browser stops", () => child.exitCode !== null || child.signalCode !== null)
        .catch(() => stop(child));
      for (const { done } of waiting.values()) done();
      socket.close();
      await giveBack();
    },
  };
}

class Page {
  /** What went wrong in the page itself. A test fails if anything did. */
  mistakes = [];
  /** The refused connections of a server that a test has stopped are fine. */
  offline = false;

  constructor(ask, coverage, dispose) {
    this.ask = ask;
    this.coverage = coverage;
    this.dispose = dispose;
  }

  hear(method, params) {
    if (method === "Runtime.exceptionThrown") {
      this.mistakes.push(params.exceptionDetails.exception?.description ?? params.exceptionDetails.text);
    }
    if (method === "Log.entryAdded" && params.entry.level === "error" && !this.offline) {
      this.mistakes.push(`${params.entry.text} ${params.entry.url ?? ""}`);
    }
    if (method === "Page.loadEventFired") this.loaded = true;
    if (method === "Fetch.requestPaused") {
      this.ask("Fetch.failRequest", { requestId: params.requestId, errorReason: "Aborted" })
        .then(() => { this.stayed = true; });
    }
  }

  async prepare() {
    for (const domain of ["Page", "Runtime", "Log", "Profiler"]) await this.ask(`${domain}.enable`);
    await this.ask("Profiler.startPreciseCoverage", { callCount: true, detailed: true });
    await this.size(375, 812);
    // Still, so that tests find things where they will stay. Those about movement ask for it.
    await this.movement(Boolean(process.env.MOVEMENT));
  }

  /** Whether the phone is set to show movement, or to do without. */
  movement(wanted) {
    const value = wanted ? "no-preference" : "reduce";
    return this.ask("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value }] });
  }

  size(width, height) {
    return this.ask("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: true });
  }

  /** Run something in the page, with these values, before the app's own script. */
  before(work, ...values) {
    const given = values.map((value) => JSON.stringify(value)).join();
    return this.ask("Page.addScriptToEvaluateOnNewDocument", { source: `(${work})(${given})` });
  }

  async open(address) {
    await this.keepCoverage();
    // Only a change after the # would not load it again.
    await this.load("about:blank");
    await this.load(address);
  }

  async load(url) {
    this.loaded = false;
    const { errorText } = await this.ask("Page.navigate", { url });
    if (errorText) throw new Error(`${url} does not open: ${errorText}`);
    await until("the page loads", () => this.loaded);
  }

  /** Open the app and go past the start page. */
  async enter(address) {
    await this.open(address);
    await this.until(
      "the gear arrives",
      () => fetch("/models").then((r) => r.json()).then((all) => models.length === all.length),
    ).catch(async (error) => {
      // This has failed now and then, and nobody knows why yet. What the page has says more.
      const seen = await this.run(() => ({
        at: location.href, isReady: document.readyState, models: models.length, hasState: Boolean(state),
        asked: performance.getEntriesByType("resource").slice(0, 40)
          .map((r) => `${r.name} ${r.responseStatus} from ${Math.round(r.startTime)} for ${Math.round(r.duration)}`),
      })).catch(({ message }) => message);
      throw new Error(`${error.message}. Seen: ${JSON.stringify([seen, this.mistakes])}`);
    });
    await this.tap("#proceed");
  }

  async run(work, ...given) {
    const { result, exceptionDetails } = await this.ask("Runtime.evaluate", {
      expression: `(${work})(...${JSON.stringify(given)})`, awaitPromise: true, returnByValue: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }

  until(what, work, ...given) {
    return until(what, async () => {
      try {
        return await this.run(work, ...given);
      } catch (error) {
        // The page is being loaded again, which can be just what is waited for. Ask the new one.
        if (/target navigated|context was destroyed|find context/i.test(error.message)) return null;
        throw error;
      }
    });
  }

  text(selector) {
    return this.run((s) => document.querySelector(s).innerText.trim(), selector);
  }

  /** Whether somebody could see it. */
  shown(selector) {
    return this.run((s) => document.querySelector(s)?.checkVisibility() ?? false, selector);
  }

  /** Go to a page from the menu. "start" is the start page. */
  async goTo(where) {
    if (where === "start") return this.tap("#to-start");
    if (!await this.shown("#menu")) await this.tap("#open-menu");
    return this.tap(`#menu-${where}`);
  }

  /** Press where it is on screen. Fails if something else is in the way. */
  async tap(selector) {
    const place = await until(`${selector} can be tapped`, () => this.run(async (s) => {
      // A tap on something that is not drawn yet can get lost. No finger is that fast.
      await new Promise((drawn) => requestAnimationFrame(() => setTimeout(drawn)));
      const node = document.querySelector(s);
      if (!node?.checkVisibility() || node.disabled) return null;
      node.scrollIntoView({ block: "center", behavior: "instant" });
      const box = node.getBoundingClientRect();
      const at = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
      return node.contains(document.elementFromPoint(at.x, at.y)) ? at : null;
    }, selector));
    await this.mouse("mousePressed", place);
    await this.mouse("mouseReleased", place);
    await this.still();
  }

  /** With MOVEMENT set, wait until everything is where it will stay. */
  async still() {
    if (!process.env.MOVEMENT) return;
    await sleep(60); // for it to begin
    // What goes on until something happens does not count. A page being left has no answer.
    await this.until("it is still", () => document.getAnimations().every(
      (a) => a.playState !== "running" || a.effect.getTiming().iterations === Infinity,
    )).catch(() => {});
  }

  mouse(type, { x, y }) {
    return this.ask(
      "Input.dispatchMouseEvent",
      { type, x, y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 },
    );
  }

  /** A finger, which can also scroll. `null` lifts it. */
  touch(type, at) {
    return this.ask("Input.dispatchTouchEvent", { type, touchPoints: at ? [{ x: at.x, y: at.y }] : [] });
  }

  /** Replace what a field holds. */
  async type(selector, text) {
    await this.run((s) => { const field = document.querySelector(s); field.focus(); field.select(); }, selector);
    if (text) await this.ask("Input.insertText", { text });
    else await this.key("Delete");
  }

  async key(key) {
    const windowsVirtualKeyCode = { Delete: 46, Enter: 13, Escape: 27 }[key];
    const text = key === "Enter" ? "\r" : undefined; // without it, Enter presses no button
    await this.ask("Input.dispatchKeyEvent", { type: "keyDown", key, windowsVirtualKeyCode, text });
    await this.ask("Input.dispatchKeyEvent", { type: "keyUp", key, windowsVirtualKeyCode });
  }

  /** Choose these files or this folder, as if in the window that the browser opens. */
  async give(selector, ...paths) {
    const { root } = await this.ask("DOM.getDocument");
    const { nodeId } = await this.ask("DOM.querySelector", { nodeId: root.nodeId, selector });
    await this.ask("DOM.setFileInputFiles", { nodeId, files: paths });
  }

  /** Pick one of a menu's choices, once there is such a menu. */
  async choose(selector, value) {
    await this.until(`${selector} is there`, (s) => Boolean(document.querySelector(s)), selector);
    await this.run((s, v) => {
      const select = document.querySelector(s);
      select.value = v;
      if (select.value !== v) throw new Error(`${s} has no ${v}`);
      select.dispatchEvent(new Event("change"));
    }, selector, value);
  }

  /** Show the page something only a real pedal does. */
  tell(changes) {
    return this.run((c) => receive({ ...heard.state, ...c, type: "state" }), changes);
  }

  /** From here on, note what the page asks for, and do not pass it on. */
  intercept() {
    return this.run(() => { window.asked = []; send = (command) => Boolean(window.asked.push(command)); });
  }

  asked() {
    return this.run(() => window.asked.splice(0));
  }

  /** Do something that loads the page again, but refuse that, so the page stays. `window.stop` can be too late for it,
   *  and with the page goes what is known about the parts that ran. */
  async stay(work) {
    this.stayed = false;
    await this.ask("Fetch.enable", { patterns: [{ resourceType: "Document" }] });
    const result = await this.run(work);
    await until("it is refused", () => this.stayed);
    await this.ask("Fetch.disable");
    return result;
  }

  async keepCoverage() {
    const { result } = await this.ask("Profiler.takePreciseCoverage");
    this.coverage.add(result.filter((script) => script.url.endsWith("/app.js")));
  }

  async close() {
    await this.keepCoverage();
    await this.dispose();
  }
}

/** Which parts of the app's script have run at all, in any test. */
export class Coverage {
  ran = [];

  add(scripts) {
    for (const { functions } of scripts) {
      const now = [];
      // From the outside in: a range inside another knows better.
      const ranges = functions.flatMap((f) => f.ranges)
        .sort((a, b) => a.startOffset - b.startOffset || b.endOffset - a.endOffset);
      for (const { startOffset, endOffset, count } of ranges) {
        for (let at = startOffset; at < endOffset; at++) now[at] = count > 0;
      }
      now.forEach((ran, at) => { this.ran[at] ||= ran; });
    }
  }

  /** The pieces that never ran, as `line: text`. */
  missed(script) {
    const missed = [];
    let line = 1;
    let piece = "";
    for (let at = 0; at <= script.length; at++) {
      const letter = script[at] ?? "\n";
      if (!this.ran[at] && letter !== "\n") {
        piece += letter;
        continue;
      }
      if (/\w/.test(piece)) missed.push(`${line}: ${piece.trim()}`);
      piece = "";
      if (letter === "\n") line++;
    }
    return missed;
  }
}
