/* Adding blocks offline, or changing them for others, the way the pedal does it. Only where edits stay on the phone. */

let newBlocks = null; // what the server says each block is like when it was just added, by the pedal's numbers
const ways = new Map(); // how the pedal writes the knobs of each model, by its id, and the range that this is for
let isToldOfPower = false; // once is enough

const COLUMNS = 8; // how many places a path has
const MOST_BLOCKS = 8; // in one preset, with an amp and its cab as one
const APART = 2; // what the positions of two places differ by in a backup
const FIRST_NEW = 100; // the lowest id of a new block: those of the pedal's own are lower, or belong to a cab
const ITS_CAB = 1000; // what the id of a cab is more than that of its amp

/** Fetch what blocks are like, once. An older server does not know, and a copy may not have it. */
async function loadNewBlocks() {
  if (!keeper || newBlocks) return;
  const found = await ask("/new-blocks");
  newBlocks = found?.format === 1 ? found.blocks : null;
  // A server that is a little older says nothing of it.
  for (const { block, ways: places = [] } of Object.values(newBlocks ?? {})) {
    ways.set(block.model, new Map(block.params.map(({ id, min, max }, i) =>
      [id, { min, max, ...found.ways?.[places[i]] }])));
  }
}

/** A number with so many decimals. What is exactly between two goes to the even one, as on the server. */
function withDecimals(value, decimals) {
  const scaled = value * 10 ** decimals;
  const isBetween = scaled % 1 === 0.5 && Math.floor(scaled) % 2 === 0;
  return (isBetween ? Math.floor(scaled) / 10 ** decimals : value).toFixed(decimals);
}

/** A number with up to two decimals, or none if they say nothing. */
const shortened = (value) => (value < 0 ? "-" : "") + Number(withDecimals(Math.abs(value), 2));

/** A number in a pattern such as `%+.1f dB` or `%03d`. */
function inPattern(pattern, value) {
  const found = /%(?:%|(\+?)(0?)(\d*)(?:\.(\d+))?([fd]))/g;
  return pattern.replace(found, (all, plus, zero, width, decimals, kind) => {
    if (!kind) return "%";
    const size = Math.abs(value);
    const digits = kind === "d" ? String(Math.round(size)) : withDecimals(size, Number(decimals ?? 0));
    const sign = value < 0 && !(kind === "d" && digits === "0") ? "-" : plus;
    const room = Number(width) - sign.length;
    return zero ? sign + digits.padStart(room, "0") : (sign + digits).padStart(Number(width));
  });
}

/** A value as the pedal writes it, without asking the server. `null` if the page does not know how. The server counts
    with fewer digits than a browser, so this does, too. */
function writtenHere({ model }, { id, min, max, options }, value) {
  const way = ways.get(model)?.get(id);
  // The placeholder presets have knobs of their own, from 0 to 10.
  if (options.length || way?.min !== min || way.max !== max) return null;
  if (way.words) return way.words[Math.round(value - way.first)] ?? null;
  if (!way.pieces) return null;
  const { fround } = Math;
  const number = fround(fround(fround(value) * fround(way.factor)) + way.plus);
  const isIn = ({ from = -Infinity, below = Infinity }) => number >= fround(from) && number < fround(below);
  const { factor = 1, pattern } = way.pieces.find(isIn) ?? {};
  const shown = fround(number * fround(factor));
  return pattern === undefined ? shortened(shown) : inPattern(pattern, shown);
}

/** Write from where to where something moves a knob, as far as it is not written yet. */
function writeEnds(travel, block, param) {
  travel.min_text ??= writtenHere(block, param, travel.min);
  travel.max_text ??= writtenHere(block, param, travel.max);
}

/** Write all values of a preset that was kept when the page did not know how yet. */
function writeKnobs({ blocks, assignments = [] }) {
  for (const block of blocks) for (const param of block.params) param.text ??= writtenHere(block, param, param.value);
  for (const { block: id, param: knob, travel } of assignments.filter((a) => a.travel)) {
    const block = blocks.find((b) => b.id === id);
    const param = block?.params.find((p) => p.id === knob);
    if (param) writeEnds(travel, block, param);
  }
}

/** Whether blocks can be added and changed offline. */
const canBuild = () => Boolean(newBlocks) && keepsEdits() && !offline.playing.is_damaged;

/** The middle of each run of free places, which leaves room for more on both sides. */
function middles(places, isFree) {
  const runs = [[]];
  for (const place of places) {
    if (isFree(place)) runs.at(-1).push(place);
    else runs.push([]);
  }
  return runs.filter((run) => run.length).map((run) => run[Math.floor((run.length - 1) / 2)]);
}

/** Where the two paths part and meet again, if there is anything on the second. */
const forkIn = ({ blocks, fork }) => (blocks.some((b) => b.lane > 0) ? fork : null);

/** Runs of places with no path parting or joining in between: the path, the first place, and the one after the last. */
function stretchesOf(preset) {
  const end = COLUMNS * APART;
  const fork = forkIn(preset);
  if (!fork) return [[0, 0, end]];
  const { split, join } = fork;
  return [[0, 0, split], [0, split, join], [1, split, join], [0, join, end]];
}

/** The ids that a new block cannot have. With that of one that was removed, the server would take it for that one. */
function usedIds({ blocks }) {
  const edit = offline.bases[offline.preset];
  const before = [edit.base, originalOf(edit), offline.stored[offline.preset]];
  return new Set([blocks, ...before.map((preset) => preset?.blocks ?? [])].flat().map((b) => b.id));
}

/** Where a block can be added. Where a second path begins or ends, a gap is two, as its sides sound different. */
function freePlaces(preset) {
  const { blocks } = preset;
  const whole = blocks.filter((b) => b.part_of === null);
  if (!canBuild() || whole.length >= MOST_BLOCKS) return [];
  const ids = usedIds(preset);
  return stretchesOf(preset).flatMap(([lane, from, to]) => {
    const columns = Array.from({ length: (to - from) / APART }, (_, i) => from + i * APART);
    const isTaken = (position, inLane) => whole.some((b) => b.position === position && (b.lane === lane) === inLane);
    // A column has room for one block, on either path.
    const open = columns.filter((position) => !isTaken(position, false));
    return middles(open, (position) => !isTaken(position, true)).map((position) => {
      let id = FIRST_NEW;
      while (ids.has(id) || ids.has(id + ITS_CAB)) id++;
      ids.add(id);
      return { id, lane, position };
    });
  });
}

/** A new block of this number, and what the pedal gives it. */
function newBlock(number, place) {
  const { block, is_on: isOn, assignments } = structuredClone(newBlocks[number]);
  Object.assign(block, place, { enabled: isOn });
  return { block, isOn, assignments: assignments.map((a) => ({ ...a, block: block.id })) };
}

/** The cab of this number for an amp. */
const newCab = (number, { id, lane, position }) =>
  newBlock(number, { id: id + ITS_CAB, part_of: id, lane, position: position + 1 }).block;

/** Put blocks after those that are there, or `at` a place among them, each on or off as `isOn` says for a snapshot. */
function putIn(added, isOn, at = offline.playing.blocks.length) {
  offline.playing.blocks.splice(at, 0, ...added);
  for (const { enabled } of offline.playing.snapshots) enabled.splice(at, 0, ...added.map(() => isOn(enabled)));
}

/** Take out the blocks that go, and what was assigned to them. */
function takeOut(goes) {
  const { playing } = offline;
  const staying = playing.blocks.map((b) => !goes(b));
  for (const snapshot of playing.snapshots) snapshot.enabled = snapshot.enabled.filter((_, i) => staying[i]);
  playing.blocks = playing.blocks.filter((_, i) => staying[i]);
  playing.assignments = playing.assignments.filter((a) => playing.blocks.some((b) => b.id === a.block));
}

/** Add a block in a free place. `first` is the block to put it before, if that is wanted. */
function addOffline({ spot, before: first, model, cab }) {
  const place = freePlaces(offline.playing).find((free) => free.id === spot);
  const { block, isOn, assignments } = newBlock(model, { ...place, part_of: null });
  putIn([block, ...cab === null ? [] : [newCab(cab, block)]], () => isOn);
  offline.playing.assignments.push(...assignments);
  if (first !== undefined) moveOffline(spot, first);
}

/** Turn knobs to where those of the same name were. Only where they go from and to the same values. */
function turnLike(block, before, isWanted = () => true) {
  const rangeOf = ({ name, min, max, options }) => JSON.stringify([name, min, max, options]);
  for (const param of block.params.filter(isWanted)) {
    const old = before.find((p) => rangeOf(p) === rangeOf(param));
    if (old && old.value !== param.value) {
      Object.assign(param, { value: old.value, text: writtenHere(block, param, old.value) });
    }
  }
}

/** Put another model in the place of a block. What switches it stays, as do its knobs if they are to be kept. */
function changeOffline({ block: id, model, cab, keep, step }) {
  const { playing, snapshot, replaced } = offline;
  const partsNow = () => playing.blocks.filter((b) => isPartOf(b, id));
  const was = partsNow();
  const at = placeOf(id);
  const { lane, position } = was[0];
  const { block } = newBlock(model, { id, part_of: null, lane, position });
  const parts = [block, ...cab === null ? [] : [newCab(cab, block)]];
  const isSame = (one, other) => one.length === other.length
    && one[0].id === other[0].id && one[0].name === other[0].name;
  // With the arrows, an amp that was here already comes back as it was left, and one that is off stays off.
  const left = step && replaced.find((r) => isSame(r, parts));
  // While one is tried after another, only the one that somebody began with.
  if (!offline.isMore) offline.replaced = [...replaced.filter((r) => !isSame(r, was)), structuredClone(was)];
  if (left) {
    for (const part of parts) turnLike(part, left.find((p) => p.name === part.name)?.params ?? []);
  } else if (keep) {
    // With the arrows from where somebody began, as not every amp on the way has all of the knobs.
    const from = step ? offline.before.at(-1).playing.blocks.find((b) => b.id === id) : was[0];
    turnLike(block, from.params, ({ name }) => name !== "Master"); // it can get loud
  }
  takeOut((b) => b.part_of === id);
  playing.blocks[at] = block;
  if (!step) playing.snapshots[snapshot].enabled[at] = true;
  playing.assignments = playing.assignments.filter((a) => a.block !== id || a.param === null);
  putIn(parts.slice(1), (enabled) => enabled[at], at + 1);
}

/** Whether the arrows are back at the amp they began with, so that all is as it was before them. */
function isBackAtFirst({ block: id, model, step }) {
  const began = step && offline.before.at(-1).playing.blocks.find((b) => b.id === id);
  return Boolean(began) && began.name === newBlocks[model].block.name;
}

/** What nobody knows before a preset is on the pedal. */
const POWER = "Your pedal may not have enough processing power for all blocks in this preset. This phone cannot tell.";

/** Whether there is at most one block, which every pedal has the power for. */
const isOneBlock = ({ blocks }) => blocks.filter((b) => b.part_of === null).length < 2;

/** Say once what nobody knows, as soon as there is more than one block. */
function tellOfPower() {
  if (isToldOfPower || isOneBlock(offline.playing)) return;
  isToldOfPower = true;
  say(POWER, true);
}

/** The same for the question before saving, if the preset has a block that it did not have before. */
function powerInWords() {
  const { playing, stored, preset } = offline;
  const before = stored[preset].blocks.map((b) => b.name);
  const hasMore = playing.blocks.some(({ name }) => {
    const at = before.indexOf(name);
    if (at >= 0) before.splice(at, 1);
    return at < 0;
  });
  return hasMore && !isOneBlock(playing) ? ` ${POWER}` : "";
}
