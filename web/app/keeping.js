/* Blocks that somebody kept with their knobs, to put them in any preset. */

let keptBlocks = []; // what the server has, in the order they were kept
let toKeep = { id: null, epoch: null }; // the block that is asked about, and the preset load it is in

/** What it has in it, as the pedal calls it. */
const gearOf = ({ gear, category }) => models.find((m) => m.name === gear && m.kind === category);

/** The kept ones that fit where a block is chosen for, and match the search. */
function keptFor(place, type, search) {
  if (offline) return [];
  const isLike = ({ category }) => !place.block || category === place.block.category;
  return keptBlocks.filter((kept) => isLike(kept) && (!type || gearOf(kept)?.category === type)
    && hasWords(`${kept.name} ${kept.gear} ${gearOf(kept)?.based_on ?? ""}`, search))
    .toSorted((a, b) => alphabetically(a.name, b.name));
}

/** One of them in the list, with a button for each way to use it and one to delete it. */
function keptRow(kept) {
  const m = gearOf(kept);
  // An amp comes back with a cab or without, as it was. Which side of an effect was in use cannot be seen.
  const all = m?.choices ?? [];
  const alike = all.filter((choice) => !isAmp(kept) || (choice.cab !== null) === Boolean(kept.cab));
  const ways = alike.length ? alike : all;
  const buttons = ways.map((choice) => {
    const label = ways.length > 1 ? choice.label : "Use";
    return element("button", {
      type: "button", textContent: label, ariaLabel: `${label}: ${kept.name}`,
      onclick: () => add(choice, m.name, kept),
    });
  });
  const forget = element("button", {
    type: "button", textContent: "Delete", ariaLabel: `Delete ${kept.name}`, onclick: () => askToForget(kept),
  });
  return element("div", { className: "model kept" },
    ...m ? picture(m) : [element("span")],
    element("div", {},
      element("div", { textContent: kept.name }),
      element("div", { className: "helix", textContent: m ? title(m) : `${kept.gear} is not on this pedal` }),
      element("div", { className: "ways" }, ...buttons, forget)));
}

/** All of them that fit, under a heading of their own. */
function keptRows(place, type, search) {
  const fitting = keptFor(place, type, search);
  if (!fitting.length) return [];
  return [element("h3", { textContent: `Kept blocks (${fitting.length})` }), ...fitting.map(keptRow)];
}

/** Whether it can be kept: it has to be something that the app can add again. */
const canBeKept = (block) => !offline && !state.read_only && block.part_of === null
  && Boolean(modelOf(block)?.choices.length);

/** Ask what to call it. */
function askToKeep(block) {
  toKeep = { id: block.id, epoch: state.epoch };
  $("keep-block-title").textContent = `Keep ${title(block)}?`;
  $("keep-block-name").value = title(block).slice(0, $("keep-block-name").maxLength);
  $("keep-block").showModal();
  $("keep-block-name").select();
}
$("cancel-keep-block").onclick = () => $("keep-block").close();
$("keep-block-form").onsubmit = (event) => {
  event.preventDefault();
  if (isHeld()) return;
  $("keep-block").close();
  const name = $("keep-block-name").value.trim();
  // As it is now, since somebody may have turned a knob while the question was open.
  const block = state.blocks.find(({ id }) => id === toKeep.id);
  const [cab] = partsOf(block);
  const knobsOf = (part, isOnCab) => (part?.params ?? [])
    .map(({ id, name: called, value }) => ({ id, name: called, value, on_cab: isOnCab }));
  const kept = {
    name, gear: block.name, category: block.category, cab: cab?.model ?? null,
    knobs: [...knobsOf(block, false), ...knobsOf(cab, true)],
  };
  waitingFor = name;
  send({ type: "keep_block", block: kept }, () => $("keep-block").showModal());
};

let waitingFor = null; // the name that was sent, until the server has it

/** Take the list from the server. */
function takeKept(blocks) {
  keptBlocks = blocks;
  if (waitingFor !== null && blocks.some(({ name }) => name === waitingFor)) {
    named = null; // it was taken, so no later problem is about it
    say(`${waitingFor} is kept. You will find it when you add or change a block.`, true);
    waitingFor = null;
  }
  if ($("models").open) drawModelList();
}

/** Ask before deleting one. */
function askToForget({ name }) {
  $("forget-block-title").textContent = `Delete ${name}?`;
  $("confirm-forget-block").onclick = () => {
    $("forget-block").close();
    send({ type: "forget_block", name });
  };
  $("forget-block").showModal();
}
$("cancel-forget-block").onclick = () => $("forget-block").close();
