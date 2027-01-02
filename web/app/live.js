/* The Live page: the preset, its snapshots, and its blocks as a row or a board. */

/** On its own, because a preset can be renamed while nothing else changes. */
function drawName() {
  drawNote();
  write("slot", asOnPedal(presets[state.preset]?.label ?? ""));
  write("name", presets[state.preset]?.name ?? "");
}

/** Draw everything that depends on the state of the pedal. */
function draw() {
  $("viewing").hidden = !state.read_only;
  $("previous").hidden = $("next").hidden = state.read_only;
  document.body.classList.toggle("read-only", state.read_only);
  drawBackups();
  drawFiles();
  drawSettings();
  drawResponses();
  if (pageNow() === "firmware") drawFirmware();
  if (onPresets()) followPreset();
  if (state.preset === toShow) openPage("sound");
  drawMoving();
  const preset = presets[state.preset];
  if (state.problem || !preset) return;
  drawName();
  $("edited").hidden = !state.edited;
  write("edited", state.comparing ? " · Saved version" : " · Edited");
  $("simulator").hidden = !state.simulated || Boolean(offline);
  drawDamage();
  drawEditedHere();
  drawUnsaved();
  drawSave(preset);
  drawSteps();
  if (state.epoch !== renamingEpoch) $("rename").close();
  // The answer would be about somebody else's edits, or about none.
  if (state.epoch !== wantedEpoch || !state.edited) $("discard").close();
  if ($("discard").open) drawDiscard();
  if (state.epoch !== removingEpoch) $("remove").close();
  if (state.epoch !== toKeep.epoch) $("keep-block").close();
  if (deletingEpoch !== null && state.epoch !== deletingEpoch) $("delete").close();
  $("open-versions").hidden = !state.backups;
  $("open-copy").disabled = isNew(preset) && !state.blocks.length; // nothing to copy
  if (state.preset !== versionsOf && $("versions").open) {
    $("restore").close(); // it may ask about one of them
    $("versions").close();
  }
  if ($("models").open && adding.epoch !== state.epoch) {
    leaveModels();
    say("The preset changed meanwhile, so nothing was added.");
  }
  drawVersions();
  drawTries();
  tellSurprise();
  if (state.preset !== copyOf) $("copy").close();
  tellOutcome();
  tellDropped();
  $("open-delete").disabled = isNew(preset) && !state.blocks.length; // empty already
  if (state.epoch !== asked.epoch || state.snapshot !== asked.snapshot) $("snapshot").close();
  if (state.epoch !== dividing.epoch) $("paths").close();
  drawSnapshots();

  const last = openIn;
  if (last !== state.preset) {
    openIn = state.preset;
    open.clear();
  }
  drawStage();
  drawChain();
  drawPieces();
  drawAssign();
  if (last !== null && last !== state.preset && !$("sound").hidden) {
    // The short way round, as the first comes after the last.
    const ahead = (state.preset - last + presets.length) % presets.length;
    slideIn(["name", "snapshots", "chain", "pieces"], ahead <= presets.length / 2);
  }
  const added = awaited?.();
  if (added) {
    reveal(added.id);
    awaited = null;
  }
  tempo.show(state.tempo);
}

let bringing = false; // changes from before were asked for, and do not play yet
let leaving = false; // they are to stay where they are, and the pedal has not heard of that yet

/** Offer what was not saved before the pedal was switched off. Other changes come first, or they would be lost. */
function drawUnsaved() {
  const { unsaved } = state;
  if (bringing && !unsaved) {
    bringing = false;
    say("Your changes are back. Save to keep them.", true);
  }
  if (leaving && !unsaved) {
    leaving = false;
    say("They are kept under Earlier versions of that preset.", true);
  }
  $("unsaved").hidden = !unsaved;
  if (!unsaved) return;
  const { index, name, taken } = unsaved;
  const place = asOnPedal(presets[index].label);
  const isElsewhere = index !== state.preset;
  const loads = isElsewhere ? ` Bringing them back loads ${place}.` : "";
  const where = isElsewhere ? `${place} ${name} has unsaved changes` : "Unsaved changes";
  // Saving those here would replace what the old ones belong to.
  const first = isElsewhere ? "save or undo" : "undo";
  const next = state.edited ? ` To bring them back, first ${first} what you just changed.`
    : loads;
  write("unsaved-text", `${where} from ${when(taken)}.${next}`);
  $("bring-back").disabled = state.edited;
}
/** Say which it is to be. Only the last answer counts. */
function decide(wanted) {
  if (isHeld()) return;
  const isSent = send({ type: "bring_back", wanted });
  bringing = isSent && wanted;
  leaving = isSent && !wanted;
}
$("leave-unsaved").onclick = () => decide(false);
$("bring-back").onclick = () => decide(true);

/** What somebody called a snapshot. The pedal calls each SNAPSHOT 1 and so on, which says no more than its number. */
const ownName = (name, index) => (name.toUpperCase() === `SNAPSHOT ${index + 1}` ? "" : name);

/** A button for each snapshot of the preset. */
function drawSnapshots() {
  reuse($("snapshots"), state.snapshots.length).forEach((button, index) => {
    const name = ownName(state.snapshots[index], index);
    button.replaceChildren(
      element("span", { className: "number", textContent: `S${index + 1}` }),
      ...name ? [element("span", { className: "own", textContent: name })] : [],
    );
    button.ariaPressed = String(index === state.snapshot);
    button.onclick = () => edit({ type: "select_snapshot", index });
    button.disabled = state.read_only;
  });
}

/** The blocks as the pedal counts them, without the cabs that share an amp's. */
const wholeBlocks = () => state.blocks.filter((b) => b.part_of === null);

/** An amp and its cab can share a block. The pedal shows that as one, so do we. */
const partsOf = (block) => state.blocks.filter((b) => b.part_of === block.id);

/** What a block is, saying of an amp whether its cab is included. */
function kindOf(block) {
  if (block.part_of !== null) return "Included cab";
  if (partsOf(block).length) return "Amp + Cab";
  return block.category === "amp" ? "Amp only" : KINDS[block.category];
}
/** These are easily taken for one another, so they always say which they are. */
const alike = (block) => ["amp", "preamp", "cab"].includes(block.category);

/** Stands for the place before the first block, which is none of the pedal's. */
const BEGIN = { id: "", lane: 0, position: -1 };

/** The row of blocks, with the free places between them. */
function drawChain() {
  const blocks = wholeBlocks();
  if (moving?.epoch !== state.epoch) moving = null;
  // Moved, or no longer possible. Either way the places are what the pedal says.
  if (carried && (carried.epoch !== state.epoch || state.read_only)) stopCarrying();
  const mover = moving && blocks.find((b) => b.id === moving.block);
  $("moving").hidden = !mover;
  write("moving-text", mover ? `Tap where ${title(mover)} should go.` : "");
  // Places come from the pedal. Without a list of models there is nothing to add.
  const free = state.read_only || !(mover || models.length) ? [] : state.spots;
  const fork = forkOf(blocks);
  // On a board pedals go from row to row, with one free place. Two paths need lines of their own.
  const wraps = look === "board" && !fork;
  const spots = wraps ? [...free].sort((a, b) => a.position - b.position).slice(-1) : free;
  $("chain").classList.toggle("wraps", wraps);
  const had = $("chain").contains(document.activeElement) ? document.activeElement.dataset.place : null;
  const hadBegin = Boolean($("chain").querySelector(".begin"));
  $("empty").hidden = blocks.length > 0;
  $("cannot-add").hidden = !keepsEdits() || Boolean(newBlocks);
  const canAdd = !(offline && !canBuild()) && !state.read_only && models.length > 0;
  $("full").hidden = !canAdd || !blocks.length || state.spots.length > 0;
  $("chain").hidden = blocks.length + spots.length === 0;
  // Close up empty columns, but keep parallel blocks lined up.
  const columns = [...new Set([...blocks, ...spots].map((b) => b.position))].sort((a, b) => a - b);
  // In the order they are met, for anyone moving through them by keyboard.
  const tiles = [...blocks, ...spots].sort((a, b) => a.lane - b.lane || a.position - b.position);
  // Room to add something at the start, where the pedal seldom has a free place: the others then move up.
  // It stays while a block is moved, or the keyboard would be on another one afterwards.
  const begins = models.length > 0 && !fork && spots.length > 0 && !spots.includes(tiles[0]);
  if (begins) {
    tiles.unshift(BEGIN);
    columns.unshift(BEGIN.position);
  }
  const widths = columns.map((c) => (blocks.some((b) => b.position === c) ? "108px" : "52px"));
  $("chain").style.gridTemplateColumns = wraps ? "" : widths.join(" ");
  $("chain").classList.toggle("forked", Boolean(fork));
  if (fork) {
    // Lines of the grid count from 1.
    const line = (position) => columns.filter((c) => c < position).length + 1;
    $("chain").style.setProperty("--split", line(fork.split));
    $("chain").style.setProperty("--join", line(fork.join));
  }
  $("open-paths").hidden = Boolean(offline) || state.read_only || !blocks.length;
  write("open-paths", fork ? "Change paths…" : "Split paths…");
  reuse($("chain"), tiles.length).forEach((button, i) => {
    const tile = tiles[i];
    button.dataset.place = tile.id;
    button.disabled = state.read_only && look !== "board";
    button.style.gridColumn = wraps ? "" : columns.indexOf(tile.position) + 1;
    button.style.gridRow = wraps ? "" : tile.lane + 1;
    if (tile === BEGIN) {
      drawBegin(button, tiles[1], spots, mover);
    } else if (spots.includes(tile)) {
      const before = tiles.slice(0, i).findLast((b) => b.lane === tile.lane && blocks.includes(b));
      drawSpot(button, tile, before, mover);
    } else {
      drawBlock(button, tile, mover);
    }
  });
  // All others move by one place then. The keyboard stays with the block it was on.
  if (had && begins !== hadBegin) $("chain").querySelector(`[data-place="${had}"]`)?.focus({ preventScroll: true });
}

/** The way to add something before the `first` block, or to put the `mover` there. */
function drawBegin(button, first, spots, mover) {
  button.ariaPressed = null; // it may have been a block before
  button.className = "block begin";
  if (button.dataset.shown !== "+") {
    button.dataset.shown = "+";
    button.textContent = "+";
  }
  if (mover) {
    button.ariaLabel = mover === first ? `Leave ${title(first)} at the start` : "Move it to the start";
    button.dataset.says = mover === first ? "Leave it at the start" : "Move it to the start";
    button.onclick = () => moveTo(first.id);
  } else {
    button.ariaLabel = "Add a block at the start";
    button.dataset.says = "Add at the start";
    button.onclick = () => openModels({ spot: spots.at(-1).id, before: first.id, epoch: state.epoch });
  }
}

/** A free place, after the block `before` it, if any. Something can be added there, or the `mover` put. */
function drawSpot(button, spot, before, mover) {
  button.ariaPressed = null; // it may have been a block before
  button.className = "block add";
  if (button.dataset.shown !== "+") {
    button.dataset.shown = "+";
    button.textContent = "+";
  }
  const where = before ? `after ${title(before)}` : "at the start";
  button.ariaLabel = mover ? `Move it to the free place ${where}` : `Add a block ${where}`;
  button.onclick = () => (mover ? moveTo(spot.id) : openModels({ spot: spot.id, epoch: state.epoch }));
}

/** A block, which a tap switches on or off, or gives its place to the `mover`. */
function drawBlock(button, block, mover) {
  const { id, enabled } = block;
  button.className = enabled ? "block" : "block off";
  button.classList.toggle("moving", mover === block);
  button.classList.toggle("lifted", carried?.from.nodes[0] === button && !carried.dropped);
  button.style.setProperty("--tint", `var(--${block.category})`);
  const kind = enabled ? kindOf(block) : alike(block) ? `${kindOf(block)}, off` : "Off";
  // News comes many times a second while a knob moves. Leave pictures be.
  const shown = `${title(block)}/${imageOf(block)}/${kind}`;
  if (button.dataset.shown !== shown) {
    button.dataset.shown = shown;
    button.replaceChildren(
      ...picture(block),
      element("span", { className: "title", textContent: title(block) }),
      element("span", { className: "kind", textContent: kind }),
      element("span", { className: "stomp" }),
    );
  }
  if (mover) {
    button.ariaPressed = null;
    button.ariaLabel = mover === block ? `Leave ${title(block)} where it is` : `Move it to where ${title(block)} is`;
    button.onclick = () => moveTo(id);
  } else {
    const isOnBoard = look === "board";
    button.ariaPressed = String(isOnBoard ? onBoard() === block : enabled);
    button.ariaLabel = null;
    button.onclick = (event) => {
      if (isOnBoard && !event.target.closest(".stomp")) pick(block);
      else if (!state.read_only) edit({ type: "set_enabled", block: id, enabled: !enabled });
    };
  }
}

/** Show the knobs of this block on the board. */
function pick({ id, name }) {
  picked = { id, name, epoch: state.epoch };
  drawChain();
  drawPieces();
}

/** The block on the board whose knobs show. The pedal may number it anew when something changes. */
function onBoard() {
  const blocks = inOrder();
  return blocks.find((b) => picked?.epoch === state.epoch && b.id === picked.id)
    ?? blocks.find((b) => b.name === picked?.name) ?? blocks[0];
}

/** Give a block another place, or leave it where it is. */
function moveTo(place) {
  const { block, epoch } = moving;
  moving = null;
  if (place !== block) {
    open.clear(); // the pedal numbers blocks by their place
    send({ type: "move_block", epoch, block, to: place });
  }
  draw();
}
$("cancel-move").onclick = () => moveTo(moving.block);
