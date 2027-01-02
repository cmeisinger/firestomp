/* The Gear page, and the details of an amp or effect. */

const WITH_CAB = "Amp+Cab";
const MICROPHONE = "Microphone";
let models = [];

/** Fetch every amp and effect. There are none without Line 6's data. */
async function loadModels() {
  const answer = await ask("/models");
  if (!answer) setTimeout(loadModels, 5000);
  models = answer ?? [];
  $("menu-gear").hidden = models.length === 0;
  drawBar();
  // As on the pedal, amps with their cab are also a type of their own.
  fillTypes($("gear-type"), models, models.some((m) => m.cab) ? [WITH_CAB] : []);
  drawGear();
  if (state) draw(); // places to add a block need something to add
}
loadModels();

/** The words of a text without accents, apostrophes and capitals: `Ram's Head` is `rams` and `head`. */
const wordsOf = (text) => text.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f'’]/g, "")
  .split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/** Whether a text has every word, in any order. `ac30` is also in `AC-30`, and `ts-808` in `TS808`. */
function hasWords(text, search) {
  const words = wordsOf(text);
  const has = (part) => words.some((word, i) => word.includes(part) || words.slice(i).join("").startsWith(part));
  return wordsOf(search).every(has);
}

/** How well a text has every word: 0 if they all are words in it, 1 if words in it begin with them, and 2 otherwise. */
function howFar(text, search) {
  const words = wordsOf(text);
  const far = (part) => (words.includes(part) ? 0 : words.some((word) => word.startsWith(part)) ? 1 : 2);
  return Math.max(0, ...wordsOf(search).map(far));
}

/**
 * The models of one type (any, if empty) that have every word, by category and then by the name shown. Whole words go
 * first: `rat` is not about an Arbitrator.
 */
function sorted(list, type, search) {
  const inWords = (m) => `${m.based_on ?? ""} ${m.name} ${m.category}`;
  const matching = list.filter((m) => (!type || m.category === type) && hasWords(inWords(m), search));
  const far = new Map(matching.map((m) => [m, howFar(inWords(m), search)]));
  const order = (a, b) => far.get(a) - far.get(b) || alphabetically(title(a), title(b));
  return [...groupBy(matching, (m) => m.category)].map(([category, group]) => [category, group.toSorted(order)])
    .toSorted(([, [a]], [, [b]]) => far.get(a) - far.get(b));
}

/** Put options in a menu in alphabetical order, after one for `all` of them. */
function fillMenu(select, all, options) {
  const names = [...new Set(options)].sort(alphabetically);
  select.replaceChildren(element("option", { value: "", textContent: all }),
    ...names.map((name) => element("option", { value: name, textContent: name })));
}

const fillTypes = (select, list, more = []) =>
  fillMenu(select, "All types", [...list.map((m) => m.category), ...more]);

const heading = (category, group) => element("h3", { textContent: `${category} (${group.length})` });
const nothing = () => element("p", { className: "empty", textContent: "Nothing matches." });

/** Nothing for the rest: only these come in versions that look the same. */
function cabNote(m) {
  const tag = (textContent) => [element("div", { className: "tag", textContent })];
  if (m.cab) return tag(`Matching cab: ${asLine6 ? m.cab_name : m.cab}`);
  return m.category === "Preamp" ? tag("Preamp, no cab") : [];
}

/** The models of the type chosen on the Gear page. */
const ofGearType = () => {
  const type = $("gear-type").value;
  return models.filter((m) => !type || (type === WITH_CAB ? m.cab : m.category === type));
};

/** The second step: how Line 6 divides the chosen type, such as Mono, Stereo and Legacy. */
function fillSubtypes() {
  const subtypes = $("gear-type").value ? ofGearType().flatMap((m) => m.subtypes) : [];
  fillMenu($("gear-subtype"), "All subtypes", subtypes);
  $("gear-subtype").hidden = !subtypes.length;
}

/** All gear that matches what is asked for, by category and then by name. */
function drawGear() {
  if (!models.length) return;
  const type = $("gear-type").value;
  const subtype = $("gear-subtype").value;
  const listed = ofGearType().filter((m) => !subtype || m.subtypes.includes(subtype));
  const groups = sorted(listed, "", $("gear-search").value);
  $("gear-list").replaceChildren(...groups.map(([category, group]) => element("section", {},
    heading([type || category, subtype].filter(Boolean).join(": "), group),
    element("div", { className: "gear" }, ...group.map(gearTile)))));
  if (!groups.length) $("gear-list").append(nothing());
}

/** One amp or effect on the Gear page. */
function gearTile(m) {
  return element("button", { type: "button", onclick: () => showDetails(m) },
    ...picture(m),
    element("div", { textContent: title(m) }),
    element("div", { className: "helix", textContent: helixName(m) }),
    ...cabNote(m));
}

$("gear-search").oninput = $("gear-subtype").onchange = () => {
  drawGear();
  scrollTo(0, 0);
};
$("gear-type").onchange = () => {
  fillSubtypes();
  drawGear();
  scrollTo(0, 0);
};

let detailed = null; // the model being looked at

/** Show what an amp or effect is, and what there is to set on it. */
async function showDetails(m) {
  detailed = m;
  $("details-title").textContent = title(m);
  const about = [m.category, m.subtypes.join(", "), helixName(m)].filter(Boolean).join(" · ");
  const options = element("div", { className: "options" });
  const story = element("div", { className: "story" });
  const used = element("div", { className: "used" }, element("p", { textContent: "Looking…" }));
  $("details-body").replaceChildren(...picture(m),
    ...relativeNote(m), element("p", { textContent: about }), ...cabNote(m), story,
    ...m.category === MICROPHONE ? [] : [element("h3", { textContent: "In your presets" }), used],
    ...m.category === MICROPHONE
      ? [element("p", { textContent: "To use it, open a cab on the Live page and choose it under Mic." })]
      : [element("h3", { textContent: "Available options" }),
        element("p", { textContent: "The value on the right is where each one starts." }), options]);
  $("details").showModal();
  $("close-details").focus({ preventScroll: true });
  $("details-body").scrollTop = 0;
  const asking = ask(`/models/${encodeURIComponent(m.id)}`);
  if (m.category !== MICROPHONE) drawUsed(m, used);
  const details = await asking;
  if (detailed !== m) return; // another one was opened meanwhile
  // It is about the real gear, so it does not go with Line 6's names.
  if (details?.about && !asLine6) story.replaceChildren(...storyOf(details.about));
  if (!details) options.textContent = "The options could not be loaded. Try again.";
  else if (!details.options.length) options.textContent = "It has none.";
  else options.replaceChildren(...details.options.map(optionRow));
}

/** What the photo shows, if that is not quite this one, such as a close relative. */
function relativeNote(m) {
  const shown = photos.find(({ file, shows }) => shows && file === imageOf(m));
  return shown ? [element("p", { className: "note", textContent: `Photo: ${shown.shows}.` })] : [];
}

/** Which slots have it, and how many are not known yet. */
async function presetsWith(m) {
  if (!offline) return ask(`/models/${encodeURIComponent(m.id)}/presets`);
  const isIt = (block) => block.name === m.name && block.category === m.kind && block.based_on === m.based_on;
  const slots = presets.map((p) => p.index).filter((index) => offline.stored[index].blocks.some(isIt));
  return { slots, unknown: 0 };
}

/** List the presets that have it, to go to one of them. */
async function drawUsed(m, used) {
  const found = await presetsWith(m);
  if (detailed !== m || !$("details").open) return;
  const line = (textContent) => element("p", { textContent });
  if (!found) return used.replaceChildren(line("The presets could not be looked through. Try again."));
  const { slots, unknown } = found;
  const buttons = presets.filter((p) => slots.includes(p.index)).map((p) => element("button", {
    type: "button", textContent: `${asOnPedal(p.label)} ${p.name}`, onclick: () => goTo(p.index),
  }));
  const more = unknown ? [line(`Still looking through ${plural(unknown, "preset")}…`)] : [];
  used.replaceChildren(...buttons, ...buttons.length || unknown ? more : [line("None of them has it as it is saved.")]);
  if (unknown) setTimeout(() => { if (detailed === m && $("details").open) drawUsed(m, used); }, 1500);
}

/** Look at a preset on the Live page. */
function goTo(index) {
  $("details").close();
  if (index === state.preset) openPage("sound");
  else load(index, true);
}

/** What the real gear is like, and if somebody noted it down, who plays it and where to hear it. */
function storyOf({ about, users = [], videos = [] }) {
  const watch = (id) => element("p", {},
    outside(`https://www.youtube.com/watch?v=${encodeURIComponent(id)}`, "Watch a video on YouTube"));
  return [element("p", { className: "note", textContent: about }),
    ...users.length ? [element("p", {}, element("b", { textContent: "Notable users: " }), users.join(", "))] : [],
    ...videos.map(watch)];
}

/** One of the things to set on it. */
function optionRow({ name, note, default: start, range, choices: named }) {
  return element("div", { className: "option" },
    element("div", { className: "param-head" }, element("span", { textContent: name }),
      element("output", { textContent: start, ariaLabel: `Starts at ${start}` })),
    ...note && !asLine6 ? [element("p", { className: "note", textContent: note })] : [],
    element("p", { textContent: range ? `${range[0]} to ${range[1]}` : named.join(", ") }));
}

/** A link to another site. That site is not told where it was opened from. */
const outside = (href, textContent) =>
  element("a", { href, textContent, target: "_blank", rel: "noreferrer" });
$("close-details").onclick = () => $("details").close();
