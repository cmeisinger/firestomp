/* The Files page: presets and setlists to and from files. */

let isExporting = false;
let found = null; // the file that was chosen, as the server read it
let placing = null; // the place in the file of the preset to import, or `null` for all

/** Offer every slot in a menu, with this one chosen. */
function listSlots(select, chosen) {
  select.replaceChildren(...presets.map(({ index, label, name }) =>
    element("option", { value: index, textContent: `${asOnPedal(label)} ${name}` })));
  select.value = chosen;
}

/** Which of this can be used now, and how importing goes. */
function drawFiles() {
  const { backups } = state;
  const isBusy = Boolean(backups) && (backups.running !== null || backups.restoring !== null);
  $("export-choices").hidden = !backups;
  if (!backups) write("export-status", "Exporting needs a real pedal.");
  else if (!isExporting && $("export-status").textContent.endsWith("real pedal.")) write("export-status", "");
  for (const button of [$("export-one"), $("export-all")]) button.disabled = isBusy || isExporting;

  $("choose-file").hidden = !backups || state.read_only;
  $("import-found").hidden = !found || $("choose-file").hidden;
  $("import-progress").hidden = !isBusy;
  $("import-progress").value = backups?.running ?? backups?.restoring ?? 0;
  for (const button of $("files").querySelectorAll("[data-import]")) button.disabled = isBusy;
  write("import-status", importInWords(backups, isBusy));
}

/** How importing goes, in words. */
function importInWords(backups, isBusy) {
  if (!backups) return "Importing needs a real pedal.";
  if (state.read_only) return "This server only looks at the pedal, so nothing can be imported.";
  return isBusy ? backupsInWords(backups) : asOnPedal([backups.problem, backups.restored].filter(Boolean).join(" "));
}

/** Fetch what the server makes of something, or say why it cannot. `null` then. */
async function askForFile(address, options = OWN_MARK, tell = say) {
  let answer;
  try {
    // A setlist starts with a space for each preset read, to show that it is on its way.
    answer = (await (await fetch(address, options)).text()).trimStart();
  } catch {
    tell("The server did not answer. Try again.");
    return null;
  }
  try {
    const { problem } = JSON.parse(answer);
    if (!problem) return answer;
    tell(problem);
  } catch {
    tell("The server did not send all of it. Try again.");
  }
  return null;
}

/** Export something, and have the phone keep the file. */
async function exportAs(address, name, words) {
  isExporting = true;
  write("export-status", words);
  drawFiles();
  const file = await askForFile(address);
  isExporting = false;
  write("export-status", file ? `${name} is ready. Your browser keeps it with its downloads.` : "");
  drawFiles();
  if (!file) return;
  const href = URL.createObjectURL(new Blob([file], { type: "application/octet-stream" }));
  element("a", { href, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(href), 60000); // Safari still reads it after the click
}

$("export-one").onclick = () => {
  const { index, label: stored, name } = presets[$("export-preset").value];
  const label = asOnPedal(stored);
  // Some signs in a preset's name cannot be in a file's.
  exportAs(`/presets/${index}`, `${label} ${name.replace(/[^\w '&()+-]/g, "_")}.hlx`, `Reading ${label}…`);
};
$("export-all").onclick = () =>
  exportAs("/setlist", "HX Stomp XL setlist.hls", "Reading every preset… This takes a few seconds.");

$("choose-file").onclick = () => $("import-file").click();
$("import-file").onchange = async () => {
  const [file] = $("import-file").files;
  if (!file) return;
  found = null;
  drawFiles();
  const answer = await askForFile("/files", { method: "POST", body: file });
  $("import-file").value = ""; // so that the same one can be chosen again
  if (!answer) return;
  found = JSON.parse(answer);
  drawFound(file.name);
  drawFiles();
};

/** What comes along from a file, in words. */
function foundInWords({ presets: inside }) {
  if (inside.every((p) => p.is_exact)) return "Everything comes back as it was exported.";
  return "This file was not made by this app, so the blocks, their settings and the tempo come in, but not"
    + " snapshots, footswitches or anything else assigned. Listen to each preset before you rely on it.";
}

/** Show what is in the file that was chosen. */
function drawFound(name) {
  const { is_setlist: isSetlist, presets: inside } = found;
  $("import-name").textContent = isSetlist ? `${name}: ${plural(inside.length, "slot")}` : name;
  $("import-note").textContent = foundInWords(found);
  $("import-all").hidden = !isSetlist;
  $("import-all").textContent = `Import all ${inside.length}`;
  $("import-list").replaceChildren(...inside.flatMap((p, at) => (p.is_empty ? [] : [foundRow(p, at)])));
}

/** One preset in the file, with a button to import just that. */
function foundRow({ name, blocks, notes }, at) {
  const chain = blocks.map(title).join(", ") || "No blocks";
  const button = element("button", {
    type: "button", textContent: "Import", ariaLabel: `Import ${name}`, onclick: () => askWhere(at),
  });
  button.dataset.import = at;
  return element("div", { className: "stored" },
    element("div", {},
      element("div", { textContent: name }),
      ...[chain, ...notes].map((words) => element("div", { className: "now", textContent: words }))),
    button);
}

/** Ask which slot a preset goes to: the first that nobody uses, unless told otherwise. */
function askWhere(at) {
  placing = at;
  $("place-title").textContent = `Import ${found.presets[at].name}?`;
  listSlots($("place-slot"), presets.find(isNew)?.index ?? state.preset);
  $("place-slot").hidden = false;
  tellWhere();
  $("place").showModal();
}

$("import-all").onclick = () => {
  placing = null;
  $("place-title").textContent = "Replace your presets with this setlist?";
  $("place-slot").hidden = true;
  tellWhere();
  $("place").showModal();
};

/** The slot that was chosen, or `null` for all of them. */
const slotChosen = () => (placing === null ? null : Number($("place-slot").value));

/** Whether importing loses unsaved changes. A preset that has to be put together is played for that. */
function losesEdits() {
  const coming = placing === null ? found.presets : [found.presets[placing]];
  const last = coming.length - 1;
  const isReplaced = placing === null ? state.preset <= last : slotChosen() === state.preset;
  return state.edited && (isReplaced || coming.some((p) => !p.is_exact));
}

let told = null; // what the question says is lost

/** Say what importing replaces and loses. */
function tellWhere() {
  const slot = slotChosen();
  const ends = [0, Math.min(found.presets.length, presets.length) - 1];
  const [first, last] = ends.map((index) => asOnPedal(presets[index].label));
  const consequences = slot === null
    ? `Every slot from ${first} to ${last} becomes as in the file. Slots that are empty there`
      + " are emptied."
    : `This replaces ${replacedInWords(presets[slot])} in ${asOnPedal(presets[slot].label)}.`;
  $("place-text").textContent = `${consequences} What is replaced is copied to the server first, so you can put it`
    + ` back from Backups.${losesEdits() ? droppedInWords() : ""}`;
  // Somebody can build a sound there and never name it.
  told = JSON.stringify([$("place-text").textContent, slot === null || isNew(presets[slot])]);
}
$("place-slot").onchange = tellWhere;
$("cancel-place").onclick = () => $("place").close();
$("confirm-place").onclick = () => {
  const before = told;
  const slot = slotChosen();
  if (slot !== null) listSlots($("place-slot"), slot);
  tellWhere();
  if (told !== before) {
    say("Something has changed meanwhile. Read again what is replaced.");
    return;
  }
  $("place").close();
  scrollTo(0, 0);
  send({ type: "import", file: found.id, preset: placing, slot: slotChosen(), discard: losesEdits() });
};
