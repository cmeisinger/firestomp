/* One tap for a sound that nobody would have thought of. */

let surprise = null; // the models that were asked for, and the preset load they are for, until they are there

const anyOf = (list) => list[Math.floor(Math.random() * list.length)];

/** Any other model of this kind than the one there is. An amp is for guitar or for bass, as the one before. */
function pickOther(kind, now) {
  const shelfOf = modelOf(now ?? {})?.subtypes[0] ?? "Guitar";
  return anyOf(models.filter((m) => m.kind === kind && m.choices.length && m.name !== now?.name
    && (kind !== "amp" || m.subtypes.includes(shelfOf))));
}

/** Which version of it: an amp with a cab where there would be none, a drive in mono, and a reverb in stereo. */
function versionFor({ kind, choices }, now) {
  if (kind !== "amp") {
    const label = kind === "reverb" ? "Stereo" : "Mono";
    return choices.find((choice) => choice.label === label) ?? choices[0];
  }
  const hasOther = state.blocks.some((b) => b.part_of === null && ["cab", "ir"].includes(b.category));
  const isWithCab = now ? partsOf(now).length > 0 : !hasOther;
  return choices.find((choice) => (choice.cab !== null) === isWithCab) ?? choices[0];
}

/** Put another amp, drive and reverb in, in place of the first of each, or where one belongs if there is none. */
$("surprise").onclick = () => {
  if (stepping === state.epoch || isHeld()) return; // a second tap, before the first is done
  const inOrder = wholeBlocks().sort((a, b) => a.lane - b.lane || a.position - b.position);
  const amp = inOrder.find((b) => b.category === "amp");
  const chosen = [];
  const parts = ["amp", "reverb", "drive"].flatMap((kind) => {
    const now = inOrder.find((b) => b.category === kind);
    const m = pickOther(kind, now);
    if (!m) return [];
    chosen.push(m);
    const { model, cab } = versionFor(m, now);
    // Everything but a reverb belongs near the front. A drive goes right before the amp.
    const before = kind === "reverb" ? null : (kind === "drive" && amp?.lane === 0 ? amp : inOrder[0])?.id ?? null;
    return [{ block: now?.id ?? null, before: now ? null : before, model, cab }];
  });
  // Adding one moves the others up, and the pedal numbers them by their place. So what is there is changed first.
  parts.sort((a, b) => (a.block === null) - (b.block === null));
  surprise = { epoch: state.epoch, chosen };
  step("put_in", { parts });
};

/** Say what there is now. The pedal may have refused one, if it has no power left for it. */
function tellSurprise() {
  $("surprise").hidden = Boolean(offline || state.read_only || !models.length);
  $("surprise").disabled = state.comparing || stepping === state.epoch;
  if (!surprise || surprise.epoch === state.epoch) return;
  const there = surprise.chosen.filter((m) => state.blocks.some((b) => b.name === m.name)).map(title);
  surprise = null;
  if (there.length) say(`Surprise: ${there.join(", ")}. Undo brings your sound back.`, true);
}
