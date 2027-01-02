/* Saving a preset or putting it in another slot, what changed since then, and going back and forth. */

/* ---------- Saving ---------- */

/** Pairs of a saved block and the same one now. One of them is missing if it was removed or added. */
function pairUp(before, now) {
  const isSame = (a, b) => a.name === b.name && a.category === b.category;
  const left = [...before];
  const take = (wanted) => {
    const at = left.findIndex(wanted);
    return at < 0 ? undefined : left.splice(at, 1)[0];
  };
  // The pedal numbers blocks by place, so one that was moved has another number.
  const inPlace = now.map((block) => take((old) => old.id === block.id && isSame(old, block)));
  const pairs = now.map((block, i) => [inPlace[i] ?? take((old) => isSame(old, block)), block]);
  return [...pairs, ...left.map((old) => [old, undefined])];
}

/** What is different about one block, in words. */
function blockChanges(old, block, isMovedBySnapshot) {
  if (!old) return ["added"];
  if (!block) return ["removed"];
  const written = (param) => param.options[param.value] ?? param.text ?? inWords(param, param.value);
  const params = block.params.flatMap((param) => {
    const before = old.params.find((p) => p.id === param.id);
    if (!before || isMovedBySnapshot(param) || before.value === param.value) return [];
    const both = [before, param];
    // The words of one and the mere number of the other do not fit together: 3.5 and 0.8 can mean 3.5 and 8.0.
    if (!param.options.length && both.filter(({ text }) => text).length === 1) {
      return [`${param.name} turned ${param.value > before.value ? "up" : "down"}`];
    }
    const [from, to] = both.map(written);
    return from === to ? [`${param.name} slightly different`] : [`${param.name} ${from} → ${to}`];
  });
  return [...block.enabled === old.enabled ? [] : [block.enabled ? "on" : "off"], ...params];
}

/** What is different in a snapshot that does not play now. */
function changesElsewhere({ snapshot, switched, has_more: hasMore }, now = state) {
  const blocks = switched.flatMap(([id, isOn]) => {
    const block = now.blocks.find((b) => b.id === id);
    return block ? [`${title(block)} ${isOn ? "on" : "off"}`] : [];
  });
  const isUnnamed = hasMore || !blocks.length;
  return [`In snapshot ${snapshot + 1}`, [...blocks, ...isUnnamed ? ["some settings changed"] : []].join(", ")];
}

/** What is different from the saved version, or between any two: of what, and how. */
function changesSince(saved, now = state) {
  const isSame = (a, b) => JSON.stringify(a) === JSON.stringify(b);
  const pairs = pairUp(saved.blocks, now.blocks);
  const staying = pairs.filter(([old, block]) => old && block);
  // In the order they are in now, their places before have to go up too. Moving one makes others make room.
  const order = (side) => staying.map((pair) => pair[side])
    .sort((a, b) => a.lane - b.lane || a.position - b.position)
    .map((block) => staying.findIndex((pair) => pair[side] === block));
  const lanes = (side) => staying.map((pair) => pair[side].lane);
  // Which snapshot is playing says nothing about what was changed.
  const isMovedBySnapshot = (block) => (param) => saved.snapshot !== now.snapshot && now.assignments
    .some((a) => a.block === block.id && a.param === param.id && a.controller.kind === "snapshots");
  // How a value is written is no change, and offline not everything is.
  const withoutWords = (key, value) => (key.endsWith("_text") ? undefined : value);
  const assigned = ({ assignments }, side) => assignments.flatMap((assignment) => {
    const at = staying.findIndex((pair) => pair[side].id === assignment.block);
    return at < 0 ? [] : [JSON.stringify({ ...assignment, block: at }, withoutWords)];
  }).sort();
  // How many come before the paths part and meet. Their places also change when a block is added.
  const divided = ({ fork }, side) => [fork.split, fork.join]
    .map((end) => staying.filter((pair) => pair[side].lane === 0 && pair[side].position < end).length);
  const isDividedAnew = saved.fork && now.fork && !isSame(divided(saved, 0), divided(now, 1));
  const [wasSplit, isSplit] = [saved, now].map(({ blocks }) => blocks.some((block) => block.lane > 0));
  let places = "in other places";
  if (wasSplit !== isSplit) places = isSplit ? "now on two paths" : "now on one path";
  const isMoved = !isSame(order(0), order(1)) || !isSame(lanes(0), lanes(1)) || isDividedAnew;
  const tempos = [saved, now].map((s) => Number(s.tempo.toFixed(1)));
  return [
    ...saved.tempo === now.tempo ? [] : [["Tempo", tempos.join(" → ")]],
    ...pairs.map(([old, block]) =>
      [title(block ?? old), blockChanges(old, block, isMovedBySnapshot(block)).join(", ")]).filter(([, how]) => how),
    ...isMoved || wasSplit !== isSplit ? [["Blocks", places]] : [],
    ...isSame(assigned(saved, 0), assigned(now, 1)) && isSame(saved.footswitches, now.footswitches)
      ? [] : [["Footswitches and pedals", "do something else"]],
    ...now.snapshots.flatMap((name, i) =>
      (name === saved.snapshots[i] ? [] : [[`Snapshot ${i + 1}`, `${saved.snapshots[i]} → ${name}`]])),
    ...saved.elsewhere.filter(({ snapshot }) => snapshot !== now.snapshot)
      .map((found) => changesElsewhere(found, now)),
  ];
}

/** What the list leaves out, as somebody could take it for all there is. */
function comparedInWords(count) {
  const isRecalled = savedVersion.snapshot !== state.snapshot
    && state.assignments.some(({ controller }) => controller.kind === "snapshots");
  if (isRecalled) return "Knobs that snapshots change are not compared here, but they are saved too.";
  if (count) return "";
  return "No difference was found that can be shown here. There may still be one, such as in another snapshot.";
}

/** How long to wait for the saved version, in milliseconds, before asking without it. */
const LONGEST_LOOK = 1500;

let savedVersion = null; // what the question compares with, or `null` if it could not be read
let listedChanges = ""; // what is on screen of that

/** The saved version, or `undefined` if it cannot be read in time. */
function readSaved() {
  if (offline) return savedOffline();
  return Promise.race([ask("/saved"), new Promise((resolve) => { setTimeout(resolve, LONGEST_LOOK); })]);
}

/** Such changes, as a list. */
const listOf = (changes) => changes.map(([what, how]) => element("li", {},
  element("b", { textContent: what }), element("span", { textContent: how })));

/** List what is not saved in a question, `save` or `discard`, if the saved version is known. */
function drawChanges(question) {
  const changes = savedVersion ? changesSince(savedVersion) : [];
  if (JSON.stringify(changes) === listedChanges) return;
  listedChanges = JSON.stringify(changes);
  $(`${question}-changes`).replaceChildren(...listOf(changes));
  $(`${question}-note`).textContent = savedVersion ? comparedInWords(changes.length)
    : "What changed cannot be shown right now. You can still save.";
}

let looking = false; // at the saved version, before the question is asked
let saving = false;
let unsureSave = null; // the preset that was being saved when the connection was lost
let unsureTimer = 0;
const STILL_SAVING = 5000; // a save can go on for so long without the phone, in milliseconds
let savingEpoch = 0; // the preset load the question was asked about
let goOn = null; // loads another preset once this one is saved
let isSaver = false; // whether the save was asked for here, and the keyboard's place went with the button
let savingIn = 0; // the snapshot it was asked in, as the list is only about that one

/** Say how a save went that the connection was lost in, once the server is back. */
function sayWhetherSaved() {
  if (unsureSave === null || offline) return;
  const isSame = unsureSave === state.preset;
  if (isSame && state.edited) {
    unsureTimer ||= setTimeout(() => {
      unsureTimer = 0;
      // If the connection is lost again, the next state decides.
      if (isOnline) tellOfSave("and your changes are not saved. Save again.");
    }, STILL_SAVING);
  } else tellOfSave(isSame ? "but everything is saved." : "so look whether that preset was saved.");
}

/** Say that the connection was lost in a save, and what became of it. */
function tellOfSave(words) {
  clearTimeout(unsureTimer);
  unsureTimer = 0;
  unsureSave = null;
  say(`The connection was lost while saving, ${words}`);
}

/** The Save button, and the question it asks, which is only good for one preset load. */
function drawSave(preset) {
  const isSaved = !state.edited;
  if (isSaved || state.epoch !== savingEpoch) $("save").close();
  if (isSaved || state.epoch !== (goOn ? wantedEpoch : savingEpoch)) {
    saving = false;
    const next = goOn;
    goOn = null;
    // If another one is playing by now, somebody has decided otherwise.
    if (isSaved && next && state.epoch === wantedEpoch) next();
  }
  if (state.snapshot !== savingIn) $("save").close();
  drawSaveAs();
  // Somebody can still turn a knob, on the pedal or on another phone.
  if ($("save").open) drawChanges("save");
  $("open-save").hidden = state.read_only || !state.edited || state.comparing;
  $("open-save").disabled = saving || looking;
  write("open-save", saving ? "Saving…" : "Save…"); // where to is asked next
  if (!isSaver || saving) return;
  isSaver = false;
  if (document.activeElement !== document.body) return;
  const { hidden, disabled } = $("open-save");
  $(hidden || disabled ? "open-presets" : "open-save").focus({ preventScroll: true });
}

/** The question comes with its list. If that came later, the buttons would move away from a finger. */
$("open-save").onclick = async () => {
  const { epoch } = state;
  looking = $("open-save").disabled = true;
  const saved = await readSaved();
  looking = $("open-save").disabled = false;
  if (!offline && !isConnected()) {
    say("The connection was lost. Nothing was saved.");
    return;
  }
  // Something else happened meanwhile, such as the question about going to another preset.
  if (epoch !== state.epoch || !state.edited || pageNow() !== "sound" || $("discard").open) return;
  const preset = presets[state.preset];
  savingEpoch = epoch;
  savingIn = state.snapshot;
  const label = asOnPedal(preset.label);
  $("confirm-save").textContent = `Save to ${label}`;
  $("save-text").textContent = `Saving to ${label} replaces the stored “${preset.name}”.`
    + (keepsEdits() ? ` Your changes are saved only on this phone, not on the pedal.${powerInWords()}`
      : state.simulated ? "" : " The old version is copied to the server first.");
  savedVersion = saved ?? null;
  listedChanges = "";
  $("save-changes").style.height = "";
  drawChanges("save");
  $("save").showModal();
  // From here on it keeps its height and scrolls, so that no news moves the buttons under a finger.
  $("save-changes").style.height = `${$("save-changes").offsetHeight}px`;
};
$("cancel-save").onclick = () => $("save").close();
$("confirm-save").onclick = () => {
  if (isHeld()) return;
  $("save").close();
  saving = isSaver = true;
  send({ type: "save", epoch: savingEpoch });
  draw();
};

/* ---------- Saving as a new preset ---------- */

let savedAs = null; // the slot and name that were sent, until that preset is playing

/** Fill a menu with the unused slots but this one, as nothing is ever replaced. False if there are none. */
function listUnused(select, but) {
  const unused = presets.filter((p) => isNew(p) && p.index !== but);
  select.replaceChildren(...unused.map((p) =>
    element("option", { value: p.index, textContent: asOnPedal(p.label) })));
  // The next one after it is the easiest to find with a foot.
  select.value = (unused.find((p) => p.index > but) ?? unused[0])?.index;
  return unused.length > 0;
}

/** Ask for a name and an unused slot, instead of saving over the preset. */
$("open-save-as").onclick = () => {
  $("save").close();
  const { name } = presets[state.preset];
  $("save-as-slot").replaceChildren();
  fillSaveAs();
  $("save-as-name").value = name.trim() === "New Preset" ? "" : name;
  $("save-as").showModal();
  if (!$("save-as-fields").hidden) $("save-as-name").select();
};

/** List the slots that are unused now. The one that was chosen stays chosen, if it still is. */
function fillSaveAs() {
  const slot = $("save-as-slot");
  const chosen = slot.value;
  const preset = presets[state.preset];
  const hasRoom = listUnused(slot, preset.index);
  if ([...slot.options].some((option) => option.value === chosen)) slot.value = chosen;
  $("save-as-fields").hidden = $("confirm-save-as").hidden = !hasRoom;
  $("save-as-text").textContent = hasRoom
    ? `Your changes go to a slot that nobody uses. ${asOnPedal(preset.label)} stays as it was last saved.`
    : "Every slot has a preset. Delete one that you do not need first.";
  nameSaveAs();
}

/** The button says where it goes. */
function nameSaveAs() {
  $("confirm-save-as").textContent = `Save to ${$("save-as-slot").selectedOptions[0]?.textContent}`;
}
$("save-as-slot").onchange = nameSaveAs;
$("cancel-save-as").onclick = () => $("save-as").close();
$("save-as-form").onsubmit = (event) => {
  event.preventDefault();
  if (isHeld()) return;
  $("save-as").close();
  const to = Number($("save-as-slot").value);
  const name = straight($("save-as-name").value);
  savedAs = { to, name };
  saving = isSaver = send({ type: "save_as", epoch: savingEpoch, to, name }, () => {
    if (state.epoch === savingEpoch && state.edited) $("save-as").showModal();
  });
  draw();
};

/** The question is only good for what it was asked about. Once it is done, say where it went. */
function drawSaveAs() {
  if (!state.edited || state.comparing || state.epoch !== savingEpoch) $("save-as").close();
  if (state.preset !== savedAs?.to) return;
  say(`${savedAs.name} is in ${presets[savedAs.to].label} now, and playing.`, true);
  savedAs = null;
}

/* ---------- Undoing and comparing ---------- */

let stepper = null; // the button that was used for that, if it had the focus
let stepping = null; // the preset load that is being changed back, until the pedal has done it

/** The buttons to take a change back, to make it again and to hear the saved version, beside the one to save. */
function drawSteps() {
  const { comparing } = state;
  const isThere = !state.read_only && !comparing && (state.can_undo || state.can_redo);
  const isBusy = stepping === state.epoch;
  $("undo").hidden = $("redo").hidden = !isThere;
  $("undo").disabled = isBusy || !state.can_undo;
  $("redo").disabled = isBusy || !state.can_redo;
  $("compare").hidden = state.read_only || !state.edited;
  $("compare").disabled = isBusy;
  const name = comparing ? "Back to your changes" : "A/B";
  if ($("compare").dataset.shown !== name) {
    $("compare").dataset.shown = name;
    $("compare").replaceChildren(name, ...comparing ? [] : [element("small", { textContent: "Hear saved" })]);
  }
  $("compare").ariaLabel = comparing ? null : "Play the saved version";
  $("compare").ariaPressed = String(Boolean(comparing));
  $("afloat").hidden = !isThere && $("compare").hidden;
  if (isBusy || !stepper) return;
  // Switching the button off took the keyboard's place away. Give it back, or to the next one that can be used.
  const next = [stepper, ...$("afloat").children].find((button) => !button.hidden && !button.disabled);
  if ([document.body, stepper].includes(document.activeElement)) next?.focus({ preventScroll: true });
  stepper = null;
}

/** Take a change back, make it again, or play the other version. Until that is done, once is enough. */
function step(type, more) {
  if (isHeld()) return;
  stepper = $("afloat").contains(document.activeElement) ? document.activeElement : null;
  stepping = state.epoch;
  drawSteps();
  edit({ type, ...more });
}
$("compare").onclick = () => step("compare", { saved: !state.comparing });
$("undo").onclick = () => step("undo");
$("redo").onclick = () => step("redo");
