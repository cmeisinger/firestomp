/* The note of a preset, its name, and its snapshots. */

/* ---------- Renaming ---------- */

/** A name as typed. A phone's keyboard curls quotes, and the pedal cannot show that. */
const straight = (name) => name.replace(/[‘’]/g, "'").replace(/[“”]/g, '"').trim();

const MOST_SAID = 60; // letters of a note that somebody else wrote, in what is said about it

let notes = {}; // by place in the list
let noting = 0; // the slot of the preset that is written about
let about = {}; // the name of that preset, and the note that the words are to replace
const drafts = new Map(); // words that were typed and not kept yet, as the connection may be lost meanwhile
let noted = null; // the preset whose note was just kept here, until that shows

/** Which words are about this preset. Another one can be in its slot later. */
const draftKey = (index, name) => `${index} ${name}`;
const forgetDraft = () => drafts.delete(draftKey(noting, about.name));

/** What was written down about the preset that is playing, or a way to do so. */
function drawNote() {
  const note = notes[state.preset] ?? "";
  for (const [key, { index, text }] of drafts) {
    if (text.trim() === (notes[index] ?? "")) drafts.delete(key); // it was kept
  }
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
  const draft = drafts.get(draftKey(index, name));
  about = { name, note: draft ? draft.over : notes[index] ?? "" };
  $("note-text").value = draft ? draft.text : notes[index] ?? "";
  $("note-draft").hidden = !draft;
  $("note").showModal();
};
$("note-text").oninput = () => {
  drafts.set(draftKey(noting, about.name), { index: noting, over: about.note, text: $("note-text").value });
};
$("cancel-note").onclick = () => {
  forgetDraft();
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
    const draft = drafts.get(draftKey(noting, name));
    if (draft) draft.over = there;
    const letters = [...there];
    // All of a long one would push the buttons out of sight on a small phone.
    const start = letters.length > MOST_SAID ? `${letters.slice(0, MOST_SAID).join("").trim()}…` : there;
    say(there ? `Somebody changed this note to “${start}”. Tap Keep again to replace that.`
      : "Somebody deleted this note. Tap Keep again to write yours.", false, true);
    return;
  }
  $("note").close();
  if (note === there) {
    forgetDraft();
    return;
  }
  noted = noting;
  // The server compares once more, as somebody else can keep one in the same moment.
  send({ type: "set_note", index: noting, note, was: there }, () => {
    noted = null;
    $("note").showModal();
  });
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
