/* Browsing without the pedal, with a copy of its presets that takes changes and keeps none. */

let placeholder = null; // fetched at the start, as the server may be gone when it is needed
let offline = null; // the pretend pedal, while there is one

/** Fetch all that is needed offline, with its pictures. */
async function loadPlaceholder() {
  placeholder = await ask("/placeholder");
  if (!placeholder) return;
  $("go-offline").disabled = false;
  for (const { picture, drawing } of placeholder.stored.flatMap((p) => p.blocks)) {
    for (const file of [picture, drawing]) if (file) new Image().src = addressOf(file);
  }
}

/** Show another pedal, or the same one after another. */
function swap(...messages) {
  openIn = awaited = null;
  for (const message of messages) show(message);
}

$("go-offline").onclick = () => {
  offline = { stored: structuredClone(placeholder.stored), epoch: 0 };
  play(0);
  const listed = { type: "presets", presets: placeholder.presets };
  swap(listed, { type: "favorites", presets: [] }, { type: "notes", notes: {} }, offlineState());
  drawTracks();
  toApp();
};

/** Go back to choose between the pedal and the placeholder. */
$("leave-offline").onclick = $("to-start").onclick = () => {
  soundFirst();
  if (!offline) {
    toStart();
    return;
  }
  offline = null;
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
    preset, playing, snapshot: 0, edited: false, epoch: offline.epoch - 1, before: [], after: [], turned: null,
    aside: null,
  });
}

/** One of the pretend pedal's presets, as the server would describe it. */
function describe({ tempo, fork, snapshots, assignments, footswitches, blocks }, snapshot) {
  const { enabled } = snapshots[snapshot];
  const isUsed = ({ number }) => assignments
    .some(({ controller }) => controller.kind === "footswitch" && controller.number === number);
  return {
    tempo, fork, snapshot, assignments, snapshots: snapshots.map((s) => s.name),
    footswitches: footswitches.filter(isUsed), blocks: blocks.map((block, i) => ({ ...block, enabled: enabled[i] })),
  };
}

/** Whether the pretend preset that is playing is not as it is stored. */
const isChangedOffline = () =>
  JSON.stringify(offline.playing) !== JSON.stringify(offline.stored[offline.preset]);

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
    comparing: Boolean(offline.aside), can_undo: offline.before.length > 0, can_redo: offline.after.length > 0,
  };
}

/** List what the slots hold now. */
function listOffline() {
  show({
    type: "presets",
    presets: offline.stored.map(({ name, blocks }, index) =>
      ({ ...presets[index], name, unused: name.trim() === "New Preset" && !blocks.length })),
  });
}

/** What the pedal does for each command, done to the copy. Adding a block needs the server. */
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
    offline.stored[offline.preset].name = offline.playing.name = name;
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
    offline.stored[index] = structuredClone(offline.stored[presets.find(isNew).index]);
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
    listOffline();
  },
  compare({ saved }) {
    const { name } = offline.playing;
    const next = saved ? structuredClone(offline.stored[offline.preset]) : offline.aside;
    offline.aside = saved ? offline.playing : null;
    offline.playing = Object.assign(next, { name });
    offline.epoch--;
  },
  undo() { stepOffline(offline.before, offline.after); },
  redo() { stepOffline(offline.after, offline.before); },
  select_preset({ index }) { play(index); },
  select_snapshot({ index }) { offline.snapshot = index; },
  save_as({ to, name }) {
    const { snapshot } = offline;
    offline.stored[to] = structuredClone({ ...offline.playing, name });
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
    offline.playing.snapshots[offline.snapshot].enabled[placeOf(block)] = enabled;
    offline.edited = true;
  },
  set_param({ block, param, value }) {
    // Only the server knows Line 6's way to write it, and that was for the old value.
    Object.assign(offline.playing.blocks[placeOf(block)].params.find((p) => p.id === param), { value, text: null });
    offline.edited = true;
  },
  assign_switch({ block, number }) {
    assignOffline({ block, param: null, controller: number && { kind: "footswitch", number } }, "footswitch");
  },
  assign_midi({ block, cc }) {
    assignOffline({ block, param: null, controller: cc && { kind: "midi", number: cc } }, "midi");
  },
  assign_control({ block, param, controller }) {
    const { min, max } = offline.playing.blocks[placeOf(block)].params.find((p) => p.id === param);
    const before = offline.playing.assignments.find((a) => a.block === block && a.param === param);
    const travel = controller?.kind === "snapshots" ? null : before?.travel ?? { min, max };
    assignOffline({ block, param, controller, travel });
  },
  set_travel({ block, param, end, value }) {
    offline.playing.assignments.find((a) => a.block === block && a.param === param).travel[end] = value;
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
    const at = placeOf(block);
    offline.playing.blocks.splice(at, 1);
    offline.playing.assignments = offline.playing.assignments.filter((a) => a.block !== block);
    for (const { enabled } of offline.playing.snapshots) enabled.splice(at, 1);
    offline.edited = true;
  },
};

/** What does not change the sound that is playing, so it is not undone. */
const NO_CHANGE = ["set_favorite", "set_note", "rename", "delete_preset", "move_preset", "copy_preset", "select_preset",
  "select_snapshot", "compare", "undo", "redo", "save", "save_as"];
/** Those that need the version with the changes to be the one that is playing. */
const FOR_EDITED = ["undo", "redo", "save", "save_as"];
/** What sends many values for one change, and for how long it is still the same one. */
const TURNED = ["set_param", "set_travel", "set_tempo"];
const SAME_CHANGE = 1000;

/** Keep the pretend preset as it is before a change, unless this is more of the last one. */
function keepOffline({ type, block, param, end }) {
  if (NO_CHANGE.includes(type)) return;
  const what = TURNED.includes(type) ? [type, block, param, end].join() : null;
  const isMore = what && what === offline.turned?.what && Date.now() - offline.turned.at < SAME_CHANGE;
  offline.turned = { what, at: Date.now() };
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
}

/** Do what the pedal would, to the copy. Nothing here reaches the server. */
function pretend(command) {
  if (offline.aside && (FOR_EDITED.includes(command.type) || !NO_CHANGE.includes(command.type))) {
    show({ type: "error", message: "This is the saved version. Go back to your changes first." });
    return;
  }
  keepOffline(command);
  PRETEND[command.type](command);
  // What was changed back is no change.
  if (!NO_CHANGE.includes(command.type)) offline.edited &&= isChangedOffline();
  show(offlineState());
}

/** Where a block is among those of the pretend pedal. */
const placeOf = (id) => offline.playing.blocks.findIndex((b) => b.id === id);

/** Assign something in place of what was, or of what was of the same kind. */
function assignOffline(assignment, kind) {
  const { playing } = offline;
  const isOld = (a) => a.block === assignment.block && a.param === assignment.param
    && (!kind || a.controller.kind === kind);
  playing.assignments = playing.assignments.filter((a) => !isOld(a));
  if (assignment.controller) playing.assignments.push(assignment);
  offline.edited = true;
}

/** Along one path the blocks between make room. Otherwise the two change places. */
function moveOffline(id, toId) {
  const { blocks } = offline.playing;
  const [from, to] = [id, toId].map((which) => {
    const { lane, position } = blocks[placeOf(which)];
    return { lane, position };
  });
  for (const block of blocks) {
    const { lane, position } = block;
    if (lane === from.lane && position === from.position) Object.assign(block, to);
    else if (from.lane !== to.lane) {
      if (lane === to.lane && position === to.position) Object.assign(block, from);
    } else if (lane === from.lane) {
      if (from.position < position && position <= to.position) block.position--;
      else if (to.position <= position && position < from.position) block.position++;
    }
  }
}
