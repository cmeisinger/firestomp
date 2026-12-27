// Makes the drums in backing-tracks/ from nothing but sums: every drum is computed here, without any recording.
// It writes three WAV files to the folder it is given: node tools/make-backing-tracks.mjs FOLDER
// Those in backing-tracks/ were made into MP3 files afterwards, with what Windows has for it.

import { writeFileSync } from "node:fs";

const R = 48000, { PI, sin, exp, abs, tanh, floor, round, min, max } = Math;
let seed = 7;
const rnd = () => { seed = (seed + 0x6D2B79F5) | 0; let x = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x; return ((x ^ (x >>> 14)) >>> 0) / 4294967296; };
const gauss = () => Math.sqrt(-2 * Math.log(1 - rnd())) * Math.cos(2 * PI * rnd());
const make = (sec, f) => Float64Array.from({ length: floor(sec * R) }, (_, i) => f(i / R, i));
const norm = (x) => { let m = 0; for (const v of x) m = max(m, abs(v)); return x.map((v) => v / (m || 1)); };
/** Two filters of second order in a row, for each end of the band. */
function band(x, lo, hi) {
  let y = Float64Array.from(x);
  for (const [f, high] of [[lo, true], [lo, true], [hi, false], [hi, false]]) {
    if (!f) continue;
    const w = 2 * PI * min(f, R * .45) / R, c = Math.cos(w), al = sin(w) / 1.414, a0 = 1 + al;
    const b1 = (high ? -(1 + c) : 1 - c) / a0, b0 = abs(b1) / 2, a1 = -2 * c / a0, a2 = (1 - al) / a0;
    let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
    y = y.map((v) => { const o = b0 * v + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2; x2 = x1; x1 = v; y2 = y1; y1 = o;
      return o; });
  }
  return y;
}
const noise = (sec, lo, hi) => norm(band(make(sec, gauss), lo, hi));
/** A tone that falls from one pitch to another. */
function sweep(a, b, fall, sec) { let p = 0; return make(sec, (s) => {
  p += 2 * PI * (b + (a - b) * exp(-s / fall)) / R; return sin(p); }); }
const METAL = [317, 465, 611, 829, 1093, 1399, 1801, 2477, 3251, 4133, 5209, 6563];
/** Many tones that do not go together, as in a cymbal. */
function metal(sec, tune, lo, hi) {
  const f = METAL.map((k) => [k * tune * (1 + (rnd() - .5) * .008), rnd() * 6.28]);
  return norm(band(make(sec, (s) => f.reduce((sum, [k, p]) => sum + Math.sign(sin(2 * PI * k * s + p)), 0)), lo, hi));
}
const kick = (v) => { const body = sweep(150 + 40 * v, 52, .028, .42), click = noise(.42, 1500, 6000);
  return norm(make(.42, (s, i) => tanh(1.8 * body[i] * exp(-s / .13) + click[i] * exp(-s / .004) * .5 * v))); };
const snare = (v) => { const a = sweep(230, 186, .01, .4), b = sweep(370, 332, .01, .4);
  const w = noise(.4, 1400, 5000 + 6500 * v), n = noise(.4, 2500, 12000), d = v > .5 ? .085 : .045;
  return norm(make(.4, (s, i) => .75 * (a[i] * exp(-s / .07) + .55 * b[i] * exp(-s / .045)) + 1.1 * w[i] * exp(-s / d)
    + .5 * v * n[i] * exp(-s / .005))); };
const hat = (length) => () => { const sec = max(.09, length * 4), m = metal(sec, 1.35, 6500, 15000), n = noise(sec,
  7500, 15000);
  return norm(make(sec, (s, i) => (.55 * m[i] + .6 * n[i]) * (exp(-s / length) + .5 * exp(-s / .006)))); };
const ride = (bell) => () => { const m = metal(1.6, 1, 3500, 11000), n = noise(1.6, 5000, 12000), k = noise(1.6,
  3000, 12000);
  const ping = [[2890, .5, .16], [4210, .35, .1], [5530, .25, .06]], bells = [1130, 1710, 2590];
  return norm(make(1.6, (s, i) => { let x = 0; for (const [f, a,
    d] of ping) x += a * sin(2 * PI * f * s) * exp(-s / d);
    if (bell) { x *= .6; for (const f of bells) x += .5 * sin(2 * PI * f * s) * exp(-s / .35); }
    return x + .45 * (.5 * m[i] + .35 * n[i]) * exp(-s / .38) + .6 * k[i] * exp(-s / .003); })); };
const crash = () => { const m = metal(3, .83, 2200, 13000), n = noise(3, 2600, 13000);
  return norm(make(3, (s,
    i) => (.5 * m[i] + .8 * n[i]) * (exp(-s / .7) * (1 - .6 * exp(-s / .012)) + .5 * exp(-s / .06)))); };
const tom = (f) => () => { const a = sweep(f * 1.6, f, .035, .6), b = sweep(f * 2.4, f * 1.58, .03, .6),
  n = noise(.6, 1000, 6000);
  return norm(make(.6, (s, i) => a[i] * exp(-s / .17) + .3 * b[i] * exp(-s / .07) + .15 * n[i] * exp(-s / .006))); };
const stick = () => norm(make(.08,
  (s) => sin(2 * PI * 2350 * s) * exp(-s / .007) + .5 * sin(2 * PI * 3900 * s) * exp(-s / .004)));

// How it is made, how loud, where from left (-1) to right (1), and how much of the room it gets.
const KIT = { k: [kick, .95, 0, .05], s: [snare, .78, .06, .22], h: [hat(.028), .54, -.42, .06], p: [hat(.014), .36,
  -.42, .06],
  o: [hat(.17), .5, -.42, .08], m: [hat(.06), .55, -.42, .08], r: [ride(false), .5, .45, .08], b: [ride(true), .5,
    .45, .08],
  c: [crash, .68, -.55, .12], C: [crash, .6, .6, .12], 1: [tom(168), .72, -.25, .18], 2: [tom(122), .75, .15, .18],
  3: [tom(84), .8, .5, .18], t: [stick, .6, 0, .12] };
const cache = {};

/** One of four takes of each drum at each of twelve strengths, so that they do not sound like a machine. */
function hit(name, v) {
  const step = max(1, round(v * 12)), key = name + step;
  cache[key] ??= [0, 1, 2, 3].map(() => KIT[name][0](step / 12).map((x) => x * step / 12));
  return cache[key][floor(rnd() * 4)];
}
/** A song as it is put together, hit by hit. */
class Song {
  constructor(bpm, bars, loose, swing = (p) => p) {
    Object.assign(this, { beat: 60 / bpm, loose, swing, bar: 0, count: 0, open: null, grid: [] });
    const n = floor(R * (this.beat * 4 * (bars + 2) + 4));
    [this.dry, this.wet] = [0, 1].map(() => [new Float64Array(n), new Float64Array(n)]);
  }
  /** One hit, on this beat of the bar, not quite in time and not quite as loud as the last. */
  put(name, beat, v = 1, late = 0) {
    const whole = floor(beat + 1e-9),
      at = (this.bar * 4 + whole + this.swing(beat - whole)) * this.beat + late + gauss() * this.loose;
    const x = hit(name, min(1, max(.08, v * (1 + gauss() * .045)))), [, loud, pan, room] = KIT[name], i = max(0,
      floor(at * R));
    const sides = [Math.cos((pan + 1) * PI / 4), sin((pan + 1) * PI / 4)].map((g) => g * loud * 1.2);
    if ("hpom".includes(name) && this.open) { // the hi-hat stops ringing when it closes or is hit again
      const { from, x: old, sides: g } = this.open;
      for (let k = max(0, i - from); k < old.length; k += 1) {
        const gone = 1 - exp(-(k + from - i) / (R * .006));
        for (const c of [0, 1]) this.dry[c][from + k] -= old[k] * g[c] * gone;
      }
      this.open = null;
    }
    for (const c of [0, 1]) for (let k = 0; k < x.length; k += 1) {
      this.dry[c][i + k] += x[k] * sides[c]; this.wet[c][i + k] += x[k] * sides[c] * room;
    }
    if ("om".includes(name)) this.open = { from: i, x, sides };
    this.count += 1;
  }
  /** Several hits. */
  all(list) { for (const one of list) this.put(...one); }
  /** Four strokes with the sticks. */
  countIn() { for (let b = 0; b < 4; b += 1) this.put("t", b, b ? .75 : .9); this.bar += 1; }
  /** A small room: echoes that go round in four delays and mix, different on each side. */
  room(x, times) {
    const lines = times.map((ms) => new Float64Array(floor(ms * R / 1000))), at = lines.map(() => 0),
      low = lines.map(() => 0);
    return x.map((v) => {
      const o = lines.map((l, i) => { low[i] += .55 * (l[at[i]] - low[i]); return low[i]; }),
        half = (o[0] + o[1] + o[2] + o[3]) / 2;
      lines.forEach((l, i) => { l[at[i]] = v + (o[i] - half) * .74; at[i] = (at[i] + 1) % l.length; });
      return o[0] - o[1] + o[2] - o[3];
    });
  }
  /** Mix it, and write it as a WAV file. */
  save(file) {
    const end = floor(R * (this.bar * 4 * this.beat + 3.2)), fade = R * 1.5;
    const rooms = [[13.7, 19.3, 27.1, 33.9], [15.1, 21.7, 25.3, 36.1]];
    const mix = this.dry.map((d, c) => { const w = this.room(band(this.wet[c].subarray(0, end), 200, 9000), rooms[c]);
      return d.subarray(0, end).map((v, i) => tanh((v + .8 * w[i]) * 1.1)); });
    let peak = 0, sum = 0; for (const side of mix) for (const v of side) { peak = max(peak, abs(v)); sum += v * v; }
    const out = Buffer.alloc(44 + end * 4);
    out.write("RIFF"); out.writeUInt32LE(36 + end * 4, 4); out.write("WAVEfmt ", 8); out.writeUInt32LE(16, 16);
    out.writeUInt16LE(1, 20); out.writeUInt16LE(2, 22); out.writeUInt32LE(R, 24); out.writeUInt32LE(R * 4, 28);
    out.writeUInt16LE(4, 32); out.writeUInt16LE(16, 34); out.write("data", 36); out.writeUInt32LE(end * 4, 40);
    for (let i = 0; i < end; i += 1) for (const c of [0, 1]) {
      const g = i > end - fade ? ((end - i) / fade) ** 2 : 1;
      out.writeInt16LE(round(mix[c][i] / peak * .89 * g * 32767), 44 + i * 4 + c * 2);
    }
    writeFileSync(file, out);
    const loud = 10 * Math.log10(sum / end / 2 / peak / peak) - 1;
    console.log(`${file}: ${(end / R).toFixed(1)} s, ${loud.toFixed(1)} dB average, ${this.count} hits`);
  }
}
const T = 2 / 3, H = 1 / 3;
/** A shuffle in 12 bars, six times. The hi-hat has the first and the third triplet of each beat. */
function blues(file) {
  const s = new Song(92, 73, .005); s.countIn();
  const fills = [[["s", 2, .7], ["s", 2 + H, .5], ["s", 2 + T, .75], ["1", 3, .8], ["2", 3 + H, .8], ["3", 3 + T,
    .9]],
    [["s", 2, .85], ["s", 2 + T, .6], ["s", 3, .9], ["s", 3 + H, .65], ["s", 3 + T, .95]],
    [["1", 2, .8], ["1", 2 + H, .6], ["2", 2 + T, .8], ["2", 3, .75], ["3", 3 + H, .8], ["s", 3 + T, .95]]];
  for (let chorus = 0; chorus < 6; chorus += 1) for (let bar = 0; bar < 12; bar += 1, s.bar += 1) {
    const onRide = [2, 3, 5].includes(chorus), last = bar === 11, top = onRide ? "r" : "h";
    if (!bar) s.put("c", 0, .85);
    for (let b = 0; b < (last ? 2 : 4); b += 1) {
      if (bar || b) s.put(top, b, b % 2 ? .85 : .7);
      s.put(!onRide && bar % 4 === 3 && b === 1 && !last ? "o" : top, b + T, .5);
    }
    if (onRide) { s.put("p", 1, .6); if (!last) s.put("p", 3, .6); }
    s.put("k", 0, .95); s.put("s", 1, .9, .006);
    if (bar % 2) s.put("k", 1 + T, .6);
    if (last) { s.all(fills[chorus % 3]); s.put("k", 2, .8); s.put("k", 3, .8); continue; }
    s.put("k", 2, .85); s.put("s", 3, .93, .006);
    if (bar % 4 === 2) s.put("k", 3 + T, .6);
    for (const at of [T, 2 + T]) if (rnd() < .55) s.put("s", at, .21);
  }
  s.all([["c", 0, .95], ["C", 0, .8], ["k", 0, 1]]); s.save(file);
}

/** Straight eighths: 8 bars with the hi-hat closed, 8 with it half open, and twice a part on the toms. */
function rock(file) {
  const s = new Song(120, 97, .0035); s.countIn();
  const kicks = { verse: [[0, 2, 2.5], [0, 1.5, 2.5]], chorus: [[0, .5, 2, 2.5], [0, 1.5, 2, 3.5]] };
  kicks.toms = kicks.verse;
  const fills = [[["s", 3, .8], ["s", 3.25, .7], ["1", 3.5, .85], ["3", 3.75, .95]],
    [["s", 2, .8], ["s", 2.25, .65], ["s", 2.5, .8], ["s", 2.75, .7], ["1", 3, .85], ["1", 3.25, .75], ["2", 3.5,
      .9], ["3", 3.75, .95]],
    [["s", 2, .9], ["1", 2.5, .85], ["1", 2.75, .8], ["s", 3, .9], ["3", 3.5, .9], ["3", 3.75, .85]]];
  const half = ["verse", "chorus", "verse", "chorus", "toms", "chorus"];
  [...half, ...half].forEach((part, n) => { for (let bar = 0; bar < 8; bar += 1, s.bar += 1) {
    const fill = bar === 7 ? fills[(n + 1) % 3] : [], stop = fill[0]?.[1] ?? 4;
    if (!bar) s.put(n % 2 ? "c" : "C", 0, .95);
    if (part === "chorus" && bar === 4) s.put("C", 0, .85);
    for (let e = 0; e / 2 < stop; e += 1) {
      const strong = e % 2 === 0;
      if (part === "toms") s.put(e % 4 ? "3" : "2", e / 2, strong ? .75 : .5);
      else if (part === "chorus") s.put("m", e / 2, strong ? .95 : .7);
      else if (bar % 4 === 3 && e === 7) s.put("o", 3.5, .8);
      else if (bar || e) s.put("h", e / 2, strong ? .85 : .55);
    }
    for (const at of kicks[part][bar % 2]) if (at < stop || at % 1 === 0) s.put("k", at, at % 1 ? .82 : .95);
    for (const at of [1, 3]) if (at < stop) s.put("s", at, .97);
    s.all(fill);
  } });
  s.all([["c", 0, 1], ["C", 0, .9], ["k", 0, 1], ["s", 0, .8]]); s.save(file);
}

/** Sixteenths a little swung, with soft strokes on the snare between the loud ones. */
function funk(file) {
  const s = new Song(100, 81, .003, (p) => p + (round(p * 4) % 2 ? .028 : 0)); s.countIn();
  const K = { a: [[0, .5, 2.5, 3.75], [0, .75, 2.25, 2.5]], b: [[0, 1.75, 2.5], [.5, 1.75, 2.5, 3.5]], stop: [[0,
    .75, 2.5], [0, 1.5, 2.75, 3.5]] };
  const G = { a: [[1.75, 2.25, 3.25], [1.25, 1.75, 3.5]], b: [[.75, 1.25, 2.25, 3.75], [1.25, 2.25, 3.25]],
    stop: [[.5, 1.75, 2.25, 3.25, 3.75], [.75, 1.25, 1.75, 2.25, 3.25]] };
  const fills = [[["s", 3, .95], ["s", 3.25, .35], ["s", 3.5, .8], ["s", 3.75, .9]], [["s", 3, .9], ["1", 3.25, .7],
    ["k", 3.5, .9], ["2", 3.75, .85]],
    [["k", 3, .9], ["s", 3.25, .9], ["s", 3.5, .4], ["s", 3.75, .95]]];
  ["a", "a", "b", "a", "stop", "b", "a", "b", "stop", "a"].forEach((part, n) => { for (let bar = 0; bar < 8;
    bar += 1, s.bar += 1) {
    const last = bar === 7, stop = last ? 3 : 4;
    if (!bar) s.put("c", 0, .85);
    for (let q = bar ? 0 : 1; q / 4 < stop; q += 1) {
      const at = q / 4;
      if (part === "b") { if (q % 4 === 2) s.put("b", at, .85); else if (q % 4 === 0) { s.put("r", at, .55);
        s.put("p", at, .4); } }
      else if (bar % 2 && q === 14) s.put("o", at, .85);
      else if (part !== "stop" || q % 2 === 0) s.put("h", at, [.9, .38, .68, .42][q % 4]);
    }
    for (const at of K[part][bar % 2]) if (at < stop) s.put("k", at, [0, 2.5].includes(at) ? .95 : .78);
    s.put("s", 1, .97);
    if (!last) s.put("s", 3, .97);
    for (const at of G[part][bar % 2]) if (at < stop) s.put("s", at, .22);
    if (last) s.all(fills[n % 3]);
  } });
  s.all([["c", 0, .95], ["k", 0, 1]]); s.save(file);
}

const folder = process.argv[2];
if (!folder) throw new Error("Which folder? node tools/make-backing-tracks.mjs FOLDER");
const songs = [[blues, "Blues drums, shuffle 92 bpm"], [rock, "Rock drums, 120 bpm"], [funk, "Funk drums, 100 bpm"]];
for (const [play, name] of songs) {
  // Each comes out the same every time, whatever was made before it.
  seed = 7;
  for (const key of Object.keys(cache)) delete cache[key];
  play(`${folder}/${name}.wav`);
}
