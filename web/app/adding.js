/* Adding a block to the preset, or changing one for another. */

let swapping = null; // the `block` that gets the model `to` with an arrow, until the pedal has done it
let refused = null; // the model `name` that the pedal would not take with an arrow, and the `place` it was for
let adding = null; // the free `spot` it goes to, or the `block` it is instead of, and the preset load that is in
let offered = []; // not everything in the list can be added
let shelf = null; // which amps the list has: Guitar, Bass or Mic, as the pedal divides them
let leftAt = null; // where the list was left, to go on there when the same block is changed again

/** What a block is in the list of gear. */
const modelOf = (block) => models.find((m) => m.name === block.name && m.kind === block.category);

/** What a block can be changed to: everything of its type. Nothing if it cannot be changed now. */
const othersLike = (block) => ((offline && !canBuild()) || state.read_only ? []
  : models.filter((m) => m.kind === block.category && m.choices.length));

/** The amps to step through: those that the list shows for this one, in the same order. */
function ampsLike(block) {
  const all = othersLike(block);
  const [kind] = modelOf(block)?.subtypes ?? [];
  const inOrder = (shelfOf, search) => {
    const like = all.filter((m) => !shelfOf || m.subtypes.includes(shelfOf));
    return { search, amps: sorted(like, "", search).flatMap(([, group]) => group) };
  };
  const left = leftAt?.place === placeInList(block) ? inOrder(leftAt.shelf, leftAt.search) : null;
  return left?.amps.some((m) => m.name === block.name) ? left : inOrder(kind, "");
}

/** The amp that many steps on. One that the pedal refused is passed over. */
function ampAfter(block, step) {
  const { amps } = ampsLike(block);
  const from = refused?.place === placeInList(block) ? refused.name : block.name;
  const at = amps.findIndex((m) => m.name === from);
  const next = amps[(at + step + amps.length) % amps.length];
  return next?.name === block.name ? amps[(at + 2 * step + 2 * amps.length) % amps.length] : next;
}

/** Arrows to hear one amp after another without opening the list, and a way to the list between them. */
function ampStepper() {
  const place = element("span", { className: "place" });
  const arrows = [[-1, "‹"], [1, "›"]].map(([step, textContent]) => {
    const arrow = element("button", { type: "button", textContent });
    arrow.dataset.step = step;
    return arrow;
  });
  const all = element("button", { type: "button", className: "all-amps" }, "Choose an amp…", place);
  all.setAttribute("aria-haspopup", "dialog");
  const node = element("div", { className: "stepper" }, arrows[0], all, arrows[1]);
  return {
    node,
    show(block, openAll) {
      all.onclick = openAll;
      const { amps, search } = ampsLike(block);
      const at = amps.findIndex((m) => m.name === block.name) + 1;
      node.hidden = !at || amps.length < 2;
      const isWaiting = Boolean(swapping || state.comparing); // the saved version is only to be heard
      if (node.hidden) return;
      const [kind] = modelOf(block).subtypes;
      place.textContent = swapping ? "Changing…"
        : `${at} of ${amps.length}${search ? ` for “${search}”` : ` ${kind.toLowerCase()} amps`}`;
      for (const arrow of arrows) {
        const step = Number(arrow.dataset.step);
        // Not `disabled`, which would take the keyboard's place away.
        arrow.ariaDisabled = String(isWaiting);
        arrow.ariaLabel = `${step < 0 ? "Previous" : "Next"} amp: ${title(ampAfter(block, step))}`;
        arrow.onclick = () => swapAmp(block, step);
      }
    },
  };
}

/** Where the arrows of this block are on the screen, if they show. */
function arrowsAt(block) {
  const node = block && document.querySelector(`#piece-${block.id} .stepper:not([hidden])`);
  return node ? { id: block.id, top: node.getBoundingClientRect().top } : null;
}

/** Put the amp that many steps on in place of this one. Taps before that is done do nothing. */
function swapAmp(block, step) {
  if (swapping || state.comparing || isHeld()) return;
  const to = ampAfter(block, step);
  const hasCab = partsOf(block).length > 0;
  // Every amp can be had with its cab and without.
  const { model, cab } = to.choices.find((choice) => (choice.cab !== null) === hasCab);
  swapping = { block, to, preset: state.preset, epoch: state.epoch };
  edit({ type: "change_block", block: block.id, model, cab, keep: $("keep-knobs").checked, step: true });
  if (swapping) drawPieces();
}

/** Look whether the amp that was asked for is there. The list then goes on from that one. */
function settleSwap() {
  if (!swapping || swapping.epoch === state.epoch) return;
  const { block, to, preset } = swapping;
  swapping = refused = null;
  const now = state.blocks.find((b) => b.id === block.id);
  if (state.preset !== preset || now?.name !== to.name || leftAt?.place !== placeInList(block)) return;
  leftAt.place = placeInList(now);
}

/** Say which amp was not put in. The next tap goes past it if that was up to the amp. */
function notSwapped(why) {
  const { block, to } = swapping;
  swapping = null;
  const isUpToIt = /^The pedal (has no processing power|refused)/.test(why);
  refused = isUpToIt ? { place: placeInList(block), name: to.name } : null;
  return `${title(to)} was not put in. ${why}`;
}

/** Whether the knobs stay as they are. Those of two effects seldom mean the same, but those of amps do. */
const canKeepKnobs = () => isAmp(adding.block) && $("keep-knobs").checked;
const isAmp = (block) => ["amp", "preamp"].includes(block?.category);

$("keep-knobs").checked = recall("keep-knobs") !== "no";
$("keep-knobs").onchange = () => {
  remember("keep-knobs", $("keep-knobs").checked ? "yes" : "no");
  drawModelList();
};

/** What can be added, and matches what is asked for. */
function drawModelList() {
  const onShelf = shelf ? offered.filter((m) => m.subtypes.includes(shelf)) : offered;
  const search = $("model-search").value;
  const groups = sorted(onShelf, $("model-type").value, search);
  for (const button of $("model-shelf").children) button.ariaPressed = String(button.textContent === shelf);
  const note = element("p", {
    className: "helix",
    textContent: canKeepKnobs()
      ? "Knobs that both have, such as Drive and Bass, stay where you set them. Master does not, as it can get loud."
      : "The new one starts with its own settings. Undo brings the old one back as it was.",
  });
  const own = keptRows(adding, $("model-type").value, search);
  const isDouble = groups.some(([, group]) => group.some((m) => m.choices.some(({ label }) => label === "Stereo")));
  const sides = element("p", { className: "helix", textContent: "Stereo keeps left and right apart. "
    + "Mono makes one signal of both, which changes nothing before an amp." });
  $("model-list").replaceChildren(...adding.block ? [note] : [], ...isDouble ? [sides] : [],
    ...own, ...groups.flatMap(([category, group]) => [
      // One of its kind is there in any case, so a short list is because of the search.
      shelf && search ? element("h3", { textContent: `${category} (${group.length} of ${onShelf.length})` })
        : heading(category, group),
      ...group.map(modelRow)]));
  if (!groups.length && !own.length) $("model-list").append(nothing(), ...elsewhere(search));
}

/** Say which other kinds of amp have what was searched for. */
function elsewhere(search) {
  if (!shelf) return [];
  const found = [...$("model-shelf").children].map((button) => button.textContent).map((other) => {
    const count = sorted(offered.filter((m) => m.subtypes.includes(other)), "", search)
      .reduce((sum, [, group]) => sum + group.length, 0);
    return count ? element("p", { className: "empty", textContent: `${other} has ${count}.` }) : null;
  });
  return found.filter(Boolean);
}

/** One model to add, with a button for each way to do so. */
function modelRow(m) {
  const isNow = adding.block?.name === m.name;
  const ways = m.choices.map((choice) => {
    const label = (m.choices.length > 1 && choice.label) || (adding.block ? "Choose" : "Add");
    return element("button", {
      type: "button", textContent: label, ariaLabel: `${label}: ${title(m)}`, onclick: () => add(choice, m.name),
    });
  });
  return element("div", { className: "model" },
    ...picture(m),
    element("div", {},
      element("div", { textContent: title(m) }),
      element("div", { className: "helix", textContent: helixName(m) }), ...cabNote(m),
      ...isNow ? [element("div", { className: "now", textContent: "In use now" })] : [],
      // The same one again would only lose its settings, unless there is another version of it.
      ...isNow && ways.length === 1 ? [] : [element("div", { className: "ways" }, ...ways)]));
}

/** Put a model in the place that was tapped, or where the block to change is, with its `knobs` where they were kept. */
function add({ model, cab }, name, { knobs = [], cab: paired = null } = {}) {
  if (isHeld()) return;
  const { spot, before, block, epoch } = adding;
  leaveModels(name);
  const had = state.blocks.length;
  awaited = () => state.blocks.find((b) => b.id === (block?.id ?? spot));
  if (before !== undefined) {
    open.clear(); // the pedal numbers blocks by their place, and all of them move up
    const inOrder = () => wholeBlocks().sort((a, b) => a.position - b.position);
    const namesOf = (blocks) => blocks.map((b) => b.name).join();
    const were = namesOf(inOrder());
    awaited = () => {
      if (state.blocks.length <= had) return null;
      const [first, ...others] = inOrder();
      if (namesOf(others) === were) return first;
      say("It could only be added at the end. Its card has Move, to try again.");
      return state.blocks.find((b) => b.id === spot);
    };
  }
  const keep = !knobs.length && canKeepKnobs();
  if (block) send({ type: "change_block", epoch, block: block.id, model, cab, keep, knobs, paired });
  else send({ type: "add_block", epoch, spot, before, model, cab, knobs, paired });
}

/** Show only the amps for guitar or for bass, starting with the kind that the block is. */
function fillShelves(block) {
  const shelves = isAmp(block) ? [...new Set(offered.flatMap((m) => m.subtypes))] : [];
  $("model-shelf").hidden = shelves.length < 2;
  shelf = $("model-shelf").hidden ? null : modelOf(block)?.subtypes[0];
  $("model-shelf").replaceChildren(...shelves.map((textContent) => element("button", {
    type: "button",
    textContent,
    onclick() {
      shelf = textContent;
      drawModelList();
      $("model-list").scrollTop = 0;
    },
  })));
}

/** What tells whether the list is opened for the same block again, and the same model is in it. */
const placeInList = ({ id, category, name }) => [state.preset, id, category, name].join();

/** Close the list, and remember where it was. The block has the model of this name from now on. */
function leaveModels(name = adding.block?.name) {
  leftAt = adding.block && {
    place: placeInList({ ...adding.block, name }),
    search: $("model-search").value,
    shelf,
    top: $("model-list").scrollTop,
  };
  $("models").close();
}

/** Choose one of these for a free place, or instead of a block. */
function openModels(place, list = models.filter((m) => m.choices.length)) {
  adding = place;
  offered = list;
  $("models-title").textContent = place.block ? `Change ${title(place.block)}`
    : place.before === undefined ? "Add a block" : "Add a block at the start";
  const back = place.block && leftAt?.place === placeInList(place.block) ? leftAt : null;
  $("model-search").value = back?.search ?? "";
  fillTypes($("model-type"), offered);
  fillShelves(place.block);
  shelf = back?.shelf ?? shelf;
  $("model-type").hidden = Boolean(place.block); // they are all of one type
  $("keep-knobs-row").hidden = !isAmp(place.block);
  $("models").showModal();
  $("close-models").focus({ preventScroll: true });
  drawModelList();
  $("model-list").scrollTop = back?.top ?? 0;
}
$("close-models").onclick = $("models").oncancel = () => leaveModels(); // Escape, while the list still knows its place
$("model-search").oninput = $("model-type").onchange = () => {
  drawModelList();
  $("model-list").scrollTop = 0;
};
