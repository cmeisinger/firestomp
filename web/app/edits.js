/* Edits made offline that stay on the phone. Only an app around the page has a place for them. A browser keeps none.

   Such an app defines `firewalkerApp.offline` before the page loads, with the `edits` it has and a way to `keep` them.
   docs/developing.md has the format. */

const EDITS_FORMAT = 1;
/** How often a knob that is being turned is kept, in milliseconds. */
const KEEP_EVERY = 500;

const keeper = window.firewalkerApp?.offline ?? null;
// As the app has them, or will soon.
const kept = structuredClone(keeper?.edits ?? { format: EDITS_FORMAT, slots: {} });
let keepTimer = 0;

/** Whether the edits of a newer version of the page are there, which this one must leave alone. */
const isKeptByNewer = () => kept.format !== EDITS_FORMAT;
/** Whether what is changed offline now stays. Placeholder presets are nobody's, so their changes do not. */
const keepsEdits = () => Boolean(keeper && offline?.isOwn && !isKeptByNewer());
/** Whether an edit has something that is not on the pedal yet. What was sent stays until a backup has it. */
const isPending = (edit) => Boolean(edit && (!edit.sent || edit.playing));
/** Whether the preset in this slot has changes that are only on this phone. */
const isEditedHere = (index) => keepsEdits() && isPending(kept.slots[index]);
/** What the pedal can show in a name. */
const isShowable = (name) => /^[ -~]*$/.test(name);
const UNSHOWABLE = "The pedal can only show plain letters, numbers and signs.";

/** How many presets have edits, as the start page says it. */
function editedInWords() {
  const count = isKeptByNewer() ? 0 : Object.values(kept.slots).filter(isPending).length;
  return count ? ` ${plural(count, "preset")} ${count === 1 ? "has" : "have"} changes that are only on this phone. Tap`
    + " Offline to see them." : "";
}

/** Say why the edits that the app has do not show. */
function tellHidden() {
  if (isKeptByNewer()) {
    say("The changes on this phone were made with a newer version of Firewalker, so they do not show here. They are "
      + "still kept, but what you change now is not.");
  } else if (Object.keys(kept.slots).length) {
    say("Your changes are still on this phone, but the backup they belong to could not be loaded. Connect to your "
      + "server once to see them. If it has no backup, make one there.");
  }
}

/** What tells whether a slot of the pedal still has what the newest backup has for it. `null` if nobody knows, and
 *  `undefined` if the server is too old to say. */
const fingerprintOf = (index) => own.fingerprints?.[index];

/** Give edits from before there were fingerprints the one of what they began from, while the newest backup has that. */
function addFingerprints() {
  if (!keeper || isKeptByNewer()) return;
  const without = Object.entries(kept.slots).filter(([index, { taken, fingerprint, base }]) =>
    fingerprint === undefined && taken === own.taken && fingerprintOf(index) !== undefined
      && isSamePreset(base, own.stored[index]));
  for (const [index, edit] of without) {
    edit.fingerprint = fingerprintOf(index);
    if (offline?.bases) offline.bases[index].fingerprint = edit.fingerprint; // the next change is put together from it
  }
  if (without.length) handOver(Boolean(keepTimer)); // a knob that was just turned may go along
}

/** Put the edits over the copy of the backup, and play the preset that was being changed. */
function bringEdits() {
  // A newer backup does not touch an edit. What it began from comes along with it.
  offline.bases = own.stored.map((base, index) =>
    ({ taken: own.taken, fingerprint: fingerprintOf(index), base, copied_from: null }));
  const edited = Object.entries(kept.slots).filter(([index]) => offline.stored[index]);
  for (const [index, { stored, playing: _, snapshot: __, id: ___, ...from }] of edited) {
    offline.bases[index] = from;
    offline.stored[index] = structuredClone(stored);
    writeKnobs(offline.stored[index]);
  }
  const [index, last] = edited.find(([, { playing }]) => playing) ?? [0];
  play(Number(index));
  if (!last) return;
  Object.assign(offline, { playing: structuredClone(last.playing), snapshot: last.snapshot, edited: true });
  writeKnobs(offline.playing);
}

/** Whether two presets are the same. The order of their parts does not matter, as an app may not keep it, nor that of
 *  the assignments. Nor does how a value is written, as only the server knows that. Its snapshots say whether a block
 *  is on. */
function isSamePreset(...both) {
  const whatItIs = ({ block, param, controller }) =>
    JSON.stringify([block, param, controller.kind, controller.number]);
  const inOrder = (key, value) => {
    if (key.endsWith("text") || (key === "enabled" && !Array.isArray(value))) return undefined;
    if (key === "assignments") return value.toSorted((a, b) => (whatItIs(a) < whatItIs(b) ? -1 : 1));
    const isPlain = value && typeof value === "object" && !Array.isArray(value);
    return isPlain ? Object.fromEntries(Object.entries(value).sort(([a], [b]) => (a < b ? -1 : 1))) : value;
  };
  const [one, other] = both.map((p) => JSON.stringify(p, inOrder));
  return one === other;
}

/** What there is to keep of a slot. Nothing if it is as it was in the backup. */
function editOf(index) {
  const stored = offline.stored[index];
  const edit = { ...offline.bases[index], stored };
  const playing = index === offline.preset && (offline.aside ?? offline.playing);
  if (playing && !isSamePreset(playing, stored)) Object.assign(edit, { playing, snapshot: offline.snapshot });
  const isOther = !isSamePreset(stored, edit.base);
  if (isOther) delete edit.sent;
  // The same version keeps the name that it was sent by.
  const before = kept.slots[index];
  if (before?.id && isSamePreset(before.stored, stored)) edit.id = before.id;
  return edit.playing || isOther || edit.sent ? edit : undefined;
}

/** The slots that a command stores something in, besides the one that plays. */
const STORED_IN = {
  delete_preset: ({ index }) => index, put_back: ({ index }) => index, copy_preset: ({ to }) => to,
  save_as: ({ to }) => to,
};

/** Note which preset a slot has a copy of from now on, or that it has none. */
function noteOrigin(to, from = null) {
  if (!offline.bases) return;
  const { copied_from: origin, fingerprint } = offline.bases[from] ?? { copied_from: null };
  // It is missing with edits from before this was noted. Nobody knows what a copy of those is made from either.
  offline.bases[to].copied_from = origin === null ? fingerprint ?? (from === null ? null : undefined) : origin;
}

/** Keep what a command changed. Another preset may have played before it. */
function keepEdits(command, playedBefore) {
  const places = [playedBefore, offline.preset, STORED_IN[command.type]?.(command)];
  const marked = Object.keys(kept.slots).join();
  let isNews = false;
  for (const index of new Set(places.filter((place) => place !== undefined))) {
    const now = JSON.stringify(editOf(index));
    if (now === JSON.stringify(kept.slots[index])) continue;
    isNews = true;
    if (now) kept.slots[index] = JSON.parse(now); // a copy, as the next command changes the other one
    else delete kept.slots[index];
  }
  if (!isNews) return;
  if (Object.keys(kept.slots).join() !== marked) drawPresetList();
  if (TURNED.includes(command.type)) keepTimer ||= setTimeout(() => handOver(), KEEP_EVERY);
  else handOver();
}

/** Give the app all of the edits. After a mistake the next change brings them again. It is only told if somebody
 *  changed something. */
async function handOver(isChange = true) {
  clearTimeout(keepTimer);
  keepTimer = 0;
  try {
    await keeper.keep(structuredClone(kept));
  } catch {
    if (!isChange) return;
    say("Your phone could not keep this change. It tries again with your next one. If you close the app before that, "
      + "the change is lost.");
  }
}

/** Give the app what still waits, before the page is gone. */
function keepNow() {
  if (keepTimer) handOver();
}
addEventListener("pagehide", keepNow);
// The app can be closed for good without a word, so a knob is not only kept now and then but also when it is let go.
for (const end of ["pointerup", "pointercancel", "keyup"]) addEventListener(end, keepNow);
document.addEventListener("visibilitychange", () => { if (document.hidden) keepNow(); });

/** Whether snapshots move a knob. The copy only has one value for it, so it cannot be turned here. */
const isForSnapshots = (block, param) => keepsEdits() && state.assignments
  .some((a) => a.block === block && a.param === param && a.controller.kind === "snapshots");

/** Why something cannot be done to edits that stay, if so. */
function whyNotHere({ type, block, param, controller, from, model, cab, name }) {
  if (!keepsEdits()) return null;
  if (name && !isShowable(name)) return UNSHOWABLE;
  if ([model, cab].some((number) => number != null && !newBlocks?.[number])) {
    return "This phone does not know that block yet. Close the app, and open it again while your server is on.";
  }
  const isOfPlaying = !NO_CHANGE.includes(type) || type === "rename" || type === "save_as";
  if (isOfPlaying && offline.playing.is_damaged || type === "copy_preset" && offline.stored[from].is_damaged) {
    return "The copy of this preset in the backup cannot be read, so it cannot be changed or copied here.";
  }
  if (type === "move_preset") return "Presets cannot be moved to other slots offline.";
  if (type === "set_favorite" || type === "set_note") {
    return "Your server keeps favorites and notes, so they cannot be changed offline.";
  }
  if (type === "copy_snapshot" && state.assignments.some((a) => a.controller.kind === "snapshots")) {
    return "Snapshots change knobs in this preset, and the copy on this phone does not have all of their values. Copy "
      + "the snapshot with the pedal connected.";
  }
  const isTheirs = param !== undefined && (isForSnapshots(block, param) || controller?.kind === "snapshots");
  return isTheirs ? "Knobs that snapshots change need the pedal." : null;
}

/** Say that the preset on the Live page is not as the backup has it. What is not saved yet says more. The button does
 *  not come and go, as that would move what is under a finger. */
function drawEditedHere() {
  const isEdited = isEditedHere(state.preset);
  $("edited-here").hidden = !isEdited || state.edited;
  $("open-put-back").hidden = !keepsEdits();
  $("open-put-back").disabled = !isEdited;
  if (state.epoch !== puttingBack) $("put-back").close();
}

let puttingBack = null; // the preset load that the question is about

/** Ask before a preset is as in the backup again. */
$("open-put-back").onclick = () => {
  const { preset: index, epoch } = state;
  const { taken, base } = offline.bases[index];
  puttingBack = epoch;
  $("put-back-title").textContent = `Put ${asOnPedal(presets[index].label)} back as it was?`;
  const isNewHere = !base.blocks.length && !base.is_damaged;
  $("put-back-text").textContent = isNewHere
    ? `The slot was empty on ${dayOf(taken)}. “${presets[index].name}” is only on this phone, and will be lost.`
    : `This brings back “${base.name}”, as it was backed up on ${dayOf(taken)}. Everything you changed in this slot`
      + " will be lost, also what you saved.";
  $("confirm-put-back").onclick = () => {
    $("put-back").close();
    send({ type: "put_back", index });
  };
  $("put-back").showModal();
};
$("cancel-put-back").onclick = () => $("put-back").close();
