/* The note of a preset, its name, and its snapshots. */

/* ---------- Renaming ---------- */

/** A name as typed. A phone's keyboard curls quotes, and the pedal cannot show that. */
const straight = (name) => name.replace(/[‘’]/g, "'").replace(/[“”]/g, '"').trim();

let notes = {}; // by place in the list
let noting = 0; // the slot of the preset that is written about
let about = {}; // the name of that preset, and the note that the words are to replace
let draft = null; // words that were typed and not kept yet, as the connection may be lost while somebody writes
let noted = null; // the preset whose note was just kept here, until that shows

/** What was written down about the preset that is playing, or a way to do so. */
function drawNote() {
  const note = notes[state.preset] ?? "";
  if (draft && draft.text.trim() === (notes[draft.index] ?? "")) draft = null; // it was kept
  if (noted !== state.preset) noted = null; // too late to go there
  const isNew = noted !== null && note !== $("open-note").textContent;
  $("open-note").textContent = note;
  $("open-note").hidden = !note;
  $("add-note").hidden = Boolean(note) || keepsEdits();
  $("open-note").disabled = keepsEdits(); // the server has them
  if (!isNew) return;
  // It is written at the bottom of the page and shown at the top, so go where it is, or where it was.
  noted = null;
  const button = note ? $("open-note") : $("add-note");
  button.scrollIntoView({ block: "center" });
  button.focus({ preventScroll: true });
}

$("open-note").onclick = $("add-note").onclick = () => {
  const { index, label, name } = presets[state.preset];
  noting = index;
  $("note-title").textContent = `Note for ${asOnPedal(label)} ${name}`;
  const isLeft = draft !== null && draft.index === index && draft.name === name;
  about = { name, note: isLeft ? draft.over : notes[index] ?? "" };
  $("note-text").value = isLeft ? draft.text : notes[index] ?? "";
  $("note-draft").hidden = !isLeft;
  $("note").showModal();
};
$("note-text").oninput = () => {
  draft = { index: noting, name: about.name, over: about.note, text: $("note-text").value };
};
$("cancel-note").onclick = () => {
  draft = null;
  $("note").close();
};
$("note-form").onsubmit = (event) => {
  event.preventDefault();
  if (isHeld()) return;
  // Another phone can move presets or write here meanwhile. Nobody keeps a copy of a note, so nothing is replaced.
  const { label, name } = presets[noting];
  const there = notes[noting] ?? "";
  const note = $("note-text").value.trim();
  if (name !== about.name) {
    say(`${asOnPedal(label)} has “${name}” now. Copy your words, tap Cancel, and add them to the right preset.`,
      false, true);
    return;
  }
  if (there !== about.note && there !== note) {
    about.note = there;
    if (draft) draft.over = there;
    say(there ? `Somebody changed this note to “${there}”. Tap Keep again to replace that.`
      : "Somebody deleted this note. Tap Keep again to write yours.", false, true);
    return;
  }
  $("note").close();
  if (note === there) {
    draft = null;
    return;
  }
  noted = noting;
  send({ type: "set_note", index: noting, note }, () => $("note").showModal());
};

// `again` brings back the question that was answered last, in case that command is refused.
let named = null;
let commands = 0; // how many had a number, to know which one is answered

/** Let a name that was refused be corrected instead of typed again. */
function nameAgain() {
  named?.again();
  named = null;
}

let renamingEpoch = 0; // the preset load the question was asked about

$("open-rename").onclick = () => {
  const { label, name } = presets[state.preset];
  renamingEpoch = state.epoch;
  $("rename-title").textContent = `Rename ${asOnPedal(label)}`;
  $("rename-text").hidden = !state.edited;
  $("new-name").value = name;
  $("rename").showModal();
  $("new-name").select();
};
$("cancel-rename").onclick = () => $("rename").close();
$("rename-form").onsubmit = (event) => {
  event.preventDefault();
  $("rename").close();
  const name = straight($("new-name").value);
  if (name === presets[state.preset].name) return;
  send({ type: "rename", epoch: renamingEpoch, name }, () => {
    if (state.epoch === renamingEpoch) $("rename").showModal();
  });
};

/* ---------- Changing a snapshot ---------- */

let asked = {}; // the snapshot in the question, and the preset load it is of

$("open-snapshot").onclick = () => {
  const { epoch, snapshot, snapshots } = state;
  asked = { epoch, snapshot };
  $("snapshot-title").textContent = `Snapshot ${snapshot + 1}: ${snapshots[snapshot]}`;
  $("snapshot-name").value = snapshots[snapshot];
  $("snapshot-copies").replaceChildren(...snapshots.flatMap((name, to) => {
    if (to === snapshot) return [];
    const textContent = name || `Snapshot ${to + 1}`;
    const onclick = () => {
      $("snapshot").close();
      if (send({ type: "copy_snapshot", epoch, from: snapshot, to })) say(`Copying to ${textContent}`, true);
    };
    return [element("button", { type: "button", textContent, onclick })];
  }));
  $("snapshot").showModal();
};
$("close-snapshot").onclick = () => $("snapshot").close();
$("snapshot-form").onsubmit = (event) => {
  event.preventDefault();
  $("snapshot").close();
  const name = straight($("snapshot-name").value);
  const { epoch, snapshot: index } = asked;
  if (name === state.snapshots[index]) return;
  send({ type: "rename_snapshot", epoch, index, name }, () => {
    if (state.epoch === epoch && state.snapshot === index) $("snapshot").showModal();
  });
};
