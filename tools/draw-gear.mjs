// Draws the gear that has no photo, from the few words about each in drawings/drawings.json: what kind of thing it is,
// its colors, and how many knobs it has. No photo or drawing of anybody else is used, and there are no names or logos.
// `node tools/draw-gear.mjs` writes all of them again, and with --check it only says whether they are up to date.

import { existsSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";

const FOLDER = new URL("../drawings/", import.meta.url);
const WIDTH = 330;
const HEIGHT = 300;
const MIDDLE = WIDTH / 2;
const BLACK = "#1c1c1e";
const LIGHT = "#ff3b30";
/** Which way knobs point, one after the other, in degrees. */
const TURNS = [-50, 10, -20, 40, -5, 30, -35, 20, 0, -60, 50, -15];

/* ---------- Colors and simple parts ---------- */

let definitions = []; // of the drawing that is being made

const short = (number) => String(Math.round(number * 10) / 10);
const each = (count, make) => Array.from({ length: count }, (_, i) => make(i)).join("");

const rect = (x, y, width, height, round, fill, more = "") =>
  `<rect x="${short(x)}" y="${short(y)}" width="${short(width)}" height="${short(height)}" rx="${round}" `
  + `fill="${fill}"${more && ` ${more}`}/>`;
const circle = (x, y, radius, fill, more = "") =>
  `<circle cx="${short(x)}" cy="${short(y)}" r="${short(radius)}" fill="${fill}"${more && ` ${more}`}/>`;

/** A color made lighter, or darker if `by` is below 0. */
function shade(color, by) {
  const parts = [1, 3, 5].map((at) => {
    const value = parseInt(color.slice(at, at + 2), 16);
    return Math.round(by > 0 ? value + (255 - value) * by : value * (1 + by)).toString(16).padStart(2, "0");
  });
  return `#${parts.join("")}`;
}

/** Keep something that others refer to, once. */
function define(make) {
  let at = definitions.findIndex((known) => known === make);
  if (at < 0) at = definitions.push(make) - 1;
  return `url(#d${at})`;
}

/** From one color to another, downwards or to the right. */
const fade = (from, to, isAcross = false) => define(
  `<linearGradient id="?" x2="${isAcross ? 1 : 0}" y2="${isAcross ? 0 : 1}"><stop stop-color="${from}"/>`
  + `<stop offset="1" stop-color="${to}"/></linearGradient>`,
);
const lit = (color, by = 0.16) => fade(shade(color, by), shade(color, -by));
const litAcross = (color) => fade(shade(color, 0.3), shade(color, -0.35), true);

/** Cloth or wire mesh, from two colors. */
function weave([one, other], size) {
  const half = size / 2;
  return define(`<pattern id="?" width="${size}" height="${size}" patternUnits="userSpaceOnUse">`
    + `<rect width="${size}" height="${size}" fill="${one}"/>`
    + `<path d="M0 0h${half}v${half}H0zM${half} ${half}h${half}v${half}h-${half}z" fill="${other}"/></pattern>`);
}
const mesh = (color) => weave([color, shade(color, -0.35)], 5);

/** A box with a shadow, and light on its edge. */
const box = (x, y, width, height, round, color) =>
  rect(x + 3, y + 6, width, height, round, "#000", 'opacity=".35"')
  + rect(x, y, width, height, round, lit(color))
  + rect(x + 1.5, y + 1.5, width - 3, height - 3, round - 1, "none",
    'stroke="#fff" stroke-opacity=".22" stroke-width="1.5"');

function knob(x, y, radius, { knob: color = BLACK, cap }, turn) {
  const angle = (turn - 90) * Math.PI / 180;
  const along = (far) => `${short(x + Math.cos(angle) * far)} ${short(y + Math.sin(angle) * far)}`;
  return circle(x, y + radius * 0.16, radius * 1.08, "#000", 'opacity=".35"')
    + circle(x, y, radius, lit(color, 0.22))
    + circle(x, y, radius * 0.7, lit(cap ?? shade(color, 0.1), 0.2))
    + `<path d="M${along(radius * 0.25)}L${along(radius * 0.92)}" stroke="${cap ? "#222" : "#fff"}" `
    + `stroke-width="${short(Math.max(1.4, radius * 0.16))}" stroke-linecap="round"/>`;
}

/** Knobs, evenly between two places. `skip` has the next row point another way. */
const knobs = (count, from, to, y, radius, look, skip = 0) => each(count, (i) => knob(
  count === 1 ? (from + to) / 2 : from + (to - from) * i / (count - 1), y, radius, look, TURNS[(i + skip) % 12],
));

const lamp = (x, y, color = LIGHT) =>
  circle(x, y, 7, color, 'opacity=".25"') + circle(x, y, 3.8, color) + circle(x - 1, y - 1.2, 1.3, "#fff");
const footswitch = (x, y) =>
  circle(x, y + 2, 16, "#000", 'opacity=".3"') + circle(x, y, 15, lit("#9a9da1", 0.3))
  + circle(x, y, 11, lit("#d5d8db", 0.3)) + circle(x - 2.7, y - 3.3, 5, "#fff", 'opacity=".5"');
const toggle = (x, y) =>
  circle(x, y, 7, lit("#8f9296", 0.3)) + rect(x - 2.5, y - 14, 5, 15, 2.5, lit("#d9dbde", 0.2));
const handle = (y, width) =>
  `<path d="M${MIDDLE - width / 2} ${y + 2}q0-15 14-15h${width - 28}q14 0 14 15" fill="none" stroke="#2a2a2c" `
  + 'stroke-width="8"/>';
/** What protects the corners of an amp. */
const corners = (x, y, width, height) => [[x, y], [x + width - 14, y], [x, y + height - 14],
  [x + width - 14, y + height - 14]].map(([a, b]) => rect(a, b, 14, 14, 5, lit("#3a3b3e", 0.3))).join("");
const edge = (color) => (color ? `stroke="${color}" stroke-width="3"` : "");

/* ---------- The kinds of gear ---------- */

const KINDS = {
  /** `rows` has how many knobs are in each row, or a pair with how far from the sides they begin. */
  pedal({
    color, width = 150, height = 230, rows = [2], radius = 15, stomps = 1, light = LIGHT, toggles = 0, sliders = 0,
    ...look
  }) {
    const x = MIDDLE - width / 2;
    const y = HEIGHT / 2 - height / 2;
    const jack = (at) => rect(at, y + height * 0.3, 9, 17, 2, lit("#8f9296", 0.3));
    let drawn = jack(x - 8) + jack(x + width - 1) + box(x, y, width, height, 9, color);
    drawn += each(sliders, (i) => {
      const at = x + 18 + (width - 36) / (sliders - 1) * i;
      const high = y + 62 + 28 * Math.sin(i * 1.15);
      return rect(at - 1.6, y + 24, 3.2, 84, 1.6, "#0b0b0c") + rect(at - 5, high, 10, 13, 2, lit("#e8e8ea", 0.1))
        + rect(at - 5, high + 5.5, 10, 2, 0, "#333");
    });
    let top = y + 34;
    rows.forEach((row, i) => {
      const [count, side = 28] = [row].flat();
      drawn += knobs(count, x + side, x + width - side, top, radius, look, i * 3);
      top += radius * 2.6;
    });
    drawn += each(toggles, (i) => toggle(MIDDLE + (i - (toggles - 1) / 2) * 34, top - 6));
    return drawn + each(stomps, (i) => {
      const at = MIDDLE + (i - (stomps - 1) / 2) * width * 0.5;
      return footswitch(at, y + height - 34) + (light ? lamp(at, y + height - 70, light) : "");
    });
  },

  wah({ color, tread = "#141416" }) {
    const shape = "M98 276h134l12-214q0-14-14-14H100q-14 0-14 14z";
    return `<path d="${shape}" fill="#000" opacity=".35" transform="translate(4 6)"/>`
      + `<path d="${shape}" fill="${lit(color)}" stroke="#fff" stroke-opacity=".2" stroke-width="1.5"/>`
      + rect(108, 34, 114, 206, 12, lit(tread, 0.3))
      + each(15, (i) => rect(117, 48 + i * 12.4, 96, 5, 2.5, shade(tread, 0.16)));
  },

  /** `isHigh` has the panel above the cloth. */
  head({
    color, panel, isHigh = false, count, rows = 1, cloth = "#2b2c2f", piping, width = 300, height = 124, light,
    ...look
  }) {
    const x = MIDDLE - width / 2;
    const y = 158 - height / 2;
    const tall = height * (rows > 1 ? 0.42 : 0.3);
    const top = isHigh ? y + 12 : y + height - tall - 12;
    const radius = rows > 1 ? 7.5 : Math.min(11, (width - 60) / count / 2.5);
    return handle(y, 96) + box(x, y, width, height, 9, color) + corners(x, y, width, height)
      + rect(x + 14, isHigh ? y + 18 + tall : y + 12, width - 28, height - tall - 30, 3,
        weave([cloth, shade(cloth, 0.12)], 5), edge(piping))
      + rect(x + 14, top, width - 28, tall, 3, lit(panel, 0.08))
      + each(rows, (i) => knobs(count, x + 32, x + width - 56, top + tall * (i + 0.5) / rows, radius, look, i * 4))
      + lamp(x + width - 28, top + tall / 2, light)
      + rect(x + 26, y + height, 26, 6, 2, "#111") + rect(x + width - 52, y + height, 26, 6, 2, "#111");
  },

  /** Without a `panel` it has its knobs at the back. */
  combo({ color, panel, count, cloth, piping, speakers = 1, width = 250, height = 212, ...look }) {
    const x = MIDDLE - width / 2;
    const y = 156 - height / 2;
    const top = y + (panel ? 54 : 14);
    const tall = height - (panel ? 68 : 28);
    const radius = Math.min(11, (width - 90) / count / 2.3);
    return handle(y, 84) + box(x, y, width, height, 9, color)
      + rect(x + 14, top, width - 28, tall, 4, weave(cloth, 5), edge(piping))
      + each(speakers, (i) => circle(MIDDLE + (i - (speakers - 1) / 2) * width * 0.46, top + tall / 2,
        Math.min(tall * 0.42, width * 0.21), "#000", 'opacity=".16"'))
      + (panel ? rect(x + 14, y + 12, width - 28, 34, 3, lit(panel, 0.08))
        + knobs(count, x + 38, x + width - 58, y + 29, radius, look) + lamp(x + width - 30, y + 29) : "")
      + corners(x, y, width, height);
  },

  /** `speakers` is how many there are next to each other, and how many below each other. */
  cab({ color = "#1d1d1f", cloth, thread = 6, piping, speakers: [across, down], width = 226, height = 230 }) {
    const x = MIDDLE - width / 2;
    const y = 154 - height / 2;
    const [wide, tall] = [(width - 30) / across, (height - 30) / down];
    const radius = Math.min(wide, tall) * 0.43;
    return box(x, y, width, height, 9, color)
      + rect(x + 15, y + 15, width - 30, height - 30, 4, weave(cloth, thread), edge(piping))
      + each(across * down, (i) => {
        const [a, b] = [x + 15 + wide * (i % across + 0.5), y + 15 + tall * (Math.floor(i / across) + 0.5)];
        return circle(a, b, radius, "#000", 'opacity=".2"') + circle(a, b, radius * 0.36, "#000", 'opacity=".16"');
      })
      + corners(x, y, width, height);
  },

  /** A cabinet with speakers that turn, behind slats. */
  rotary({ color, width = 190, height = 240 }) {
    const x = MIDDLE - width / 2;
    const y = HEIGHT / 2 - height / 2;
    const slat = (i, j) => rect(x + 18, y + 20 + i * 72 + j * 9.5, width - 36, 5, 2, shade(color, 0.18));
    return box(x, y, width, height, 6, color)
      + each(3, (i) => rect(x + 16, y + 16 + i * 72, width - 32, 62, 3, "#141210") + each(6, (j) => slat(i, j)));
  },

  /** `units` is how high it is, as racks count it. */
  rack({ color = "#1d1d1f", units = 1, count, rows = 1, display, buttons = 0, meters = 0, ...look }) {
    const height = 58 * units;
    const y = HEIGHT / 2 - height / 2;
    const middle = HEIGHT / 2;
    const half = Math.ceil(buttons / 2);
    const left = 38 + (display ? 80 : 0) + meters * 58;
    const right = 284 - (buttons ? half * 16 + 14 : 12);
    return box(12, y, 306, height, 4, color)
      + [21, 309].map((x) => circle(x, y + 11, 3.6, "#0d0d0e") + circle(x, y + height - 11, 3.6, "#0d0d0e")).join("")
      + (display ? rect(38, middle - 14, 66, 28, 3, "#0a0a0b") + each(4, (i) => rect(46 + i * 13, middle - 7, 9, 14, 2,
        "none", `stroke="${display}" stroke-width="2.4"`)) : "")
      + each(meters, (i) => rect(38 + i * 58, middle - 17, 48, 34, 3, lit("#f0e6c4", 0.06))
        + `<path d="M${62 + i * 58} ${middle + 13}l-10-22" stroke="#333" stroke-width="1.8"/>`)
      + each(buttons, (i) => rect(278 - (half - 1 - i % half) * 16, middle - 15 + Math.floor(i / half) * 17, 12, 12, 2,
        lit("#c9ccd0", 0.15)))
      + each(rows, (i) => knobs(count, left + 12, right, y + height * (i + 0.5) / rows,
        Math.min(13, (right - left) / count / 2.5), look, i * 5))
      + lamp(294, middle);
  },

  /** `head`: `slim` as a pencil, `round` to hold in a hand, `flat` to speak into from the side, for a `drum`,
   *  or a `short` cylinder, for one as well. */
  microphone({ color, head, mesh: wire = "#8b8e92", ring = color }) {
    const net = mesh(wire);
    const gloss = fade("#ffffff44", "#00000055", true);
    if (head === "slim") {
      return rect(147, 92, 36, 168, 6, litAcross(color)) + rect(149, 34, 32, 60, 7, net)
        + rect(149, 34, 32, 60, 7, gloss) + rect(147, 90, 36, 7, 2, shade(color, 0.3))
        + rect(149, 46, 32, 3, 0, shade(color, -0.3)) + rect(149, 78, 32, 3, 0, shade(color, -0.3));
    }
    if (head === "round") {
      return `<path d="M141 118q0 80 10 146h28q10-66 10-146z" fill="${litAcross(color)}"/>`
        + `<ellipse cx="165" cy="82" rx="42" ry="46" fill="${net}"/>`
        + `<ellipse cx="165" cy="82" rx="42" ry="46" fill="${gloss}"/>` + rect(122, 88, 86, 10, 5, lit(ring, 0.3));
    }
    if (head === "drum") {
      return rect(140, 186, 50, 74, 8, litAcross("#3a3b3f"))
        + `<path d="M62 146q0 64 70 64h66q70 0 70-64z" fill="${lit(color, 0.25)}"/>`
        + `<path d="M62 134q0-78 103-78t103 78z" fill="${net}"/><path d="M62 134q0-78 103-78t103 78z" fill="${gloss}"/>`
        + rect(56, 130, 218, 18, 8, lit(ring, 0.3));
    }
    if (head === "short") {
      return rect(145, 226, 40, 36, 5, litAcross("#55575b")) + rect(107, 82, 116, 152, 12, litAcross(color))
        + `<path d="M109 76q0-38 56-38t56 38z" fill="${net}"/><path d="M109 76q0-38 56-38t56 38z" fill="${gloss}"/>`
        + rect(103, 72, 124, 16, 5, lit(ring, 0.3)) + rect(107, 206, 116, 4, 0, shade(color, -0.4));
    }
    return rect(146, 220, 38, 44, 5, litAcross("#55575b"))
      + `<path d="M126 158h78l-14 64h-50z" fill="${litAcross(color)}"/>` + rect(118, 40, 94, 110, 22, net)
      + rect(118, 40, 94, 110, 22, gloss) + rect(118, 146, 94, 16, 5, lit(ring, 0.3));
  },
};

/* ---------- The files ---------- */

/** One drawing, as the text of an SVG file. */
function draw({ kind, ...how }) {
  definitions = ['<radialGradient id="?" cy=".42" r=".75"><stop stop-color="#a9adb3"/>'
    + '<stop offset="1" stop-color="#6d7178"/></radialGradient>'];
  const drawn = rect(0, 0, WIDTH, HEIGHT, 14, "url(#d0)") + KINDS[kind](how);
  const defs = definitions.map((text, i) => text.replace('id="?"', `id="d${i}"`)).join("");
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${WIDTH} ${HEIGHT}"><defs>${defs}</defs>`
    + `${drawn}</svg>\n`;
}

const list = JSON.parse(readFileSync(new URL("drawings.json", FOLDER), "utf8"));
const wanted = new Map(list.map(({ file, draw: how }) => [file, draw(how)]));
const old = readdirSync(FOLDER).filter((file) => file.endsWith(".svg") && !wanted.has(file));
const wrong = [...wanted].filter(([file, text]) => {
  const place = new URL(file, FOLDER);
  return !existsSync(place) || readFileSync(place, "utf8").replaceAll("\r\n", "\n") !== text;
});
if (process.argv.includes("--check")) {
  const all = [...old, ...wrong.map(([file]) => file)];
  if (all.length) console.error(`Run node tools/draw-gear.mjs again, for ${all.join(", ")}`);
  process.exitCode = all.length ? 1 : 0;
} else {
  for (const file of old) rmSync(new URL(file, FOLDER));
  for (const [file, text] of wrong) writeFileSync(new URL(file, FOLDER), text);
  console.log(`${list.length} drawings, ${wrong.length} of them new or changed`);
}
