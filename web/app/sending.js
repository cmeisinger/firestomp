/* Sending what was changed offline to the pedal, once somebody asks for it. The server checks each slot first, and
   asks before it replaces something that nobody here has seen. docs/developing.md has what is sent and answered. */

/** How long the server can take for one preset, in milliseconds. The pedal needs about a second. */
const SEND_PATIENCE = 45000;

let takesEdits = false; // whether this server puts offline edits on the pedal
let isSending = false;
let needsBackup = false; // as something was sent, and the copy on this phone is older
const leftOut = new Set(); // the slots that nobody wants to send now
const outcomes = new Map(); // what became of each slot's edit since the list was opened

/** Ask the server whether it takes offline edits at all. One that is too old has no answer. */
async function askWhetherTaken() {
  takesEdits = Boolean(keeper) && (await ask("/offline-edits"))?.takes === true;
  drawOpenSending();
}

/** The edits that are not on the pedal yet, by their slot. */
const pendingEdits = () => (isKeptByNewer() ? []
  : Object.entries(kept.slots).filter(([, edit]) => isPending(edit)).map(([index, edit]) => [Number(index), edit]));

/** The button on the start page. It is only there if sending can work now. */
function drawOpenSending() {
  const canSend = takesEdits && !offline && isConnected() && !heard.state.read_only;
  $("open-sending").hidden = !canSend || !pendingEdits().length;
  if ($("sending").open) drawSending();
}

/** Whether an edit only empties its slot. */
const isDeletion = ({ stored }) => !stored.blocks.length && !stored.is_damaged && stored.name.trim() === "New Preset";

/** The preset that an edit was made from. `undefined` if it is a copy of one that the phone does not have any more. */
function originalOf({ copied_from: from, base }) {
  return from ? own?.stored[own.fingerprints?.indexOf(from)] : base;
}

/** Whether two presets have the same blocks in the same places. */
function hasSameBlocks(...both) {
  const [one, other] = both.map(({ blocks, fork }) => JSON.stringify([
    blocks.map((b) => [b.id, b.part_of, b.model, b.lane, b.position]), fork?.split, fork?.join,
  ]));
  return one === other;
}

/** Why there is no use in sending an edit, as far as the phone can tell. `null` if it can be tried. */
function whyUnsendable(edit) {
  const { stored, base } = edit;
  if (isSamePreset(stored, base)) return "Nothing in it is saved yet. Save it in Offline first.";
  const original = originalOf(edit);
  if (!isDeletion(edit) && original && !hasSameBlocks(original, stored)) {
    return "New and changed blocks cannot be sent yet. It stays on this phone.";
  }
  // An older version of the page did not note it. A copy can look the same, and differ in what snapshots do.
  if (edit.copied_from === undefined && base.blocks.length && stored.name !== base.name && !isDeletion(edit)) {
    return "This phone did not note whether this is a copy of another preset, so it cannot be sent.";
  }
  const names = [stored.name, ...stored.snapshots.map((s) => s.name)];
  return names.every(isShowable) ? null : `${UNSHOWABLE} Rename it in Offline first.`;
}

/** What somebody did to a preset offline, in a few words. */
function changeInWords(edit) {
  const { stored, base } = edit;
  if (isDeletion(edit)) return `Delete “${base.name}” on the pedal`;
  const original = originalOf(edit);
  if (edit.copied_from) return original ? `A copy of “${original.name}”` : "A copy of another preset";
  if (!base.blocks.length) return "New in an empty slot";
  const knobs = stored.blocks.flatMap((block, i) => block.params.filter(({ id, value }) =>
    base.blocks[i]?.params.find((p) => p.id === id)?.value !== value)).length;
  const areSwitched = stored.snapshots.some(({ enabled }, i) => enabled.join() !== base.snapshots[i].enabled.join());
  const words = [
    !hasSameBlocks(base, stored) && "blocks", knobs > 0 && hasSameBlocks(base, stored) && plural(knobs, "knob"),
    areSwitched && "what is on", stored.tempo !== base.tempo && "tempo",
    stored.name !== base.name && `name (it was “${base.name}”)`,
  ].filter(Boolean);
  return words.length ? `Changed: ${words.join(", ")}` : "Changed";
}

/** The first slot that nobody uses, on the pedal or on this phone. */
const firstBlank = () => presets.find((preset) => isNew(preset) && !(preset.index in kept.slots));

/** What can be answered to a question of the server: what the button says, and what is sent with it. */
function answersTo({ why, now, agreed }, edit) {
  if (why === "playing") return [["Send and load it again", { ...agreed, even_playing: true }]];
  const isGone = isDeletion(edit);
  const replaced = { ...agreed, replace: now.fingerprint, slot: undefined, only_if_blank: undefined };
  const answers = [[isGone ? "Delete anyway" : "Replace it", replaced]];
  const blank = firstBlank();
  // Without knowing what it was made from, the server could not put it in another slot.
  if (blank && !isGone && why !== "unknown") {
    const both = { ...agreed, slot: blank.index, only_if_blank: true, replace: undefined };
    const keepBoth = [`Keep both, this one in ${asOnPedal(blank.label)}`, both];
    if (why === "taken") return [keepBoth];
    answers.push(keepBoth);
  }
  return why === "taken" ? [] : answers;
}

/** What a question of the server means for the preset in this slot. */
function questionInWords({ why, now, words }, edit) {
  if (why === "playing" || why === "taken") return asOnPedal(words);
  const there = now.is_blank ? "The slot is empty now." : `It has “${now.name}” now.`;
  const copied = now.is_blank || isDeletion(edit) ? "" : " What you replace is backed up first.";
  return `${asOnPedal(words)} ${there}${copied}`;
}

/** One preset in the list: a tick, what was changed, and what became of it. */
function sendingRow([index, edit]) {
  const label = asOnPedal(presets[index].label);
  const name = isDeletion(edit) ? edit.base.name : edit.stored.name;
  const outcome = outcomes.get(index);
  const problem = whyUnsendable(edit);
  const tick = element("input", {
    type: "checkbox", checked: !problem && !leftOut.has(index),
    disabled: Boolean(problem || outcome?.why) || isSending,
    ariaLabel: `Send ${label} ${name}`,
    onchange() {
      if (tick.checked) leftOut.delete(index);
      else leftOut.add(index);
      drawSendButton();
    },
  });
  const row = element("div", { className: "sending-row", tabIndex: -1 },
    element("label", {}, tick, element("span", {}, element("strong", { textContent: `${label} ${name}` }),
      element("small", { textContent: changeInWords(edit) }))));
  row.dataset.slot = index;
  const isPartlySaved = edit.playing && !problem && "It also has changes that are not saved. Those stay on this phone.";
  for (const words of [problem, isPartlySaved, outcome?.why ? questionInWords(outcome, edit) : outcome?.words]) {
    if (words) row.append(element("p", { textContent: words }));
  }
  if (!outcome?.why) return row;
  const buttons = answersTo(outcome, edit).map(([textContent, agreed]) => element("button", {
    type: "button", textContent, disabled: isSending, onclick: () => sendAll([[index, agreed]]),
  }));
  const notNow = element("button", {
    type: "button", textContent: "Not now", disabled: isSending,
    onclick() {
      outcomes.set(index, { words: "Not sent. It stays on this phone." });
      leftOut.add(index);
      drawSending();
      backUpSent();
    },
  });
  row.append(element("div", { className: "sending-answers" }, notNow, ...buttons));
  return row;
}

/** One preset that is on the pedal now. */
const sentRow = ([index, { name, words }]) => element("div", { className: "sending-row" },
  element("strong", { textContent: `${asOnPedal(presets[index].label)} ${name}` }),
  element("p", { className: "is-sent", textContent: asOnPedal(words) }));

/** The slots that the button sends now. What waits for an answer is not among them. */
const chosenEdits = () => pendingEdits().filter(([index, edit]) =>
  !leftOut.has(index) && !outcomes.get(index)?.why && !whyUnsendable(edit)).map(([index]) => index);

/** The button says how many it sends. */
function drawSendButton() {
  const count = chosenEdits().length;
  const isReady = isConnected() && !heard.state.read_only;
  $("send-edits").disabled = isSending || !count || !isReady;
  write("send-edits", isSending ? "Sending…" : count ? `Send ${plural(count, "preset")}` : "Send");
}

/** The list of what is only on this phone, and of what was sent since it was opened. */
function drawSending() {
  const focused = document.activeElement?.closest?.(".sending-row")?.dataset.slot;
  const isOpen = ([index]) => Boolean(outcomes.get(index)?.why);
  // What needs an answer comes first, and what is done last.
  const pending = pendingEdits().sort((one, other) => isOpen(other) - isOpen(one));
  const open = pending.filter(isOpen).length;
  const sent = [...outcomes].filter(([, outcome]) => outcome.isSent);
  $("sending-list").replaceChildren(...pending.map(sendingRow), ...sent.map(sentRow));
  const isLost = !isConnected() && "The pedal is not connected right now.";
  const needsAnswer = open && !isSending
    && `${plural(open, "preset")} ${open === 1 ? "needs" : "need"} an answer from you.`;
  write("sending-text", isLost || needsAnswer || (pending.length
    ? "What you saved offline goes to these slots on your pedal."
    : "Everything is on your pedal."));
  if (focused && !$("sending").contains(document.activeElement)) {
    ($("sending-list").querySelector(`[data-slot="${focused}"]`) ?? $("close-sending")).focus();
  }
  drawSendButton();
}

/** What the server says to one edit. It is the same as to wait if there is no answer. */
async function offer(edit, index, agreed) {
  const { id, fingerprint, base, copied_from, stored } = edit;
  const body = {
    id, what: isDeletion(edit) ? "delete" : "change", fingerprint: fingerprint ?? null,
    base, copied_from: copied_from ?? undefined, stored, ...agreed, slot: agreed.slot ?? index,
  };
  try {
    const headers = { ...OWN_MARK.headers, "Content-Type": "application/json" };
    const response = await fetch("/offline-edits", {
      method: "POST", headers, body: JSON.stringify(body), signal: AbortSignal.timeout(SEND_PATIENCE),
    });
    if (response.ok) return await response.json();
  } catch { /* as below */ }
  return { answer: "wait", words: "The server did not answer. Send it again to see whether it arrived." };
}

/** Send one edit, and keep what became of it. Says whether the next one can follow. */
async function sendEdit(index, agreed = {}) {
  const edit = kept.slots[index];
  if (!edit.id) {
    // The same again has to have the same name, also after the app was closed halfway.
    edit.id = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
    await handOver();
  }
  const said = await offer(edit, index, agreed);
  if (said.answer === "done") {
    const slot = agreed.slot ?? index;
    outcomes.delete(index);
    outcomes.set(slot, { isSent: true, name: isDeletion(edit) ? edit.base.name : edit.stored.name, words: said.words });
    markSent(index, slot, said);
    needsBackup = true;
    await handOver();
    return true;
  }
  const { why, now, words } = said;
  outcomes.set(index, said.answer === "ask" ? { why, now, words, agreed } : { words: asOnPedal(words) });
  return said.answer !== "wait";
}

/** The slot has what was saved offline. It stays on the phone until a backup has it too, as Offline shows that one. */
function markSent(index, slot, { fingerprint, at }) {
  const { stored, playing, snapshot } = kept.slots[index];
  delete kept.slots[index];
  kept.slots[slot] = {
    taken: at, fingerprint, base: stored, copied_from: null, sent: { fingerprint, at, before: latestBackup ?? null },
    stored: structuredClone(stored), ...(playing && { playing, snapshot }),
  };
}

/** Forget what was sent, once the copy on this phone comes from a backup that was made after it. */
function forgetSent() {
  if (!keeper || !own || offline || isKeptByNewer()) return;
  const isInCopy = ([index, { sent }]) => sent && (fingerprintOf(index) === sent.fingerprint
    || (own.taken > sent.at && own.taken !== sent.before));
  const inCopy = Object.entries(kept.slots).filter(isInCopy);
  for (const [index, edit] of inCopy) {
    if (edit.playing) delete edit.sent;
    else delete kept.slots[index];
  }
  if (inCopy.length) handOver(false);
}

/** Send these one after another, each with what somebody agreed to. */
async function sendAll(edits) {
  if (isSending || isHeld()) return;
  isSending = true;
  drawSending();
  for (const [index, agreed] of edits) {
    const goesOn = await sendEdit(index, agreed);
    drawSending();
    if (!goesOn) break;
  }
  isSending = false;
  drawSending();
  backUpSent();
}

/** Have what was sent backed up, so that the copy on this phone is as new. Not while a question is open, as nothing can
 *  be sent during a backup. */
function backUpSent() {
  const isAsking = $("sending").open && [...outcomes.values()].some(({ why }) => why);
  if (!needsBackup || isSending || isAsking || offline || !isConnected()) return;
  needsBackup = !send({ type: "back_up" });
}

$("open-sending").onclick = () => {
  outcomes.clear();
  leftOut.clear();
  // Somebody may have been trying things out, so what is gone for good needs a tap of its own.
  for (const [index, edit] of pendingEdits()) if (isDeletion(edit)) leftOut.add(index);
  drawSending();
  $("sending").showModal();
};
$("send-edits").onclick = () => sendAll(chosenEdits().map((index) => [index]));
$("close-sending").onclick = () => $("sending").close();
$("sending").onclose = () => {
  backUpSent();
  tellOffline();
};
