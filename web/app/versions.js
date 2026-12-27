/* Earlier versions of a preset, and copying it to another slot. */

/* ---------- Earlier versions ---------- */

let versionsOf = null; // the slot whose versions are listed
let wantedVersion = null; // the version that was asked for and does not play yet, and `then`, when it was like that
let askedAt = null; // the version of the backups when one was put back or copied from here

/** List how the preset in this slot once was, to put one of those back. */
$("open-versions").onclick = async () => {
  const { index, label } = presets[state.preset];
  versionsOf = index;
  $("versions-title").textContent = `Earlier versions of ${asOnPedal(label)}`;
  $("versions-text").textContent = "Looking for them…";
  $("version-list").replaceChildren();
  $("versions").showModal();
  $("close-versions").focus({ preventScroll: true });
  await listVersions();
};
$("close-versions").onclick = () => $("versions").close();

/** Ask the server for the versions of that slot, and list them. */
async function listVersions() {
  const index = versionsOf;
  const versions = await ask(`/versions/${index}`);
  if (!$("versions").open || versionsOf !== index) return;
  $("versions-text").textContent = versionsInWords(versions);
  $("version-list").replaceChildren(...(versions ?? []).map((version) => versionRow(presets[index], version)));
  drawVersions();
}

/** Mark the version that is playing, and say so if somebody asked for it. */
function drawVersions() {
  for (const row of $("version-list").children) {
    row.querySelector(".playing").hidden = row.dataset.version !== state.version;
  }
  if (!wantedVersion || wantedVersion.id !== state.version) return;
  say(`This is ${wantedVersion.then}. Save keeps it. Undo goes back one step.`, true);
  wantedVersion = null;
  // What was playing may have joined them.
  if ($("versions").open) listVersions();
}

/** What the list of versions says about itself. */
function versionsInWords(versions) {
  if (!versions) return "They could not be loaded. Try again.";
  const kept = "The server keeps one when you save here or make a backup, and not when you save on the pedal"
    + " itself.";
  // A copy is made right before a save, so its time is that of the save which replaced it.
  const unsaved = versions.some((version) => version.unsaved) ? " One that was never saved is how it was then." : "";
  return versions.length
    ? `Tap one to hear it or put it back. Each is how it was just before that time.${unsaved} ${kept}`
    : `There are none yet. ${kept}`;
}

/** One version, which a tap plays or puts back after a question. */
function versionRow({ index, label, name: now }, { id, taken, name, unsaved }) {
  const place = asOnPedal(label);
  const then = `${place} as it was ${unsaved ? "on" : "before"} ${when(taken)}`;
  const hear = () => {
    $("restore").close();
    wantedVersion = { id, then };
    edit({ type: "hear_version", backup: id });
  };
  const row = element("button", {
    type: "button",
    onclick: () => confirmRestore(then, `“Put back” saves “${name}” in ${place}, in place of “${now}”.`,
      { index, id, hear }),
  }, element("span", { textContent: when(taken) }),
  element("span", { className: "what", textContent: unsaved ? `${name} · Never saved` : name }),
  element("span", { className: "playing", textContent: "Playing now", hidden: true }));
  row.dataset.version = id;
  return row;
}

/** Say how putting one back, or copying one, is going. */
function tellOutcome() {
  const { backups } = state;
  if (askedAt === null || !backups) return;
  if (backups.restoring !== null) say("Writing to the pedal… Leave it alone until this is done.", true);
  else if (backups.version !== askedAt) {
    askedAt = null;
    // A server that was started again knows nothing about it.
    const isGood = backups.problem === null && backups.restored !== null;
    say(backups.problem ?? backups.restored ?? "The server was restarted. Look whether it was done.", isGood);
  }
}

/* ---------- Copying a preset ---------- */

let copyOf = null; // the slot that is copied

/** Ask which unused slot gets a copy of the preset that is playing. */
$("open-copy").onclick = () => {
  const { index, label, name } = presets[state.preset];
  const hasRoom = listUnused($("copy-slot"), index);
  copyOf = index;
  $("copy-title").textContent = `Copy ${asOnPedal(label)} ${name}?`;
  $("copy-slot").hidden = $("confirm-copy").hidden = !hasRoom;
  const edits = state.edited ? " Your unsaved changes do not go along: it is copied as it was last saved." : "";
  $("copy-text").textContent = hasRoom ? "It stays here as well. Only slots called New Preset are listed,"
    + ` and one with a sound in it is never replaced.${edits}`
    : "Every slot has a preset. Delete one that you do not need first.";
  nameCopy();
  $("copy").showModal();
};

/** The button says where it goes. */
function nameCopy() {
  $("confirm-copy").textContent = `Copy to ${$("copy-slot").selectedOptions[0]?.textContent}`;
}
$("copy-slot").onchange = nameCopy;
$("cancel-copy").onclick = () => $("copy").close();
$("confirm-copy").onclick = () => {
  const to = Number($("copy-slot").value);
  const { name } = presets[copyOf];
  $("copy").close();
  if (!send({ type: "copy_preset", from: copyOf, to, name })) return;
  // Only a real pedal takes a while, and says when it is done.
  if (state.backups) askedAt = state.backups.version;
  else say(`${name} is in ${presets[to].label} now too.`, true);
};
