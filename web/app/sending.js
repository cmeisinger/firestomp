/* Sending what was changed offline to the pedal, once somebody asks for it. The server checks each slot first, and
   asks before it replaces something that nobody here has seen. docs/api-offline.md has what is sent and answered. */

/** How long the server can take for one preset, in milliseconds. A real pedal needed about three seconds. */
const SEND_PATIENCE = 45000;
/** The same for one that the pedal has to build first. */
const BUILD_PATIENCE = 90000;

/** How long the list waits for the words of values, in milliseconds. */
const WORDS_PATIENCE = 5000;
/** How long a knob has to rest before the server is asked how its value is written, in milliseconds. */
const WORDS_AFTER = 300;
const FEW_CHANGES = 3; // as many as are shown before a tap
/** How long a new question cannot be answered, in milliseconds: it comes to where something else was tapped. */
const AFTER_ANSWER = 500;
/** When sending one preset takes so long that it could look as if the app hangs, in milliseconds. */
const SLOW = 5000;

let takesEdits = null; // whether this server puts offline edits on the pedal, once it has said so
let buildsBlocks = false; // whether it also has the pedal build presets with other blocks
let hasAskedToSend = false; // since the app was opened, or came back from Offline
let isSending = false;
let hindrance = ""; // why nothing can be built now, as the server said when the list was opened
let isLastOne = false; // somebody wants no other one to follow
let isFollowed = false; // another one comes after the one that is being sent
let progress = ""; // which preset is being sent
let needsBackup = false; // as something was sent, and the copy on this phone is older
const leftOut = new Set(); // the slots that nobody wants to send now
const unfolded = new Set(); // the slots that show all their changes
const asWritten = new Map(); // how the pedal writes the knobs that were turned offline
const unbuildable = new Map(); // what the server said about those that the pedal cannot build
const outcomes = new Map(); // what became of each slot's edit since the list was opened

/** Ask the server whether it takes offline edits at all. An app can be opened long before the server is there, so this
    is asked with each connection, and no answer is not a no. */
async function askWhetherTaken() {
  if (!keeper) return;
  try {
    const response = await fetch("/offline-edits", OWN_MARK);
    if (response.ok) {
      const { takes, blocks } = await response.json();
      takesEdits = takes === true;
      buildsBlocks = blocks === true;
    } else if (response.status === 404) takesEdits = false; // it is too old
  } catch { /* as above */ }
  drawConnection();
}

/** The edits that are not on the pedal yet, by their slot. */
const pendingEdits = () => (isKeptByNewer() ? []
  : Object.entries(kept.slots).filter(([, edit]) => isPending(edit)).map(([index, edit]) => [Number(index), edit]));

/** The button on the start page. It is there from the start if it can be of use, so that nothing moves later. */
function drawOpenSending() {
  const canSend = Boolean(takesEdits && !offline && isConnected() && !heard.state.read_only);
  const isUseless = !keeper || takesEdits === false || heard.state?.read_only || !pendingEdits().length;
  $("open-sending").hidden = Boolean(isUseless);
  $("open-sending").disabled = !canSend;
  if ($("sending").open) drawSending();
  askToSend(canSend && !isUseless);
}

/** Ask once about what was changed offline, on the start page and when it can be sent. */
function askToSend(canSend) {
  const question = $("ask-sending");
  if (question.open && !canSend) {
    question.close();
    hasAskedToSend = false; // nobody answered
  }
  // Somebody who was on another page is taken back there, to play.
  const isElsewhere = started || left || place || $("start").hidden || document.querySelector("dialog[open]");
  // What cannot be sent would be asked about every time, and nobody could do anything about it.
  const isInVain = pendingEdits().every(([, edit]) => whyUnsendable(edit));
  // Without the presets, nobody can say that of a copy. Once they are there, this is called again.
  if (!canSend || !own || hasAskedToSend || isSending || isElsewhere || isInVain) return;
  hasAskedToSend = true;
  write("ask-sending-title", `You changed ${plural(pendingEdits().length, "preset")} offline`);
  $("review-edits").disabled = true;
  setTimeout(() => { $("review-edits").disabled = false; }, AFTER_ANSWER);
  question.showModal();
}
$("send-later").onclick = () => $("ask-sending").close();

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

/** Whether the pedal has to build a preset for an edit, as it has other blocks. */
function needsBuilding(edit) {
  const original = originalOf(edit);
  return Boolean(!isDeletion(edit) && original && !hasSameBlocks(original, edit.stored));
}

/** Why there is no use in sending an edit, as far as the phone can tell. `null` if it can be tried. */
function whyUnsendable(edit) {
  const { stored, base } = edit;
  if (isSamePreset(stored, base)) return "You have not saved these changes yet. Save them in Offline first.";
  if (needsBuilding(edit) && !buildsBlocks) {
    return "This server cannot send presets with added, replaced, moved or removed blocks."
      + " This one stays on this phone.";
  }
  // An older version of the page did not note it. A copy can look the same, and differ in what snapshots do.
  if (edit.copied_from === undefined && base.blocks.length && stored.name !== base.name && !isDeletion(edit)) {
    return "It may be a copy of another preset, so it cannot be sent. It stays on this phone.";
  }
  const names = [stored.name, ...stored.snapshots.map((s) => s.name)];
  if (!names.every(isShowable)) return `${UNSHOWABLE} Change the name of the preset or its snapshot in Offline first.`;
  return unbuildable.get(edit) ?? null;
}

/** Ask the server about each preset that has to be built, so that the list says at once which ones cannot be. */
async function learnWhatCanBeBuilt() {
  for (const [index, edit] of pendingEdits()) {
    if (!needsBuilding(edit) || whyUnsendable(edit)) continue;
    const said = await offer(edit, index, { even_building: true, only_check: true });
    if (!$("sending").open || isSending) return;
    if (said.answer === "wait") {
      hindrance = asOnPedal(said.words);
      drawSending();
      return; // it is the same for all of them
    }
    if (said.answer !== "refused") continue;
    unbuildable.set(edit, asOnPedal(said.words));
    drawSending();
  }
}

/** A name for one value of a knob. */
const valueKey = ({ model }, { id, value }) => JSON.stringify([model, id, value]);

/** The knobs of a block, with what the server said about those that were turned without it. */
const withWords = (block) => ({
  ...block, params: block.params.map((p) => ({ ...p, text: p.text ?? asWritten.get(valueKey(block, p)) ?? null })),
});

let wordsTimer = 0;

/** A browser is not told beforehand how knobs are written, so the server is asked once a knob rests. The placeholder
 *  presets have knobs of their own, which it does not know. */
function askForWords() {
  clearTimeout(wordsTimer);
  if (keeper || !offline.isOwn) return;
  wordsTimer = setTimeout(async () => {
    const playing = offline?.playing;
    if (playing) await learnWordsOf([playing]);
    if (playing && offline?.playing === playing) { // still the same one
      playing.blocks = playing.blocks.map(withWords);
      show(offlineState());
    }
  }, WORDS_AFTER);
}

/** Ask how the pedal writes what was turned offline. Without an answer, the list only says up or down. */
const learnWords = () => learnWordsOf(pendingEdits()
  .flatMap(([, edit]) => [comparedWith(edit), edit.stored]).filter(Boolean));

/** Ask how the pedal writes the knobs of these presets that have no words yet. */
async function learnWordsOf(shown) {
  const unknown = shown.flatMap(({ blocks }) => blocks.flatMap((block) => block.params
    .filter((p) => !p.text && !p.options.length && block.model).map((p) => valueKey(block, p))));
  const wanted = [...new Set(unknown)].filter((key) => !asWritten.has(key));
  if (!wanted.length) return;
  try {
    const response = await fetch("/offline-edits/values", {
      method: "POST", headers: { ...OWN_MARK.headers, "Content-Type": "application/json" },
      body: `[${wanted.join()}]`, signal: AbortSignal.timeout(WORDS_PATIENCE),
    });
    const texts = response.ok ? await response.json() : [];
    texts.forEach((text, i) => { if (text) asWritten.set(wanted[i], text); });
  } catch { /* as above */ }
}

/** What an edit is, if it is more than changes to the preset in its slot. */
function editInWords(edit) {
  const { stored, base } = edit;
  if (isDeletion(edit)) return `Deletes “${base.name}” from the pedal. Tick it if you want that.`;
  const from = comparedWith(edit);
  if (edit.copied_from) {
    const copy = from ? `A copy of “${from.name}”` : "A copy of another preset";
    return base.blocks.length || base.is_damaged ? `${copy}. It replaces “${base.name}”.` : copy;
  }
  return base.blocks.length || isSamePreset(stored, base) ? "" : "New in an empty slot";
}

/** The preset that the values of an edit are compared with. `undefined` if there is none that says much. */
function comparedWith(edit) {
  const original = originalOf(edit);
  return !isDeletion(edit) && original?.blocks.length ? original : undefined;
}

/** In which snapshots a block was switched: "on → off in snapshot 2", without them if it was in all. */
function switchesInWords(before, now) {
  return [true, false].flatMap((isOn) => {
    const places = now.flatMap((is, i) => (is === isOn && before[i] !== is ? [i + 1] : []));
    if (!places.length) return [];
    const words = isOn ? "off → on" : "on → off";
    const all = places.length > 1 ? `s ${places.slice(0, -1).join(", ")} and ${places.at(-1)}` : ` ${places[0]}`;
    return [places.length === now.length ? words : `${words} in snapshot${all}`];
  });
}

/** What is different between two stored presets, one by one: of what, how, and in which block, if it is one. */
function changesOffline(before, now) {
  const inSnapshots = ({ blocks, snapshots }, block) => snapshots.map((s) => s.enabled[blocks.indexOf(block)]);
  // The same gear can have another name in another backup.
  const pairs = hasSameBlocks(before, now) ? now.blocks.map((block, i) => [before.blocks[i], block])
    : pairUp(before.blocks, now.blocks);
  const blocks = pairs.flatMap(([old, block]) => {
    const isStaying = old && block;
    // A cab goes on and off with its amp.
    const canSwitch = isStaying && block.part_of === null;
    const switches = canSwitch ? switchesInWords(inSnapshots(before, old), inSnapshots(now, block)) : [];
    // Which snapshot is on says nothing about what was switched, so that is not compared here.
    const others = isStaying && old.model !== block.model ? ["another model with the same name"]
      : isStaying ? blockChanges({ ...withWords(old), enabled: block.enabled }, withWords(block), () => false)
        : blockChanges(old, block);
    return [...switches, ...others].map((how) => [title(block ?? old), how, block ?? old]);
  });
  // What is assigned to a block that was added or removed comes and goes with it.
  const assigned = ({ assignments, footswitches }, side) => {
    const placeOfPair = ({ block }) => pairs.findIndex((pair) => pair[0] && pair[1] && pair[side].id === block);
    const staying = assignments.map((one) => ({ ...one, block: placeOfPair(one) })).filter((one) => one.block >= 0);
    return { footswitches, assignments: staying };
  };
  const places = ({ fork }, side) => JSON.stringify([fork?.split, fork?.join,
    pairs.map((pair) => [pair[side].lane, pair[side].position])]);
  const isMoved = pairs.every(([old, block]) => old && block) && places(before, 0) !== places(now, 1);
  const tempos = [before, now].map(({ tempo }) => Number(tempo.toFixed(1)));
  const changes = [
    ...before.name === now.name ? [] : [["Name", `${before.name} → ${now.name}`]],
    ...before.tempo === now.tempo ? []
      : [["Tempo", tempos[0] === tempos[1] ? "slightly different" : tempos.join(" → ")]],
    ...blocks,
    ...isMoved ? [["Blocks", "in other places"]] : [],
    ...isSamePreset(assigned(before, 0), assigned(now, 1)) ? [] : [["Footswitches and pedals", "do something else"]],
    ...now.snapshots.flatMap(({ name }, i) => (name === before.snapshots[i].name ? []
      : [[`Snapshot ${i + 1}`, `${before.snapshots[i].name} → ${name}`]])),
  ];
  return changes.length || isSamePreset(before, now) ? changes : [["Some settings", "changed"]];
}

/** Such changes as a list, with the name of a block only once. */
function listByBlock(changes) {
  const items = [];
  let last;
  for (const [what, how, block] of changes) {
    if (!block || block !== last) items.push(element("li", {}, element("b", { textContent: what })));
    items.at(-1).append(element("span", { textContent: how }));
    last = block;
  }
  return items;
}

/** The list of what is different in one preset. A long one shows the rest after a tap. */
function changesOf(index, edit) {
  const from = comparedWith(edit);
  // A copy always has a slot of its own, and mostly a name of its own, too.
  const before = edit.copied_from ? { ...from, name: edit.stored.name } : from;
  const changes = from ? changesOffline(before, edit.stored) : [];
  if (!changes.length) return [];
  const isWhole = unfolded.has(index) || changes.length <= FEW_CHANGES + 1;
  // Snapshots that were never played follow the one that plays, and the phone does not know which those are.
  const isInSome = changes.some(([, how]) => /(?:on|off) in snapshots? /.test(how));
  const others = element("p", {
    textContent: "If you never played one of the other snapshots on the pedal, a block can go on or off there, too."
      + " Check them after sending.",
  });
  const list = element("ul", { className: "changes", ariaLabel: "What changed" },
    ...listByBlock(isWhole ? changes : changes.slice(0, FEW_CHANGES)));
  // The pedal has something else by now, so its values are not those on the left.
  const isOlder = outcomes.get(index)?.isOlder && !edit.copied_from;
  const hint = element("p", { textContent: "Compared with the version you started from:" });
  const parts = [...isOlder ? [hint] : [], list, ...isInSome ? [others] : []];
  if (isWhole) return parts;
  const more = element("button", {
    type: "button", className: "more-changes", textContent: `Show ${changes.length - FEW_CHANGES} more changes`,
    onclick() {
      unfolded.add(index);
      drawSending();
    },
  });
  return [...parts, more];
}

/** The first slot that nobody uses, on the pedal or on this phone. */
const firstBlank = () => presets.find((preset) => isNew(preset) && !(preset.index in kept.slots));

/** What can be answered to a question of the server: what the button says, and what is sent with it. */
function answersTo({ why, now, agreed }, index, edit) {
  const isGone = isDeletion(edit);
  if (why === "playing") return [[isGone ? "Delete it now" : "Send it now", { ...agreed, even_playing: true }]];
  if (why === "building") return [["Build it now", { ...agreed, even_building: true }]];
  const replaced = { ...agreed, replace: now.fingerprint, slot: undefined, only_if_blank: undefined };
  const there = now.is_blank ? `Put it in ${asOnPedal(presets[index].label)}` : "Replace the one on the pedal";
  const answers = why === "taken" ? [] : [[isGone ? `Delete “${now.name}”` : there, replaced]];
  const blank = firstBlank();
  // Without knowing what it was made from, the server could not put it in another slot.
  if (blank && !isGone && why !== "unknown" && !now.is_blank) {
    const both = { ...agreed, slot: blank.index, only_if_blank: true, replace: undefined };
    answers.push([`Keep both, put mine in ${asOnPedal(blank.label)}`, both]);
  }
  return answers;
}

/** What a question of the server means for the preset in this slot. */
function questionInWords({ why, now, words }, index, edit) {
  if (["playing", "taken", "building"].includes(why)) return asOnPedal(words);
  const moved = presets[now.moved_to];
  const isIn = moved ? ` The version you started from is in ${asOnPedal(moved.label)} now.` : "";
  if (now.is_blank) return `${asOnPedal(presets[index].label)} on the pedal is empty now.${isIn}`;
  const verb = isDeletion(edit) ? "delete" : "replace";
  return `${asOnPedal(words)} It has “${now.name}” now.${isIn} If you ${verb} that, it is backed up first.`;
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
  const what = editInWords(edit);
  const row = element("div", { className: "sending-row", tabIndex: -1 },
    element("label", {}, tick, element("span", {}, element("strong", { textContent: `${label} ${name}` }),
      ...what ? [element("small", { textContent: what })] : [])));
  row.dataset.slot = index;
  const isPartlySaved = edit.playing && !problem
    && "Only what you saved is sent. Your newer changes stay on this phone.";
  const isBuilt = !problem && needsBuilding(edit) && !outcome?.why && "The pedal has to build this one.";
  const said = outcome?.why ? questionInWords(outcome, index, edit) : outcome?.words;
  for (const words of [problem, isBuilt, isPartlySaved, said]) {
    if (words) row.append(element("p", { textContent: words }));
  }
  const changes = changesOf(index, edit);
  if (!outcome?.why) {
    row.append(...changes);
    return row;
  }
  const buttons = answersTo(outcome, index, edit).map(([textContent, agreed]) => element("button", {
    type: "button", textContent, disabled: isSending, onclick: () => sendAll([[index, agreed]]),
  }));
  const notNow = element("button", {
    type: "button", textContent: "Not now", disabled: isSending,
    onclick() {
      outcomes.set(index, { words: "Not sent. It stays on this phone.", isOlder: outcome.isOlder });
      leftOut.add(index);
      drawSending();
      backUpSent();
    },
  });
  // However long the list is, the answers are in sight.
  row.append(element("div", { className: "sending-answers" }, notNow, ...buttons), ...changes);
  return row;
}

/** One preset that is on the pedal now. */
const sentRow = ([index, { name, words }]) => element("div", { className: "sending-row" },
  element("strong", { textContent: `${asOnPedal(presets[index].label)} ${name}` }),
  element("p", { className: "is-sent", textContent: asOnPedal(words) }));

/** The slots that the button sends now. What waits for an answer is not among them. */
const chosenEdits = () => pendingEdits().filter(([index, edit]) =>
  !leftOut.has(index) && !outcomes.get(index)?.why && !whyUnsendable(edit)).map(([index]) => index);

/** The button says how many it sends, and how many of them are gone then. */
function drawSendButton() {
  const chosen = chosenEdits();
  const gone = chosen.filter((index) => isDeletion(kept.slots[index])).length;
  const sent = chosen.length - gone;
  $("close-sending").disabled = isSending;
  $("stop-sending").hidden = !isSending || !isFollowed;
  $("stop-sending").disabled = isLastOne;
  write("stop-sending", isLastOne ? "Stopping after this one…" : "Stop after this one");
  $("send-edits").disabled = isSending || !chosen.length || !isConnected() || heard.state.read_only;
  const words = [
    sent > 0 && `send ${plural(sent, "preset")}`, gone > 0 && `delete ${sent ? gone : plural(gone, "preset")}`,
  ].filter(Boolean).join(", ") || "send";
  write("send-edits", isSending ? "Sending…" : words[0].toUpperCase() + words.slice(1));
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
  const needsAnswer = open
    && `${plural(open, "preset")} ${open === 1 ? "needs" : "need"} an answer from you.`;
  const isPartlyDone = sent.length > 0 && `${plural(sent.length, "preset")} ${sent.length === 1 ? "is" : "are"} done.`
    + " The others are still only on this phone.";
  const isAllDone = !pending.length && "All your changes are on the pedal.";
  write("sending-text", progress || isLost || isAllDone || needsAnswer || isPartlyDone || hindrance
    || "Each preset you send replaces the one in its slot on the pedal. The old one is backed up first.");
  if (focused && !$("sending").contains(document.activeElement)) {
    ($("sending-list").querySelector(`[data-slot="${focused}"]`) ?? $("close-sending")).focus();
  }
  drawSendButton();
}

/** What the server says to one edit. It is the same as to wait if there is no answer. */
async function offer(edit, index, agreed) {
  const { id, fingerprint, base, copied_from, stored } = edit;
  const body = {
    // What was looked at before may be another version by now, so that is not remembered as this one.
    id: id ?? "unnamed", what: isDeletion(edit) ? "delete" : "change", fingerprint: fingerprint ?? null,
    base, copied_from: copied_from ?? undefined, stored, ...agreed, slot: agreed.slot ?? index,
  };
  try {
    const headers = { ...OWN_MARK.headers, "Content-Type": "application/json" };
    const response = await fetch("/offline-edits", {
      method: "POST", headers, body: JSON.stringify(body),
      signal: AbortSignal.timeout(agreed.even_building ? BUILD_PATIENCE : SEND_PATIENCE),
    });
    const said = response.ok && await response.json();
    if (said?.answer) return said;
    // It would be the same the next time, and hold up those after it.
    if ([400, 413, 422].includes(response.status)) {
      return { answer: "refused", words: "The server cannot read this one. It stays on this phone." };
    }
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
  const there = outcomes.get(index)?.now;
  const said = await offer(edit, index, agreed);
  if (said.answer === "done") {
    const slot = agreed.slot ?? index;
    const wasEmpty = agreed.only_if_blank || (there ? there.is_blank : !edit.base.blocks.length);
    // The server keeps no earlier version of a sound that stays.
    const [before, after] = [edit.base, edit.stored].map((preset) => ({ ...preset, name: "" }));
    const isOnlyName = !there && isSamePreset(before, after);
    const words = wasEmpty || isOnlyName ? said.words : `${said.words} The old one is under Earlier versions.`;
    outcomes.delete(index);
    outcomes.set(slot, { isSent: true, name: isDeletion(edit) ? edit.base.name : edit.stored.name, words });
    markSent(index, slot, said);
    needsBackup = true;
    await handOver();
    return true;
  }
  const { why, now, words } = said;
  if (said.answer === "refused") leftOut.add(index);
  // To try again is to send the same with the same yes. Otherwise "Keep both" could make a second copy.
  const isAsking = said.answer === "ask";
  const isOlder = ["changed", "unknown"].includes(why) || outcomes.get(index)?.isOlder;
  outcomes.set(index, isAsking ? { why, now, words, agreed, isOlder }
    : { words: asOnPedal(words), now: there, agreed, isOlder });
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
  isLastOne = false;
  hindrance = "";
  keepAwake();
  let slow;
  try {
    for (const [at, [index, agreed]] of edits.entries()) {
      const which = edits.length > 1 ? `, ${at + 1} of ${edits.length}` : "";
      const what = `${asOnPedal(presets[index].label)}${which}`;
      progress = agreed?.even_building
        ? `Building and sending ${what}. You can hear it. Leave the pedal alone.` : `Sending ${what}…`;
      isFollowed = at < edits.length - 1;
      drawSending();
      slow = setTimeout(() => {
        progress += " This can take up to a minute. Your changes are safe on this phone.";
        drawSending();
      }, SLOW);
      const goesOn = await sendEdit(index, agreed);
      clearTimeout(slow);
      progress = "";
      if (!goesOn && at < edits.length - 1) outcomes.get(index).words += " The ones after it were not sent.";
      drawSending();
      if (!goesOn || isLastOne) break;
    }
    if (edits.some(([, agreed]) => agreed)) await new Promise((done) => { setTimeout(done, AFTER_ANSWER); });
  } finally {
    // The list cannot be closed meanwhile, so nothing may leave it like that.
    clearTimeout(slow);
    progress = "";
    isSending = false;
    keepAwake();
    drawSending();
    // Questions come first, and that may be above what shows.
    if (hasQuestion()) $("sending-list").scrollTop = 0;
  }
  backUpSent();
}

/** Whether the server wants to know something about any of them. */
const hasQuestion = () => [...outcomes.values()].some(({ why }) => why);

/** Have what was sent backed up, so that the copy on this phone is as new. Not while a question is open, as nothing can
 *  be sent during a backup. */
function backUpSent() {
  const isAsking = $("sending").open && hasQuestion();
  if (!needsBackup || isSending || isAsking || offline || !isConnected()) return;
  needsBackup = !send({ type: "back_up" });
}

$("open-sending").onclick = $("review-edits").onclick = async () => {
  $("ask-sending").close();
  outcomes.clear();
  leftOut.clear();
  unfolded.clear();
  unbuildable.clear();
  hindrance = "";
  // Somebody may have been trying things out, so what is gone for good needs a tap of its own.
  for (const [index, edit] of pendingEdits()) if (isDeletion(edit)) leftOut.add(index);
  drawSending();
  $("sending").showModal();
  const before = asWritten.size;
  await learnWords();
  // A tap while it is drawn again could miss what it was for.
  if ($("sending").open && asWritten.size > before) drawSending();
  learnWhatCanBeBuilt();
};

/** Send what is ticked, and have the pedal build what it has to. */
const sendChosen = () => sendAll(chosenEdits().map((index) => {
  const agreed = outcomes.get(index)?.agreed;
  return [index, needsBuilding(kept.slots[index]) ? { ...agreed, even_building: true } : agreed];
}));
$("send-edits").onclick = () => {
  const built = chosenEdits().filter((index) => needsBuilding(kept.slots[index])).length;
  if (!built) {
    sendChosen();
    return;
  }
  write("build-title", `The pedal builds ${plural(built, "preset")}`);
  const { length: count } = state?.tries ?? [];
  const tries = count === 1 ? "one try. It will be gone, so save it first if you want to keep it."
    : `${count} tries. They will be gone, so save what you want to keep first.`;
  $("build-tries").hidden = !count;
  write("build-tries", `The preset that is playing has ${tries}`);
  $("build-presets").showModal();
};
$("build-later").onclick = () => $("build-presets").close();
$("build-now").onclick = () => {
  $("build-presets").close();
  sendChosen();
};
$("stop-sending").onclick = () => {
  isLastOne = true;
  drawSendButton();
};
$("close-sending").onclick = () => $("sending").close();
// Until all is through, nothing may be changed in Offline.
$("sending").oncancel = (event) => { if (isSending) event.preventDefault(); };
$("sending").onclose = () => {
  backUpSent();
  tellOffline();
};
