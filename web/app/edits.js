/* Edits made offline that stay on the phone. Only an app around the page has a place for them. A browser keeps none.

   Such an app defines `firewalkerApp.offline` before the page loads, with the `edits` it has and a way to `keep` them.
   docs/developing.md has the format. */

const EDITS_FORMAT = 1;
/** How often a knob that is being turned is kept, in milliseconds. */
const KEEP_EVERY = 500;

const keeper = window.firewalkerApp?.offline ?? null;
let kept = keeper?.edits ?? { format: EDITS_FORMAT, slots: {} }; // as the app has them, or will soon
let keepTimer = 0;

/** Whether the edits of a newer version of the page are there, which this one must leave alone. */
const isKeptByNewer = () => kept.format !== EDITS_FORMAT;
/** Whether what is changed offline now stays. Placeholder presets are nobody's, so their changes do not. */
const keepsEdits = () => Boolean(keeper && offline?.isOwn && !isKeptByNewer());
/** Whether the preset in this slot is not as the backup has it. */
const isEditedHere = (index) => keepsEdits() && index in kept.slots;

/** Put the edits over the copy of the backup, and play the preset that was being changed. */
function bringEdits() {
  // A newer backup does not touch an edit. What it began from comes along with it.
  offline.bases = own.stored.map((base) => ({ taken: own.taken, base }));
  const edited = Object.entries(kept.slots).filter(([index]) => offline.stored[index]);
  for (const [index, { taken, base, stored }] of edited) {
    offline.bases[index] = { taken, base };
    offline.stored[index] = structuredClone(stored);
  }
  const [index, last] = edited.find(([, { playing }]) => playing) ?? [0];
  play(Number(index));
  if (last) Object.assign(offline, { playing: structuredClone(last.playing), snapshot: last.snapshot, edited: true });
}

/** Whether two presets are the same. How a value is written does not matter, as only the server knows that. */
const isSamePreset = (...both) => {
  const [one, other] = both.map((p) => JSON.stringify(p, (key, value) => (key.endsWith("text") ? undefined : value)));
  return one === other;
};

/** What there is to keep of a slot. Nothing if it is as it was in the backup. */
function editOf(index) {
  const stored = offline.stored[index];
  const edit = { ...offline.bases[index], stored };
  const playing = index === offline.preset && (offline.aside ?? offline.playing);
  if (playing && !isSamePreset(playing, stored)) Object.assign(edit, { playing, snapshot: offline.snapshot });
  return edit.playing || !isSamePreset(stored, edit.base) ? edit : undefined;
}

/** The slots that a command stores something in, besides the one that plays. */
const STORED_IN = {
  delete_preset: ({ index }) => index, put_back: ({ index }) => index, copy_preset: ({ to }) => to,
  save_as: ({ to }) => to,
};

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
  if (TURNED.includes(command.type)) keepTimer ||= setTimeout(handOver, KEEP_EVERY);
  else handOver();
}

/** Give the app all of the edits. After a mistake the next change brings them again. */
async function handOver() {
  clearTimeout(keepTimer);
  keepTimer = 0;
  try {
    await keeper.keep(structuredClone(kept));
  } catch {
    say("Your phone could not keep this change. It is lost if you close the app now.");
  }
}

/** Give the app what still waits, before the page is gone. */
function keepNow() {
  if (keepTimer) handOver();
}
addEventListener("pagehide", keepNow);
document.addEventListener("visibilitychange", () => { if (document.hidden) keepNow(); });

/** Whether snapshots move a knob. The copy only has one value for it, so it cannot be turned here. */
const isForSnapshots = (block, param) => keepsEdits() && state.assignments
  .some((a) => a.block === block && a.param === param && a.controller.kind === "snapshots");

/** Why something cannot be done to edits that stay, if so. */
function whyNotHere({ type, block, param, controller }) {
  if (!keepsEdits()) return null;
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
  const { label, name } = presets[index];
  puttingBack = epoch;
  $("put-back-title").textContent = `Put ${asOnPedal(label)} ${name} back?`;
  $("put-back-text").textContent = `It is as it was backed up on ${dayOf(offline.bases[index].taken)} again. What you`
    + " changed on this phone is lost.";
  $("confirm-put-back").onclick = () => {
    $("put-back").close();
    send({ type: "put_back", index });
  };
  $("put-back").showModal();
};
$("cancel-put-back").onclick = () => $("put-back").close();
