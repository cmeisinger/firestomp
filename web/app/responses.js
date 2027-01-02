/* The Impulse responses page. */

const RESPONSE_SLOTS = 128;
const LONGEST_RESPONSE_NAME = 35;

let coming = []; // sound files the server has made ready, each with its number there
let goal = null; // the slot whose IR is to be replaced by the file being chosen
let listedResponses = null; // what the list on screen was drawn from

/** What the pedal's screen calls a slot for an IR. */
const responseLabel = (slot) => `IR ${slot + 1}`;
const responseIn = (slot) => state.responses.find((r) => r.slot === slot);

/** The IRs on the pedal, and how writing them goes. */
function drawResponses() {
  const { responses, backups, read_only: isLocked } = state;
  const isBusy = Boolean(backups) && (backups.running !== null || backups.restoring !== null);
  $("choose-responses").hidden = isLocked || Boolean(offline);
  $("choose-responses").disabled = $("install-new").disabled = isBusy;
  $("responses-progress").hidden = !isBusy;
  $("responses-progress").value = backups?.running ?? backups?.restoring ?? 0;
  write("responses-status", responsesInWords(responses, backups, isBusy));
  if (isBusy) for (const id of ["response", "unload"]) $(id).close();
  const drawnFrom = JSON.stringify([responses, isBusy, isLocked]);
  if (drawnFrom === listedResponses) return;
  listedResponses = drawnFrom;
  const giveBack = keepFocus($("response-list"));
  $("response-list").replaceChildren(...responses.map((response) =>
    element("button", { type: "button", disabled: isBusy || isLocked, onclick: () => openResponse(response) },
      element("span", { textContent: response.name }),
      element("span", { className: "what", textContent: responseLabel(response.slot) }))));
  giveBack();
  if (coming.length) drawComing();
}

/** How many there are, and how writing them goes, in words. */
function responsesInWords(responses, backups, isBusy) {
  if (offline) return "The pedal keeps these. Connect to it to see them.";
  if (isBusy) return backupsInWords(backups);
  const count = `${responses.length} of ${RESPONSE_SLOTS} slots are used.`;
  return [backups?.problem, backups?.restored, count].filter(Boolean).join(" ");
}

/** Let somebody choose files, for one slot or for any. */
function chooseResponses(slot) {
  goal = slot;
  $("response-files").multiple = slot === null;
  $("response-files").click();
}
$("choose-responses").onclick = () => chooseResponses(null);

/** Have the server make each file ready, and ask where they go. */
$("response-files").onchange = async () => {
  const files = [...$("response-files").files];
  const slot = goal;
  const side = $("stereo-side").value;
  const [ready, refused] = [[], []];
  for (const file of files) {
    const answer = await askForFile(`/responses?side=${side}`, { method: "POST", body: file },
      (problem) => refused.push(`${file.name}: ${problem}`));
    if (answer) ready.push({ ...JSON.parse(answer), side, name: nameFrom(file.name) });
  }
  if (refused.length) say(refused.join(" "), false, refused.length > 1); // a list takes a while to read
  $("response-files").value = ""; // so that the same one can be chosen again
  if (!ready.length) return;
  const isFree = (place) => !responseIn(place);
  const free = Array.from({ length: RESPONSE_SLOTS }, (_, place) => place).filter(isFree);
  coming = ready.slice(0, RESPONSE_SLOTS).map((file, at) => ({ ...file, slot: slot ?? free[at] ?? at }));
  drawComing();
  $("new-responses").scrollIntoView({ block: "nearest" });
};

/** A name for an IR, from that of its file. The pedal only shows plain letters. */
const nameFrom = (file) =>
  file.replace(/\.\w+$/, "").replace(/[^ -~]/g, "").trim().slice(0, LONGEST_RESPONSE_NAME).trim() || "IR";

/** The files that were chosen, each with its name and slot to change. */
function drawComing() {
  $("new-responses").hidden = !coming.length;
  $("new-list").replaceChildren(...coming.map(comingRow));
  tellComing();
}

/** One file that was chosen. */
function comingRow(file) {
  const name = element("input", {
    className: "search", value: file.name, maxLength: LONGEST_RESPONSE_NAME, required: true, ariaLabel: "Name",
    autocomplete: "off", spellcheck: false, oninput: () => { file.name = name.value; },
  });
  const select = element("select", {
    className: "search", ariaLabel: `Slot for ${file.name}`,
    onchange: () => {
      file.slot = Number(select.value);
      tellComing();
    },
  }, ...Array.from({ length: RESPONSE_SLOTS }, (_, slot) => element("option", {
    value: slot, textContent: `${responseLabel(slot)} ${responseIn(slot)?.name ?? "(free)"}`,
  })));
  select.value = file.slot;
  const used = { left: "The left channel is", right: "The right channel is", mix: "A mix of both channels is" };
  const words = `This file is stereo. ${used[file.side]} used, as chosen under Presets and IRs.`;
  return element("div", { className: "new-response" }, name, select,
    ...file.is_stereo ? [element("div", { className: "now", textContent: words })] : []);
}

/** Say what is replaced, or why it cannot be done like this. */
function tellComing() {
  const slots = coming.map((file) => file.slot);
  const isTwice = new Set(slots).size < slots.length;
  const replaced = slots.map(responseIn).filter(Boolean).map((r) => r.name);
  let words = "Nothing on the pedal is replaced.";
  if (isTwice) words = "Two files cannot go in the same slot.";
  else if (replaced.length) {
    words = `This replaces ${replaced.join(", ")}, also in presets that use it. It is copied to the server first, so`
      + " you can put it back from Backups.";
  }
  $("new-text").textContent = words;
  $("install-new").setCustomValidity(isTwice ? words : "");
}

$("cancel-new").onclick = () => {
  coming = [];
  drawComing();
};
$("new-responses").onsubmit = (event) => {
  event.preventDefault();
  const files = coming.map(({ id, slot, name }) => ({ file: id, slot, name: straight(name) }));
  const chosen = coming;
  coming = [];
  drawComing();
  scrollTo(0, 0);
  send({ type: "install_responses", files }, () => {
    coming = chosen;
    drawComing();
  });
};

/** Offer what can be done with one of them. */
function openResponse({ slot, name }) {
  $("response-title").textContent = `${responseLabel(slot)}: ${name}`;
  $("response-name").value = name;
  $("response-form").onsubmit = (event) => {
    event.preventDefault();
    $("response").close();
    const now = straight($("response-name").value);
    if (now === name) return;
    send({ type: "rename_response", slot, was: name, name: now }, () => $("response").showModal());
  };
  $("replace-response").onclick = () => {
    $("response").close();
    chooseResponses(slot);
  };
  $("delete-response").onclick = () => {
    $("response").close();
    $("unload-title").textContent = `Delete ${name}?`;
    $("confirm-unload").onclick = () => {
      $("unload").close();
      send({ type: "delete_response", slot, name });
    };
    $("unload").showModal();
  };
  $("response").showModal();
}
$("close-response").onclick = () => $("response").close();
$("cancel-unload").onclick = () => $("unload").close();
