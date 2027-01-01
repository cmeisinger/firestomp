/* Going to another preset, and what happens to changes that are not saved. */

let wanted = null; // what to do if the edits may go
let wantedEpoch = null; // the preset load whose edits those are
let comparedIn = null; // the snapshot in which it is listed what those are, if it is
let listings = 0; // how often that list was asked for or closed, as an answer only counts for the last time
let removingEpoch = null; // the one with the block that is asked about
let toShow = null; // the preset tapped in the list, until the pedal has loaded it
let requested = null; // the preset that the pedal was asked for, until it plays or that was refused
let toPlay = null; // the track to start, once the pedal has loaded the preset for it
let steps = null; // where taps on Next and Previous lead, until the pedal is there

/** Where changes go that somebody drops. */
const keptIn = () => ` under Earlier versions of ${asOnPedal(presets[state.preset].label)}`;

/** What happens to unsaved changes that go when somebody says yes, as one more sentence. */
const droppedInWords = () => ` Your unsaved changes to the preset that is playing ${state.backups
  ? `will only be kept${keptIn()}` : "will be lost"}.`;

let dropping = null; // the preset load whose changes were dropped, and how many the server had kept by then

/** Say so if the server could not keep what was dropped. Whoever dropped it was told otherwise. */
function tellDropped() {
  if (!dropping || (state.epoch === dropping.epoch && state.edited && !state.problem)) return;
  const isKept = state.backups?.dropped !== dropping.count;
  dropping = null;
  if (!isKept && !state.problem) say("Your unsaved changes could not be kept. The server's disk may be full.");
}

/**
 * Load a preset, and `look` at it on the Live page once it is there, start the `track` with this ID, or have the `song`
 * of a set list on. Says whether the pedal was asked already.
 */
function load(index, look = false, track = null, song = null) {
  if (isHeld()) return false;
  steps = toPlay = null; // a song that the pedal was asked for still comes, whatever is answered below
  const go = (more) => {
    toShow = look ? index : null;
    const { preset: from, epoch } = state;
    const since = Date.now();
    requested = more?.discard ? null : { index, look, track, song, from, epoch, since };
    toPlay = track && { index, track, from, epoch, since };
    songNext = song && { ...song, preset: index, epoch, since };
    const isSent = send({ type: "select_preset", index, ...more });
    if (!isSent) songNext = null;
    return isSent;
  };
  if (state.edited) {
    wanted = go;
    wantedEpoch = state.epoch;
    const { label, name } = presets[index];
    $("discard-text").textContent = `“${presets[state.preset].name}” has changes that are not saved. `
      + `If you load ${asOnPedal(label)} ${name} without saving,`
      + ` they are ${state.backups ? `kept${keptIn()}` : "lost"}.`;
    // With the list open, a small screen has no room for the words above, so the buttons say which one comes next.
    $("save-first").textContent = `Save, then load ${asOnPedal(label)}`;
    $("lose").textContent = `Load ${asOnPedal(label)} without saving`;
    // Only the version that is playing can be saved, or compared.
    $("save-first").disabled = $("show-changes").hidden = state.comparing;
    hideChanges();
    $("discard").showModal();
    return false;
  }
  return go();
}

/**
 * Ask about changes that the server only heard of when this phone had already asked for another preset, such as a knob
 * that was turned on the pedal just before. Nothing was loaded then.
 */
function askAfterAll() {
  if (!requested) return;
  const { index, look, track, song, from, epoch, since } = requested;
  const isOver = state.problem || Date.now() - since > ANSWER;
  if (!isOver && !state.edited && state.epoch === epoch) return;
  requested = null;
  if (isOver || !state.edited || state.preset !== from) return;
  $("message").hidden = true; // the question says it too
  load(index, look, track, song);
}

/** Start the track that waits for its preset, now that the pedal has loaded that one. */
function playAwaited() {
  if (!toPlay) return;
  const { index, track, from, epoch, since } = toPlay;
  const isOver = state.problem || Date.now() - since > ANSWER;
  // A busy pedal says at first that it loads, and only then which one.
  if (!isOver && (state.epoch === epoch || state.preset === from)) return;
  toPlay = null;
  // If it is another one, somebody else has chosen it.
  if (!isOver && state.preset === index) send({ type: "play_track", id: track });
}

/**
 * Go to the next preset or the one before. The pedal takes a moment to load one, so a tap in the
 * meantime goes on from where the taps before it lead, and not from what is still playing.
 */
function stepPreset(by) {
  if (steps && Date.now() - steps.since > ANSWER) steps = null;
  const to = ((steps?.to ?? state.preset) + by + presets.length) % presets.length;
  if (steps) steps.to = to;
  else stepTo(to);
}

/** Have the pedal load this one, and remember that it was asked. */
function stepTo(to) {
  const { epoch, preset } = state;
  // Offline, the pretend pedal is there already.
  if (load(to) && state.epoch === epoch) steps = { from: preset, asked: to, to, epoch, since: Date.now() };
}

/** Once the pedal has loaded a preset, go where the taps since then lead, past those in between. */
function goOnStepping() {
  if (!steps) return;
  const { from, asked, to, epoch, since } = steps;
  const isLate = Date.now() - since > ANSWER;
  // A busy pedal says at first that it loads, and only then which one.
  if (!state.problem && !isLate && (state.epoch === epoch || state.preset === from)) return;
  steps = null;
  // If it is another one, somebody else has chosen it. And nothing old counts once the pedal is back.
  if (state.preset === asked && to !== asked && !state.problem && !isLate) stepTo(to);
}

$("previous").onclick = () => stepPreset(-1);
$("next").onclick = () => stepPreset(1);

/** Close the list of what is not saved. */
function hideChanges() {
  comparedIn = null;
  listings += 1;
  $("discard-changes").hidden = $("discard-note").hidden = true;
  $("show-changes").textContent = "Show what changed";
  $("show-changes").setAttribute("aria-expanded", "false");
}

/** Keep that list up to date, as somebody can still turn a knob. It is only about the snapshot it was opened in. */
function drawDiscard() {
  if (comparedIn === null) return;
  if (state.comparing || state.snapshot !== comparedIn) hideChanges();
  else drawChanges("discard");
}

$("show-changes").onclick = async () => {
  if (comparedIn !== null) {
    hideChanges();
    return;
  }
  const { snapshot } = state;
  listings += 1;
  const listing = listings;
  const saved = await readSaved();
  // The question can be about something else by now, or closed.
  if (listing !== listings || !$("discard").open || state.comparing || state.snapshot !== snapshot) return;
  savedVersion = saved ?? null;
  listedChanges = "";
  comparedIn = snapshot;
  drawChanges("discard");
  $("discard-changes").style.height = "";
  $("discard-changes").hidden = $("discard-note").hidden = false;
  // From here on it keeps its height and scrolls, so that no news moves the buttons under a finger.
  $("discard-changes").style.height = `${$("discard-changes").offsetHeight}px`;
  $("show-changes").textContent = "Hide what changed";
  $("show-changes").setAttribute("aria-expanded", "true");
};

$("keep").onclick = () => $("discard").close();
$("lose").onclick = () => {
  if (isHeld()) return;
  $("discard").close();
  wanted({ discard: true });
};
$("save-first").onclick = () => {
  if (isHeld()) return;
  $("discard").close();
  saving = true;
  goOn = wanted;
  send({ type: "save", epoch: wantedEpoch });
  draw();
};

$("cancel-remove").onclick = () => $("remove").close();
