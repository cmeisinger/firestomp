/* The Presets page: finding, moving and deleting presets, and favorites. */

/** Whether nobody uses this slot. One called New Preset can still have a sound in it. */
const isNew = (preset) => Boolean(preset?.unused);

/** A preset in a sentence on what is replaced. One that nobody named can still be somebody's sound. */
const replacedInWords = (preset) => `“${preset?.name}”${preset?.name.trim() === "New Preset" && !isNew(preset)
  ? " with a sound in it" : ""}`;

let showNew = recall("show-new-presets") === "yes";
let listedFor = null; // the preset that was playing when the list was drawn

let favorites = new Set(); // by place in the list
let onlyFavorites = recall("only-favorites") === "yes";

/** List every preset, or only the starred ones. */
function showOnly(which) {
  onlyFavorites = which;
  remember("only-favorites", which ? "yes" : "no");
  drawPresetList();
  scrollTo(0, 0);
}
$("show-all").onclick = () => showOnly(false);
$("show-favorites").onclick = () => showOnly(true);

$("toggle-new").onclick = () => {
  showNew = !showNew;
  remember("show-new-presets", showNew ? "yes" : "no");
  drawPresetList();
};

/** Another preset may be playing. The list only changes if one with a hidden name comes or goes. */
function followPreset() {
  const hasHiddenName = (index) => isNew(presets.find((p) => p.index === index));
  const isMoved = state.preset !== listedFor;
  if (isMoved && !showNew && (hasHiddenName(state.preset) || hasHiddenName(listedFor))) drawPresetList();
  else markPreset();
}

/** Remember which button of a list has the focus, before it is drawn again. The result gives it back: to the same
 *  button, or to what is in its place if that is gone. */
function keepFocus(list) {
  const before = [...list.querySelectorAll("button")];
  const { activeElement: focused } = document;
  const at = before.indexOf(focused);
  if (at < 0) return () => {};
  const own = ["star", "index", "song", "change", "list", "version"].find((key) => key in focused.dataset);
  return () => {
    const same = own && `[data-${own}="${focused.dataset[own]}"]`;
    const now = [...list.querySelectorAll("button")];
    ((same && list.querySelector(same)) || now[Math.min(at, now.length - 1)])?.focus({ preventScroll: true });
  };
}

/** The presets that match what is asked for, a bank to a row. */
function drawPresetList() {
  if (carried?.listed) stopCarrying(); // what it was carried over is replaced
  listedFor = state?.preset ?? null;
  const giveBack = keepFocus($("preset-list"));
  $("show-all").ariaPressed = String(!onlyFavorites);
  $("show-favorites").ariaPressed = String(onlyFavorites);
  const find = $("search").value.trim();
  const matching = presets.filter((p) => hasWords(`${asOnPedal(p.label)} ${p.name}`, find)
    && (!onlyFavorites || favorites.has(p.index)));
  // The one playing always shows, so the list never loses its place. So do favorites.
  // An empty slot is as good a place as any to move one to.
  const isKept = (p) => isMoving || !isNew(p) || p.index === listedFor || favorites.has(p.index)
    || isEditedHere(p.index);
  const canHide = matching.filter((p) => !isKept(p)).length;
  const found = matching.filter((p) => showNew || isKept(p));
  $("no-match").hidden = found.length > 0 || !presets.length;
  $("no-match").textContent = whyEmpty(canHide, find);
  $("toggle-new").hidden = !canHide;
  $("toggle-new").textContent = `${showNew ? "Hide" : "Show"} ${plural(canHide, "New Preset")}`;
  const banks = groupBy(found, (preset) => preset.label.slice(0, -1));
  // These leave gaps, so close them up instead of showing bank by bank.
  const groups = find || onlyFavorites ? [found] : [...banks.values()];
  $("preset-list").replaceChildren(...groups.filter((group) => group.length)
    .map((group) => element("div", { className: "bank" }, ...group.map(slotTile))));
  markPreset();
  giveBack();
}

let isDeleting = false; // tapping a preset in the list deletes it instead of loading it

/** Start or stop choosing presets to delete. */
function chooseDeleted(on) {
  isDeleting = on;
  $("deleting").hidden = !on;
  $("preset-list").classList.toggle("deleting", on);
  $("choose-deleted").textContent = on ? "Done" : "Delete…";
}
$("choose-deleted").onclick = () => {
  chooseMoved(false);
  chooseDeleted(!isDeleting);
  drawPresetList();
};

let deletingEpoch = null; // the preset load the question is about, if it is about what is playing

/** Ask before emptying a slot. */
function askToDelete({ index, label, name }) {
  const loses = state.edited && index === state.preset;
  $("delete-title").textContent = `Delete ${asOnPedal(label)} ${name}?`;
  const onServer = state.simulated
    ? "The pretend pedal has it again when the server restarts."
    : "This empties the slot on the pedal. A copy is kept on the server first, so you can put it back from Backups.";
  $("delete-text").textContent = (offline
    ? "This only changes the copy that you see offline, not your pedal." : onServer)
    + (isEditedHere(index) ? " Everything you changed in it on this phone will be lost."
      : loses ? droppedInWords() : "");
  $("confirm-delete").onclick = () => {
    $("delete").close();
    send({ type: "delete_preset", index, name, discard: loses });
  };
  $("delete").showModal();
}
$("cancel-delete").onclick = () => $("delete").close();
$("delete").onclose = () => { deletingEpoch = null; };
$("open-delete").onclick = () => {
  deletingEpoch = state.epoch;
  askToDelete(presets[state.preset]);
};

let isMoving = false; // tapping a preset in the list picks it to move, or the slot to move it to
let toMove = null; // the one that was picked
let moveAsked = null; // the version of the backups when a move was asked for here

/** Start or stop choosing a preset to move, for whoever cannot drag. */
function chooseMoved(on) {
  isMoving = on;
  pickToMove(null);
  $("moving-preset").hidden = !on;
  $("choose-moved").textContent = on ? "Done" : "Move…";
}
$("choose-moved").onclick = () => {
  chooseDeleted(false);
  chooseMoved(!isMoving);
  drawPresetList();
};

/** Note which preset is to be moved, and say what to tap next. */
function pickToMove(index) {
  toMove = index;
  $("moving-preset").textContent = index === null ? "Tap the preset to move."
    : `Tap the slot for ${presets[index].name}, or tap it again to choose another.`;
}

/** A tap while moving: the preset to move, and then where it goes. */
function tapToMove(index) {
  if (toMove === null || toMove === index) {
    pickToMove(toMove === null ? index : null);
    drawPresetList();
  } else {
    askToMove(toMove, index);
  }
}

/** Where the preset in this slot is after a move, as the server works it out. */
function nowIn({ from, to, swap }, index) {
  if (index === from) return to;
  if (swap) return index === to ? from : index;
  if (from < index && index <= to) return index - 1;
  return to <= index && index < from ? index + 1 : index;
}

/** Ask what happens to the presets that are in the way. */
function askToMove(from, to) {
  const { name } = presets[from];
  const label = (index) => asOnPedal(presets[index].label);
  const isNext = Math.abs(from - to) === 1;
  const loses = (swap) => state.edited && nowIn({ from, to, swap }, state.preset) !== state.preset;
  // What the question says is lost. If more would be by the time of the answer, the server refuses.
  const lost = { room: loses(false), swap: loses(true) };
  const { epoch } = state;
  const there = presets[to];
  const go = (swap) => {
    if (isHeld()) return;
    $("move").close();
    const now = presets[to];
    if (now.name !== there.name || isNew(now) !== isNew(there)) {
      say(`${asOnPedal(now.label)} has ${replacedInWords(now)} now. Look again before you move anything there.`);
      return;
    }
    moveAsked = state.backups?.version ?? null;
    pickToMove(null);
    if (isMoving) drawPresetList();
    const discard = (swap ? lost.swap : lost.room) && state.epoch === epoch;
    send({ type: "move_preset", from, to, swap, name, discard });
  };
  const way = from < to ? ["up", from + 1, to] : ["down", to, from - 1];
  const words = [isNext ? `It changes places with “${presets[to].name}”.`
    : `Make room: everything from ${label(way[1])} to ${label(way[2])} goes ${way[0]} one slot.`
      + ` Swap: only “${presets[to].name}” moves, to ${label(from)}.`];
  if (!state.simulated) {
    words.push("What is replaced is copied to the server first, so you can put it back from Backups.");
  }
  if (lost.swap) words.push(droppedInWords().trim());
  else if (lost.room) words.push(`If you make room:${droppedInWords()}`);
  $("move-title").textContent = `Move ${label(from)} ${name} to ${label(to)}?`;
  $("move-text").textContent = words.join(" ");
  $("confirm-move").textContent = isNext ? "Move" : "Make room";
  $("confirm-move").onclick = () => go(false);
  $("confirm-swap").hidden = isNext;
  $("confirm-swap").onclick = () => go(true);
  $("move").showModal();
}
$("cancel-move-preset").onclick = () => $("move").close();

/** How far moving is, and how it went if it was asked for here. */
function drawMoving() {
  const backups = state?.backups;
  const isWriting = Number.isInteger(backups?.restoring);
  const isOver = moveAsked !== null && backups && backups.version !== moveAsked;
  $("move-status").hidden = !isWriting && !isOver;
  if (isWriting) write("move-status", backupsInWords(backups));
  else if (isOver) write("move-status", asOnPedal(backups.problem ?? backups.restored ?? ""));
}

/** What to say when no preset is listed. */
function whyEmpty(hidden, find) {
  if (hidden) return "Only New Presets match, and they are hidden.";
  if (!onlyFavorites) return "No presets match.";
  return find ? "No favorites match." : "No favorites yet. Tap All, then the star on a preset to add it here.";
}

/** One preset in the list, with its star. */
function slotTile(preset) {
  const { index, name } = preset;
  const label = asOnPedal(preset.label);
  const button = element("button", { type: "button" },
    element("span", { className: "label", textContent: label }),
    element("span", { className: "title", textContent: name }),
    ...isEditedHere(index) ? [element("span", { className: "here", textContent: "Changed here" })] : []);
  button.dataset.index = index;
  if (isDeleting) {
    button.ariaLabel = `Delete ${label} ${name}`;
    button.onclick = () => askToDelete(preset);
    return element("div", { className: "slot-tile" }, button);
  }
  if (isMoving) {
    button.ariaLabel = toMove === null || toMove === index ? `Move ${label} ${name}` : `To ${label} ${name}`;
    button.ariaPressed = String(toMove === index);
    button.onclick = () => tapToMove(index);
    return element("div", { className: "slot-tile" }, button);
  }
  button.onclick = () => {
    // If it is playing already, that also shows any edits.
    goTo(index);
  };
  const starred = favorites.has(index);
  const star = element("button", {
    type: "button", className: "star", textContent: starred ? "★" : "☆",
    ariaLabel: `Favorite ${label} ${name}`, ariaPressed: String(starred), disabled: keepsEdits(),
    onclick: () => send({ type: "set_favorite", index, starred: !starred }),
  });
  star.dataset.star = index;
  return element("div", { className: "slot-tile" }, button, star);
}

/** News comes many times a second, so this leaves the buttons in place. */
function markPreset() {
  if (!state) return;
  $("choose-deleted").hidden = state.read_only;
  $("choose-moved").hidden = state.read_only || keepsEdits();
  for (const button of $("preset-list").querySelectorAll("[data-index]")) {
    button.ariaCurrent = Number(button.dataset.index) === state.preset ? "true" : null;
    button.disabled = state.read_only || (isDeleting && isNew(presets[button.dataset.index]));
  }
}

$("search").oninput = () => {
  drawPresetList();
  scrollTo(0, 0);
};
