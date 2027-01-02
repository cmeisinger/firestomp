/* What every page uses: small helpers, asking the server, what the app keeps, and movement.

   The phone app is all of the files here, put together by build.rs in the order of order.txt.
   The server sends the whole state of the pedal on every change, and the page is drawn from
   that. What somebody does is sent as a command, and shows once the pedal has done it.
   docs/style-code.md has the conventions. */
"use strict";

/** Longest gap between knob messages while a finger is moving, in milliseconds, as are all times here. */
const SEND_EVERY = 40;
/** So much silence means that the server is gone. */
const SILENCE = 10000;
/** After this long it is said. The server is heard every second, or when something changes. */
const QUIET = 2000;
/** How long after letting go a knob ignores news about itself, which may
 *  still describe where it was mid-drag. */
const SETTLE = 400;

/** How far a finger goes, in pixels, before it turns a knob. Less may be the start of scrolling. */
const TURNS_FROM = 8;
/** After this long, a finger on a knob was not scrolling, also if the phone takes it away. */
const MEANT = 500;

/** How far a finger goes from one end of a knob to the other, in pixels. */
const KNOB_TURN = 240;

/** What each category of block is called on screen. */
const KINDS = {
  dynamics: "Dynamics", drive: "Drive", amp: "Amp", preamp: "Preamp", cab: "Cab", eq: "EQ",
  modulation: "Mod", delay: "Delay", reverb: "Reverb", wah: "Wah", pitch: "Pitch", filter: "Filter",
  ir: "IR", volume: "Volume", send: "Send", looper: "Looper", other: "Other",
};

let presets = [];
let state = null;
const open = new Set(); // ids of the blocks whose controls are showing
let openIn = null; // the preset those are in: another one starts all closed
let pieces = new Map(); // preset load, block id and name -> card
let piecesIn = null; // the preset they are for
let awaited = null; // finds a block just added, to open it once it is there
let look = "cards"; // how the Live page looks: "cards", "board" or "stage"
let picked = null; // the block on the board whose knobs show
let isEditing = false; // the cards are showing instead of the stage
let moving = null; // the block that is being given another place, and the preset load it is in

/* ---------- Helpers ---------- */

const $ = (id) => document.getElementById(id);
const clamp = (v, low, high) => Math.min(high, Math.max(low, v));
const plural = (count, thing) => `${count} ${thing}${count === 1 ? "" : "s"}`;
const when = (seconds) =>
  new Date(seconds * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });

/** Make an element, with these properties and children. */
function element(tag, properties = {}, ...children) {
  const node = Object.assign(document.createElement(tag), properties);
  node.append(...children);
  return node;
}

/** Write words only when they change, for anyone having them read out, and to spare the browser work. */
function put(node, words) {
  if (node.textContent !== words) node.textContent = words;
}
const write = (id, words) => put($(id), words);

/** Things by what `key` says of them, in the order they come. Map.groupBy needs a newer iPad than some have. */
function groupBy(things, key) {
  const groups = new Map();
  for (const thing of things) groups.set(key(thing), [...(groups.get(key(thing)) ?? []), thing]);
  return groups;
}

// Without it the server does not read the pedal. No other website can send it.
const OWN_MARK = { headers: { "X-Firewalker": "1" } };

/** What the server has at this address. `null` if it has nothing, or cannot be reached. */
async function ask(address) {
  try {
    const response = await fetch(address, OWN_MARK);
    return response.ok ? await response.json() : null;
  } catch {
    return null;
  }
}

/** Keep a choice on this phone. Private browsing can refuse, and then it lasts until the app is closed. */
function remember(key, value) {
  try { localStorage.setItem(key, value); } catch { /* as above */ }
}

/** What was kept, or `null`. */
function recall(key) {
  try { return localStorage.getItem(key); } catch { return null; }
}

/* ---------- Movement ---------- */

/* Most of it is in app.css. This is for what only the app knows: which way, and how tall. */

/** As --smooth and --settle in app.css. */
const GLIDE = { duration: 260, easing: "cubic-bezier(.2, .8, .2, 1)" };

/** The phone's own setting for less movement. It comes before the app's. */
const lessMovement = matchMedia("(prefers-reduced-motion: reduce)");
const isCalm = () => lessMovement.matches || document.documentElement.dataset.movement === "off";

/** Switch transitions on or off, as far as the phone allows. */
function useMovement(wanted) {
  document.documentElement.dataset.movement = wanted ? "on" : "off";
  $("movement").ariaChecked = String(!isCalm());
  $("movement").disabled = lessMovement.matches;
  $("movement-state").textContent = isCalm() ? "Off" : "On";
  $("movement-summary").textContent = lessMovement.matches
    ? "Your phone is set to reduce motion." : "Pages, cards and questions glide into place.";
}
const wantsMovement = () => recall("transitions") !== "no";
$("movement").onclick = () => {
  const wanted = isCalm();
  useMovement(wanted);
  remember("transitions", wanted ? "yes" : "no");
};
lessMovement.onchange = () => useMovement(wantsMovement());
useMovement(wantsMovement());

/** Bring in what has just been drawn, from the right if it is further `on` and else from the left. */
function slideIn(ids, on) {
  if (isCalm()) return;
  for (const id of ids) $(id).animate({ opacity: [0, 1], translate: [`${on ? 28 : -28}px 0`, "0 0"] }, GLIDE);
}

/** Do something that changes how tall a card is, and let it grow or shrink to that. */
function resize(node, work) {
  const before = node.offsetHeight;
  work();
  if (isCalm()) return;
  const heights = [`${before}px`, `${node.offsetHeight}px`];
  node.animate({ height: heights, overflow: ["clip", "clip"] }, GLIDE);
}

/** Do something that changes the whole page, and fade from the old to the new where the browser can. */
function blend(work) {
  if (isCalm() || !document.startViewTransition) work();
  // It gives up the fade, not the work, if the app is not in sight.
  else document.startViewTransition(work).ready.catch(() => {});
}
