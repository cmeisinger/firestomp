/* Browsing without the pedal, with a copy of its presets that takes changes. edits.js keeps them, where it can. */

// Both are fetched at the start, as the server may be gone when they are needed.
let placeholder = null;
let isFetching = false; // the placeholder, so that it is not done twice
let own = null; // the presets of the newest backup, if there is one
let latestBackup; // when the server last said the newest one was made
let offline = null; // the pretend pedal, while there is one

/** Fetch all that is needed offline, with its pictures. */
async function loadPlaceholder() {
  if (isFetching) return;
  isFetching = true;
  placeholder = await ask("/placeholder");
  isFetching = false;
  if (!placeholder) return;
  await Promise.all([loadOwn(), loadNewBlocks()]);
  if (!own) loadPictures(placeholder);
  $("go-offline").disabled = false;
}

/** Fetch the presets of the newest backup. Without an answer, those from before are still the last known. */
async function loadOwn() {
  own = await ask("/own-presets") ?? own;
  if (own) {
    loadPictures(own);
    addFingerprints();
    forgetSent();
  }
  tellOffline();
}

/** Say on the start page what Offline has. */
function tellOffline() {
  write("offline-shows", own
    ? `Offline shows your presets as they were backed up on ${dayOf(own.taken)}.${editedInWords()}`
    : "Offline shows placeholder presets, to look around without the pedal.");
  drawOpenSending();
}

/** Fetch them again if there is a newer backup. */
function followBackups(latest = null) {
  if (latest && latestBackup !== undefined && latest !== latestBackup) loadOwn();
  latestBackup = latest;
}

/** Such as `Dec 28, 2026`. */
const dayOf = (seconds) => new Date(seconds * 1000).toLocaleDateString([], { dateStyle: "medium" });

/** Fetch the pictures of all their blocks, for when the server is gone. */
function loadPictures({ stored }) {
  const files = stored.flatMap((p) => p.blocks).flatMap(({ picture, drawing }) => [picture, drawing]);
  for (const file of new Set(files.filter(Boolean))) new Image().src = addressOf(file);
}

/** Show another pedal, or the same one after another. */
function swap(...messages) {
  openIn = awaited = null;
  for (const message of messages) show(message);
}

$("go-offline").onclick = () => {
  // What is changed now would count as sent, though the pedal gets what was there before.
  if (isSending) {
    $("sending").showModal();
    return;
  }
  const { stored, presets: listed } = own ?? placeholder;
  offline = { stored: structuredClone(stored), epoch: 0, isOwn: Boolean(own), from: own?.taken };
  if (keepsEdits()) bringEdits();
  else play(0);
  const { starred, noted: written } = ownMarks(listed);
  const now = listed.map((entry) => (keepsEdits() && entry.index in kept.slots ? entryNow(entry) : entry));
  swap({ type: "presets", presets: now }, { type: "favorites", presets: starred },
    { type: "notes", notes: written }, offlineState());
  drawTracks();
  drawIdeas();
  toApp();
  if (!keepsEdits()) tellHidden();
};

/** The stars and notes of the listed presets, as far as each is still in the slot that it was backed up from. */
function ownMarks(listed) {
  if (!offline.isOwn) return { starred: [], noted: {} };
  const now = heard.presets?.presets ?? [];
  const isThere = (index) => !now[index] || now[index].name === listed[index]?.name;
  const written = Object.entries(heard.notes?.notes ?? {}).filter(([index]) => isThere(Number(index)));
  return { starred: (heard.favorites?.presets ?? []).filter(isThere), noted: Object.fromEntries(written) };
}

/** What the bar says about the presets offline. */
function offlineInWords() {
  if (keepsEdits() && takesEdits && isConnected() && pendingEdits().length) {
    return "Offline. Your pedal is here, but not your changes.";
  }
  if (keepsEdits()) return "Offline. Changes are not on your pedal.";
  if (isConnected()) return offline?.isOwn ? "Offline copy. Pedal connected." : "Offline. Your pedal is connected.";
  if (offline?.isOwn) return `Offline: your copy from ${dayOf(offline.from)}`;
  return keeper ? "Offline: placeholder presets. Changes are not kept." : "Offline: placeholder presets";
}

// The page leaves as much room as the bar takes, which depends on the phone's letters.
new ResizeObserver(() => {
  const height = $("offline").offsetHeight;
  if (height) document.body.style.setProperty("--offline-bar", `${height}px`);
}).observe($("offline"));

/** Go back to choose between the pedal and the placeholder. */
$("leave-offline").onclick = $("to-start").onclick = () => {
  soundFirst();
  if (!offline) {
    toStart();
    return;
  }
  keepNow();
  offline = null;
  hasAskedToSend = false;
  forgetSent();
  tellOffline();
  toStart();
  state = null;
  presets = [];
  swap(...Object.values(heard).filter(Boolean));
};

/** Load one of the pretend pedal's presets. */
function play(preset) {
  const playing = structuredClone(offline.stored[preset]);
  // Counts down, so that it is never mistaken for one the server counted.
  Object.assign(offline, {
    preset, playing, snapshot: playing.snapshot ?? 0, edited: false, epoch: offline.epoch - 1,
    before: [], after: [], turned: null,
    aside: null, replaced: [],
  });
  fillWords();
}

/** One of the pretend pedal's presets, as the server would describe it. */
function describe(preset, snapshot) {
  const { tempo, snapshots, assignments, footswitches, blocks } = preset;
  const { enabled } = snapshots[snapshot];
  const isUsed = ({ number }) => assignments
    .some(({ controller }) => controller.kind === "footswitch" && controller.number === number);
  return {
    tempo, fork: forkIn(preset), snapshot, assignments, snapshots: snapshots.map((s) => s.name),
    footswitches: footswitches.filter(isUsed), blocks: blocks.map((block, i) => ({ ...block, enabled: enabled[i] })),
  };
}

/** Whether the pretend preset that is playing is not as it is stored. */
function isChangedOffline() {
  const both = [offline.playing, offline.stored[offline.preset]];
  // What an app kept can have its parts in another order.
  if (keepsEdits()) return !isSamePreset(...both);
  // How a knob is written is no change.
  const [playing, stored] = both.map((p) => JSON.stringify({ ...p, blocks: p.blocks.map(withWords) }));
  return playing !== stored;
}

/** The saved version offline, with what is different in the snapshots that do not play now. */
function savedOffline() {
  const { playing, stored, preset, snapshot } = offline;
  const saved = stored[preset];
  const ids = (blocks) => blocks.map((b) => `${b.id} ${b.name}`).join();
  const isAlike = ids(playing.blocks) === ids(saved.blocks);
  const elsewhere = playing.snapshots.flatMap(({ enabled }, index) => {
    if (index === snapshot || !isAlike) return [];
    const switched = playing.blocks.flatMap(({ id, part_of: owner }, i) =>
      (owner === null && enabled[i] !== saved.snapshots[index].enabled[i] ? [[id, enabled[i]]] : []));
    return switched.length ? [{ snapshot: index, switched, has_more: false }] : [];
  });
  return { ...describe(saved, snapshot), elsewhere };
}

/** The pretend pedal, as the server would describe it. */
function offlineState() {
  const { playing, preset, snapshot, edited, epoch } = offline;
  return {
    ...placeholder.state, type: "state", preset, edited, epoch, ...describe(playing, snapshot),
    spots: freePlaces(playing),
    comparing: Boolean(offline.aside), can_undo: offline.before.length > 0, can_redo: offline.after.length > 0,
  };
}

/** What the list says of a slot, with what it holds now. */
function entryNow(entry) {
  const { name, blocks, is_damaged } = offline.stored[entry.index];
  return { ...entry, name, unused: name.trim() === "New Preset" && !blocks.length && !is_damaged };
}

/** List what the slots hold now. */
const listOffline = () => show({ type: "presets", presets: presets.map(entryNow) });

/** What the pedal does for each command, done to the copy. */
const PRETEND = {
  set_favorite({ index, starred }) {
    const others = [...favorites].filter((other) => other !== index);
    show({ type: "favorites", presets: starred ? [...others, index] : others });
  },
  set_note({ index, note }) {
    const { [index]: _, ...others } = notes;
    show({ type: "notes", notes: note ? { ...others, [index]: note } : others });
  },
  rename({ name }) {
    for (const version of [offline.stored[offline.preset], offline.playing, offline.aside]) {
      if (version) version.name = name;
    }
    listOffline();
  },
  rename_snapshot({ index, name }) {
    offline.playing.snapshots[index].name = name;
    offline.edited = true;
  },
  copy_snapshot({ from, to }) {
    const { snapshots } = offline.playing;
    snapshots[to].enabled = [...snapshots[from].enabled];
    offline.edited = true;
  },
  delete_preset({ index }) {
    // What an empty slot has is only known from another one.
    const blank = presets.find(isNew);
    if (!blank) return say("Nothing was deleted. Offline, this needs another slot that is empty.");
    offline.stored[index] = structuredClone(offline.stored[blank.index]);
    noteOrigin(index);
    listOffline();
    if (index === offline.preset) play(index);
  },
  move_preset(going) {
    const places = presets.map((p) => p.index);
    const before = [...offline.stored];
    for (const index of places) offline.stored[nowIn(going, index)] = before[index];
    const starred = [...favorites].map((index) => nowIn(going, index));
    listOffline();
    show({ type: "favorites", presets: starred });
    show({ type: "notes", notes: Object.fromEntries(
      Object.entries(notes).map(([index, note]) => [nowIn(going, Number(index)), note]),
    ) });
    const playing = nowIn(going, offline.preset);
    if (playing !== offline.preset) play(playing);
  },
  copy_preset({ from, to }) {
    offline.stored[to] = structuredClone(offline.stored[from]);
    noteOrigin(to, from);
    listOffline();
  },
  put_back({ index }) {
    offline.stored[index] = structuredClone(offline.bases[index].base);
    noteOrigin(index);
    listOffline();
    if (index === offline.preset) play(index);
  },
  compare({ saved }) {
    const { name } = offline.playing;
    const next = saved ? structuredClone(offline.stored[offline.preset]) : offline.aside;
    offline.aside = saved ? offline.playing : null;
    offline.playing = Object.assign(next, { name });
    offline.epoch--;
    fillWords();
  },
  undo() { stepOffline(offline.before, offline.after); },
  redo() { stepOffline(offline.after, offline.before); },
  select_preset({ index }) {
    play(index);
    if (offline.playing.is_damaged) say("This preset looks empty here, as its copy in the backup cannot be read.");
  },
  select_snapshot({ index }) { offline.snapshot = index; },
  save_as({ to, name }) {
    const { snapshot } = offline;
    offline.stored[to] = structuredClone({ ...offline.playing, name });
    noteOrigin(to, offline.preset);
    listOffline();
    play(to);
    offline.snapshot = snapshot;
  },
  save() {
    offline.stored[offline.preset] = structuredClone(offline.playing);
    offline.edited = false;
    listOffline();
  },
  set_tempo({ bpm }) {
    offline.playing.tempo = bpm;
    offline.edited = true;
  },
  set_enabled({ block, enabled }) {
    const switches = offline.playing.snapshots[offline.snapshot].enabled;
    offline.playing.blocks.forEach((b, i) => { if (isPartOf(b, block)) switches[i] = enabled; });
    offline.edited = true;
  },
  set_param({ block, param, value }) {
    const turned = offline.playing.blocks[placeOf(block)];
    const knob = turned.params.find((p) => p.id === param);
    Object.assign(knob, { value, text: writtenHere(turned, knob, value) });
    if (knob.text === null) askForWords();
    offline.edited = true;
  },
  assign_switch({ block, number }) {
    assignOffline({ block, param: null, controller: number && { kind: "footswitch", number } }, "footswitch");
  },
  assign_midi({ block, cc }) {
    assignOffline({ block, param: null, controller: cc && { kind: "midi", number: cc } }, "midi");
  },
  assign_control({ block, param, controller }) {
    const moved = offline.playing.blocks[placeOf(block)];
    const knob = moved.params.find((p) => p.id === param);
    const before = offline.playing.assignments.find((a) => a.block === block && a.param === param);
    const travel = controller?.kind === "snapshots" ? null : before?.travel ?? { min: knob.min, max: knob.max };
    if (travel) writeEnds(travel, moved, knob);
    assignOffline({ block, param, controller, travel });
  },
  set_travel({ block, param, end, value }) {
    const { travel } = offline.playing.assignments.find((a) => a.block === block && a.param === param);
    Object.assign(travel, { [end]: value, [`${end}_text`]: null });
    const moved = offline.playing.blocks[placeOf(block)];
    writeEnds(travel, moved, moved.params.find((p) => p.id === param));
    offline.edited = true;
  },
  set_footswitch({ footswitch }) {
    offline.playing.footswitches[footswitch.number - 1] = footswitch;
    offline.edited = true;
  },
  move_block({ block, to }) {
    moveOffline(block, to);
    offline.edited = true;
    offline.epoch--;
  },
  remove_block({ block }) {
    takeOut((b) => isPartOf(b, block));
    offline.replaced = [];
    offline.edited = true;
  },
  add_block(command) {
    addOffline(command);
    offline.edited = true;
    offline.epoch--;
    tellOfPower();
  },
  change_block(command) {
    if (isBackAtFirst(command)) {
      const { snapshot } = offline;
      stepOffline(offline.before, offline.after);
      offline.snapshot = snapshot; // nobody asked for another one
      return;
    }
    changeOffline(command);
    offline.edited = true;
    offline.epoch--;
    tellOfPower();
  },
};

/** What does not change the sound that is playing, so it is not undone. */
const NO_CHANGE = ["set_favorite", "set_note", "rename", "delete_preset", "move_preset", "copy_preset", "put_back",
  "select_preset", "select_snapshot", "compare", "undo", "redo", "save", "save_as"];
/** Those that need the version with the changes to be the one that is playing. */
const FOR_EDITED = ["undo", "redo", "save", "save_as"];
/** What sends many values for one change, and for how long it is still the same one. */
const TURNED = ["set_param", "set_travel", "set_tempo"];
const SAME_CHANGE = 1000;

/** Keep the pretend preset as it is before a change, unless this is more of the last one. */
function keepOffline({ type, block, param, end, step }) {
  if (NO_CHANGE.includes(type)) {
    if (type === "save") offline.turned = null;
    return;
  }
  const what = step || TURNED.includes(type) ? [type, block, param, end].join() : null;
  // One amp after another, to hear which is best, may take a while.
  const isInTime = step || Date.now() - offline.turned?.at < SAME_CHANGE;
  const isMore = Boolean(what) && what === offline.turned?.what && isInTime;
  Object.assign(offline, { turned: { what, at: Date.now() }, isMore });
  if (isMore) return;
  offline.before.push(structuredClone({ playing: offline.playing, snapshot: offline.snapshot }));
  offline.after = [];
}

/** Go one change back or forth. A new name is stored at once, and is no part of this. */
function stepOffline(from, to) {
  const { playing, snapshot } = from.pop();
  to.push({ playing: offline.playing, snapshot: offline.snapshot });
  playing.name = offline.playing.name;
  Object.assign(offline, { playing, snapshot, epoch: offline.epoch - 1, turned: null });
  offline.edited = isChangedOffline();
  fillWords();
}

/** What plays now may be from before the server said how a knob is written. */
function fillWords() {
  offline.playing.blocks = offline.playing.blocks.map(withWords);
  askForWords();
}

/** Do what the pedal would, to the copy, and say whether that was possible. Nothing here reaches the server. */
function pretend(command) {
  const problem = whyNotHere(command);
  if (problem) {
    show({ type: "error", message: problem });
    return false;
  }
  if (offline.aside && (FOR_EDITED.includes(command.type) || !NO_CHANGE.includes(command.type))) {
    show({ type: "error", message: "This is the saved version. Go back to your changes first." });
    return false;
  }
  const playedBefore = offline.preset;
  keepOffline(command);
  PRETEND[command.type](command);
  // What was changed back is no change.
  if (!NO_CHANGE.includes(command.type)) offline.edited &&= isChangedOffline();
  if (keepsEdits()) keepEdits(command, playedBefore);
  show(offlineState());
  return true;
}

/** Where a block is among those of the pretend pedal. */
const placeOf = (id) => offline.playing.blocks.findIndex((b) => b.id === id);

/** Whether a block is this one, or the cab that goes with it. */
const isPartOf = (block, id) => block.id === id || block.part_of === id;

/** Assign something in place of what was, or of what was of the same kind. */
function assignOffline(assignment, kind) {
  const { playing } = offline;
  const isOld = (a) => a.block === assignment.block && a.param === assignment.param
    && (!kind || a.controller.kind === kind);
  playing.assignments = playing.assignments.filter((a) => !isOld(a));
  if (assignment.controller) playing.assignments.push(assignment);
  offline.edited = true;
}

/** The blocks between move up by one place, past those where the other path has a block. Where a path parts or joins on
 *  the way, they would get in or out of it, so then the two change places. A cab goes along with its amp. */
function moveOffline(id, toId) {
  const { blocks } = offline.playing;
  const whole = blocks.filter((b) => b.part_of === null);
  const moving = blocks[placeOf(id)];
  const from = { lane: moving.lane, position: moving.position };
  const { lane, position } = [...whole, ...freePlaces(offline.playing)].find((place) => place.id === toId);
  offline.replaced = [];
  const isAcross = (at) => whole.some((b) => b.lane !== from.lane && b.position === at);
  const apart = Math.sign(position - from.position) * (offline.isOwn ? APART : 1);
  const steps = [];
  for (let at = from.position; at !== position; at += apart) if (!isAcross(at)) steps.push(at);
  steps.push(position);
  const isOneStretch = stretchesOf(offline.playing).some(([path, start, end]) =>
    [from, { lane, position }].every((at) => at.lane === path && at.position >= start && at.position < end));
  const going = whole.map((block) => {
    if (block === moving) return { lane, position };
    if (!isOneStretch) return block.id === toId ? from : block;
    const step = block.lane === lane ? steps.indexOf(block.position) : -1;
    return step > 0 ? { lane, position: steps[step - 1] } : block;
  }).map((to) => ({ lane: to.lane, position: to.position }));
  whole.forEach((block, i) => {
    for (const cab of blocks.filter((b) => b.part_of === block.id)) {
      Object.assign(cab, { lane: going[i].lane, position: going[i].position + cab.position - block.position });
    }
    Object.assign(block, going[i]);
  });
}
