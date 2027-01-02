/* What footswitches, pedals and MIDI do to a block. */

/** HX Edit's colors for a footswitch, in its order. The first is that of what it does. */
const LIGHTS = ["Same as block", "White", "Red", "Dark orange", "Light orange", "Yellow", "Green", "Turquoise",
  "Blue", "Violet", "Pink", "Off"];
/** What can move a control, sorted by name. */
const MOVERS = [
  ...[1, 2].map((number) => ({ kind: "pedal", number })),
  ...[1, 2, 3, 4, 5, 6, 7, 8].map((number) => ({ kind: "footswitch", number })),
  { kind: "midi", number: 4 }, // as HX Edit begins with
  { kind: "snapshots" },
];
const MIDI_NUMBERS = Array.from({ length: 127 }, (_, i) => ({ value: i + 1, textContent: `CC ${i + 1}` }));

let assigning = null; // the block whose footswitches and pedals show, and the rows for them

/** What something that moves a control or switches a block is called. */
const moverName = ({ kind, number }) => ({
  pedal: `Expression pedal ${number}`, footswitch: `Footswitch ${number}`, midi: "MIDI", snapshots: "Snapshots",
})[kind];
/** The same in short, as on the pedal. */
const moverInShort = ({ kind, number }) => ({
  pedal: `EXP ${number}`, footswitch: `FS${number}`, midi: `CC ${number}`, snapshots: "Snapshots",
})[kind];
/** Its value in a menu. All MIDI controls are one choice there. */
const moverKey = (mover) => (["midi", "snapshots"].includes(mover.kind) ? mover.kind : `${mover.kind}-${mover.number}`);

const assignedTo = (id) => state.assignments.filter((a) => a.block === id);

/** What is assigned to a block, for its card. */
function assignedInWords(block) {
  const movers = new Set(assignedTo(block.id).map((a) => moverInShort(a.controller)));
  return [...movers].join(", ") || "Nothing assigned";
}

/** A menu with a name next to it. The first of its options is for none, if there is one. */
function namedMenu(name, options, change) {
  const select = element("select", { ariaLabel: name, disabled: state.read_only },
    ...options.map((option) => element("option", option)));
  select.onchange = () => change(select.value);
  return { select, node: element("div", { className: "param" }, element("span", { textContent: name }), select) };
}

/** Show what switches a block, and moves its controls. */
function openAssign(block) {
  const { epoch } = state;
  const { id } = block;
  const command = (type, more) => send({ type, epoch, block: id, ...more });
  const footswitch = namedMenu("Footswitch", [
    { value: "", textContent: "None" },
    ...[1, 2, 3, 4, 5, 6, 7, 8].map((value) => ({ value, textContent: `Footswitch ${value}` })),
  ], (value) => command("assign_switch", { number: Number(value) || null }));
  const midi = namedMenu("MIDI", [{ value: "", textContent: "None" }, ...MIDI_NUMBERS],
    (value) => command("assign_midi", { cc: Number(value) || null }));
  $("assign-title").textContent = title(block);
  $("bypass").hidden = block.part_of !== null; // a cab goes on and off with its amp
  $("bypass-rows").replaceChildren(footswitch.node, midi.node);
  const rows = block.params.map((param) => controlRow(param, isForSnapshots(id, param.id), command));
  $("control-rows").replaceChildren(...rows.map((row) => row.node));
  $("footswitch-list").replaceChildren();
  $("assign-offline").hidden = !keepsEdits();
  assigning = { id, epoch, footswitch, midi, rows, switches: new Map() };
  drawAssign();
  $("assign").showModal();
}

/** A row for one of a block's controls: what moves it, and from where to where. */
function controlRow(param, isLocked, command) {
  const change = (controller) => command("assign_control", { param: param.id, controller });
  const { select, node } = namedMenu(param.name, [
    { value: "", textContent: "None" },
    ...MOVERS.filter((mover) => isLocked || mover.kind !== "snapshots" || !keepsEdits())
      .map((mover) => ({ value: moverKey(mover), textContent: moverName(mover) })),
  ], (value) => change(MOVERS.find((mover) => moverKey(mover) === value) ?? null));
  select.disabled ||= isLocked;
  const cc = namedMenu(`MIDI number for ${param.name}`, MIDI_NUMBERS,
    (value) => change({ kind: "midi", number: Number(value) }));
  const ends = [["min", "From"], ["max", "To"]].map(([end, word]) => ({
    end,
    control: control({ ...param, name: `${param.name}: ${word.toLowerCase()}`, text: null }, state.read_only,
      (value) => command("set_travel", { param: param.id, end, value })),
  }));
  const help = element("p", { className: "helix", textContent: "Each knob or switch on MIDI gear sends a number, "
    + "called CC. Take the number of the one that should move this." });
  const more = element("div", { className: "travel" }, cc.node, ...ends.map((e) => e.control.node), help);
  return {
    node: element("div", {}, node, more),
    show(assignment) {
      const { controller, travel } = assignment ?? {};
      select.value = controller ? moverKey(controller) : "";
      more.hidden = !travel;
      cc.node.hidden = help.hidden = controller?.kind !== "midi";
      if (!cc.node.hidden) cc.select.value = controller.number;
      if (travel) for (const { end, control: { show: showEnd } } of ends) showEnd(travel[end], travel[`${end}_text`]);
    },
    param: param.id,
  };
}

/** How a footswitch behaves: its name, its light, and whether it has to be held. */
function footswitchCard({ number }, epoch) {
  const name = element("input", {
    className: "search", maxLength: 16, ariaLabel: `Name of footswitch ${number}`, placeholder: "Same as block",
    autocomplete: "off", spellcheck: false, disabled: state.read_only, enterKeyHint: "done",
  });
  let now = null; // as the pedal has it
  const set = (more) => send({ type: "set_footswitch", epoch, footswitch: { ...now, ...more } });
  name.onchange = () => set({ name: straight(name.value) || null });
  const names = byName(LIGHTS);
  const first = names.findIndex((option) => option.value === 0);
  const light = namedMenu("LED color", [...names.splice(first, 1), ...names], (value) => set({ color: Number(value) }));
  const type = choices({ name: "When pressed", options: ["Switches", "Works while held"] }, state.read_only,
    (value) => set({ momentary: value === 1 }));
  return {
    node: element("div", { className: "assign-rows" }, element("h4", { textContent: `Footswitch ${number}` }),
      element("div", { className: "param" }, element("span", { textContent: "Name" }), name), light.node, type.node,
      element("p", { className: "helix", textContent: "Switches: one press for on, the next for off. "
        + "Works while held: only as long as your foot is on it." })),
    show(footswitch) {
      now = footswitch;
      if (document.activeElement !== name) name.value = now.name ?? "";
      light.select.value = now.color;
      type.show(Number(now.momentary));
    },
  };
}

/** Bring what is assigned up to date, while it shows. */
function drawAssign() {
  if (!assigning) return;
  const { id, epoch, footswitch, midi, rows, switches } = assigning;
  if (state.epoch !== epoch) {
    $("assign").close();
    return;
  }
  const assigned = assignedTo(id);
  const switching = (kind) => assigned.find((a) => a.param === null && a.controller.kind === kind)?.controller;
  footswitch.select.value = switching("footswitch")?.number ?? "";
  midi.select.value = switching("midi")?.number ?? "";
  const pedal = switching("pedal");
  $("bypass-pedal").hidden = !pedal;
  $("bypass-pedal").textContent = pedal ? `${moverName(pedal)} switches it too. Change that on the pedal itself.` : "";
  for (const row of rows) row.show(assigned.find((a) => a.param === row.param));

  const used = new Set(assigned.filter((a) => a.controller.kind === "footswitch").map((a) => a.controller.number));
  const shown = state.footswitches.filter((f) => used.has(f.number));
  $("footswitches").hidden = !shown.length;
  for (const [number, { node }] of switches) {
    if (used.has(number)) continue;
    node.remove();
    switches.delete(number);
  }
  for (const now of shown) {
    if (!switches.has(now.number)) {
      switches.set(now.number, footswitchCard(now, epoch));
      $("footswitch-list").append(switches.get(now.number).node);
    }
    switches.get(now.number).show(now);
  }
}

$("close-assign").onclick = () => $("assign").close();
$("assign").onclose = () => { assigning = null; };

/** The buttons on a card, for the preset load it was made in. */
function actions(block, name, epoch) {
  const power = element("button", { type: "button", className: "switch", role: "switch", ariaLabel: `${name} on` });
  const move = element("button", { type: "button", textContent: "Move", ariaLabel: `Move ${name}` });
  move.onclick = () => {
    moving = { block: block.id, epoch };
    drawChain();
    $("moving").scrollIntoView({ block: "center" });
    document.querySelector("#chain .moving").scrollIntoView({ block: "nearest", inline: "center" });
  };
  const remove = element("button", {
    type: "button", className: "remove", textContent: "Remove", ariaLabel: `Remove ${name}`,
  });
  remove.setAttribute("aria-haspopup", "dialog");
  remove.onclick = () => {
    removingEpoch = epoch;
    $("remove-title").textContent = `Remove ${name}?`;
    $("confirm-remove").onclick = () => {
      $("remove").close();
      send({ type: "remove_block", epoch, block: block.id });
    };
    $("remove").showModal();
  };
  return { power, move, remove };
}

/** Open a card and bring it into view. */
function reveal(id) {
  open.add(id);
  if (look === "board") pick(state.blocks.find((b) => b.id === id));
  drawPieces();
  const card = $(`piece-${id}`)?.parentElement;
  card?.scrollIntoView({ block: "start" });
  // A keyboard goes on from there, too.
  card?.querySelector(":is(.toggle, .switch):not(:disabled)")?.focus({ preventScroll: true });
}
