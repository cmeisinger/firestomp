/* A card for each amp and effect of the preset, with its knobs. */

/** One card for each amp and effect, in the order the sound meets them. */
function drawPieces() {
  const shown = look === "board" ? [onBoard()].filter(Boolean)
    : wholeBlocks().sort((a, b) => a.lane - b.lane || a.position - b.position);
  const blocks = shown.flatMap((b) => [b, ...partsOf(b)]);
  for (const id of open) if (!blocks.some((b) => b.id === id)) open.delete(id);
  const heldAt = swapping && arrowsAt(swapping.block);
  settleSwap();
  // Built again only when the block is another one, never from under a finger.
  const kept = new Map(blocks.map((block) => {
    const key = `${state.epoch}/${block.id}/${block.name}`;
    return [key, pieces.get(key) ?? piece(block)];
  }));
  const focused = $("pieces").contains(document.activeElement) ? document.activeElement : null;
  const at = [...$("pieces").children].findIndex((node) => node.contains(focused));
  const isSamePreset = piecesIn === state.preset;
  piecesIn = state.preset;
  if ([...kept.keys()].join() !== [...pieces.keys()].join()) {
    $("pieces").replaceChildren(...[...kept.values()].map((p) => p.node));
  }
  pieces = kept;
  blocks.forEach((block, i) => [...pieces.values()][i].show(block));
  if (focused && isSamePreset && document.activeElement === document.body) keepPlace(focused, at);
  // The next amp's name may take a line more or less, and the arrows stay under the finger.
  const isAt = heldAt && arrowsAt(blocks.find((b) => b.id === heldAt.id));
  if (isAt) scrollBy({ top: isAt.top - heldAt.top, behavior: "instant" });
}

/** Give the keyboard its place among the cards back, or that of the card which is there now. */
function keepPlace(focused, at) {
  const cards = [...$("pieces").children];
  const { step } = focused.dataset;
  const arrow = step ? cards[at]?.querySelector(`[data-step="${step}"]`) : null;
  const next = focused.isConnected ? focused
    : arrow ?? cards[Math.min(at, cards.length - 1)]?.querySelector(":is(.toggle, .switch):not(:disabled)")
      ?? $("chain").querySelector(".add");
  next?.focus({ preventScroll: true });
  if (next?.matches(":focus-visible")) next.scrollIntoView({ block: "nearest" });
}

/** Make the card of a block. Its `show` keeps it up to date. */
function piece(block) {
  const { epoch } = state;
  const name = title(block);
  const body = element("div", { id: `piece-${block.id}` });
  const kind = element("span", { className: "tag", hidden: !alike(block) });
  const assignedInShort = element("span", { className: "helix" });
  const toggle = element("button", { type: "button", className: "toggle" },
    ...picture(block),
    element("span", { className: "titles" }, kind,
      element("span", { className: "piece-name", textContent: name }),
      element("span", { className: "helix", textContent: helixName(block) }),
      assignedInShort));
  toggle.setAttribute("aria-controls", body.id);
  const change = element("button", { type: "button", className: "option-row change" });
  change.setAttribute("aria-haspopup", "dialog");
  const assigned = element("span", { className: "what" });
  const assign = element("button", { type: "button", className: "option-row change" },
    element("span", {}, "Footswitches and pedals", assigned),
    element("span", { ariaHidden: "true", textContent: "›" }));
  assign.setAttribute("aria-haspopup", "dialog");
  assign.onclick = () => openAssign(block);
  const about = element("button", { type: "button", className: "option-row change" },
    element("span", {}, `About this ${block.category}`,
      element("span", {
        className: "what",
        // The stories and what the knobs do go with the real names.
        textContent: asLine6 ? "Its knobs, and which presets have it" : "What it is, and what each knob does",
      })),
    element("span", { ariaHidden: "true", textContent: "›" }));
  about.setAttribute("aria-haspopup", "dialog");
  about.onclick = () => showDetails(modelOf(block));
  const keep = element("button", { type: "button", className: "option-row change", hidden: !canBeKept(block) },
    element("span", {}, "Keep for other presets…",
      element("span", { className: "what", textContent: "With its knobs as they are now" })),
    element("span", { ariaHidden: "true", textContent: "›" }));
  keep.setAttribute("aria-haspopup", "dialog");
  keep.onclick = () => askToKeep(block);
  toggle.onclick = () => {
    if (!open.delete(block.id)) open.add(block.id);
    resize(node, drawPieces);
  };
  const { power, move, remove } = actions(block, name, epoch);
  // A cab that shares its amp's block is switched, moved and removed with the amp.
  const isWhole = block.part_of === null;
  const node = element("div", { className: isWhole ? "piece" : "piece included" },
    element("div", { className: "piece-head" }, element("h2", {}, toggle),
      ...isWhole ? [power] : []),
    body);
  // What is done now and then comes after the knobs, which a card is opened for.
  const foot = element("div", { className: "foot" }, move, remove);
  node.dataset.place = block.id;
  node.style.setProperty("--tint", `var(--${block.category})`);

  const stepper = ampStepper();
  const hasStepper = isWhole && isAmp(block);
  const more = moreKnobs(block, () => resize(node, drawPieces));
  let controls = null; // made when first opened
  const makeControls = (params) => {
    const isLocked = ({ id }) => isForSnapshots(block.id, id);
    controls = params.map((param) => control(param, state.read_only || isLocked(param),
      (value) => send({ type: "set_param", epoch, block: block.id, param: param.id, value })));
    params.forEach((param, i) => {
      const textContent = "Snapshots change this knob, so it needs the pedal.";
      if (!isLocked(param)) return;
      controls[i].node.classList.add("for-snapshots");
      controls[i].node.append(element("p", { className: "helix", textContent }));
    });
    // On top, where they stay under the finger however many knobs the next amp has.
    body.replaceChildren(...hasStepper ? [stepper.node] : [],
      ...speaker(block, controls), ...more.arrange(controls.map((c) => c.node)),
      change, assign, ...isAmp(block) && modelOf(block) ? [about] : [], keep, foot);
  };
  return {
    node,
    show(now) {
      const isOnBoard = look === "board"; // where the card of what is picked is always open
      const isOpen = isOnBoard || open.has(now.id);
      toggle.disabled = isOnBoard;
      toggle.ariaExpanded = isOnBoard ? null : String(isOpen);
      kind.textContent = kindOf(now);
      body.hidden = !isOpen;
      // An open card has a row for it.
      assignedInShort.hidden = isOpen || !assignedTo(now.id).length;
      assignedInShort.textContent = `Assigned: ${assignedInWords(now)}`;
      remove.hidden = !isOpen || state.read_only;
      foot.hidden = !isWhole || remove.hidden;
      move.hidden = remove.hidden || wholeBlocks().length + state.spots.length < 2;
      node.classList.toggle("off", !now.enabled);
      power.textContent = now.enabled ? "On" : "Off";
      power.ariaChecked = String(now.enabled);
      power.disabled = state.read_only;
      power.onclick = () => edit({ type: "set_enabled", block: now.id, enabled: !now.enabled });
      if (!isOpen) return;
      if (!controls) makeControls(now.params);
      assigned.textContent = assignedInWords(now);
      const others = isWhole ? othersLike(now) : [];
      more.show(now);
      stepper.show(now, () => openModels({ block: now, epoch }, others));
      change.hidden = !others.length || (hasStepper && !stepper.node.hidden); // which has a way to all of them
      if (!change.hidden && !change.hasChildNodes()) {
        const what = `${others[0].category}, ${others.length} to choose from`;
        change.append(
          element("span", {}, "Change to another", element("span", { className: "what", textContent: what })),
          element("span", { ariaHidden: "true", textContent: "›" }),
        );
        change.onclick = () => openModels({ block: now, epoch }, others);
      }
      now.params.forEach((param, i) => controls[i].show(param.value, param.text));
    },
  };
}

/** What an amp has that few people turn. The names are the same in all of them. */
const SELDOM = ["Sag", "Hum", "Ripple", "Bias", "Bias X"];
let showsSeldom = recall("more-knobs") === "yes"; // for every amp, as whoever wants them wants them always

/** A row that shows and hides what few people turn on this block, if it has that. `redraw` is for a tap on it. */
function moreKnobs({ id, category, params }, redraw) {
  const seldom = ["amp", "preamp"].includes(category) ? params.filter((p) => SELDOM.includes(p.name)) : [];
  const names = element("span", { className: "what" });
  const title = element("span");
  const row = element("button", { type: "button", className: "option-row change more-knobs" },
    element("span", {}, title, names),
    element("span", { ariaHidden: "true", textContent: "›" }));
  row.onclick = () => {
    showsSeldom = !showsSeldom;
    remember("more-knobs", showsSeldom ? "yes" : "no");
    redraw();
  };
  const group = element("div", { id: `seldom-${id}`, className: "seldom" });
  row.setAttribute("aria-controls", group.id);
  return {
    /** The controls in their order, with those behind the row. */
    arrange(nodes) {
      if (seldom.length < 2) return nodes;
      const isSeldom = (_, i) => seldom.includes(params[i]);
      group.replaceChildren(...nodes.filter(isSeldom));
      return [...nodes.filter((node, i) => !isSeldom(node, i)), row, group];
    },
    show(block) {
      group.hidden = !showsSeldom;
      row.ariaExpanded = String(showsSeldom);
      title.textContent = showsSeldom ? "Fewer knobs" : `${seldom.length} more knobs`;
      // What a pedal moves is not hidden without a word.
      names.textContent = seldom.map((param) => {
        const mover = assignedTo(block.id).find((a) => a.param === param.id);
        return mover ? `${param.name} (${moverInShort(mover.controller)})` : param.name;
      }).join(", ");
    },
  };
}
