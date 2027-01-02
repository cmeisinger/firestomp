/* The Set lists page and the page of one list, and playing through a list on the Live page. */

let setlists = []; // what the server has
let shownList = Number(recall("shown-set-list")) || null; // the one whose page was opened last
// The song that is on, and the list it is played from. If it was taken out of the list, `gone` has its name, and
// the songs that were before and after it, the nearest first.
let songNow = recallSong();
// The song whose preset the pedal was asked for, until it plays. `isUnsure` if the line was lost since.
let songNext = null;
let newList = null; // the name of the list that was asked for, to open it once it is there
let drawnList = null; // what the songs on screen were drawn from

/** What was on when the app was last open. */
function recallSong() {
  try {
    return JSON.parse(recall("song-now"));
  } catch {
    return null; // whatever stands there must not keep the app from starting
  }
}

/** Note which song is on. `null` stops playing from a list. */
function setSong(song) {
  songNow = song && { list: song.list, song: song.song, gone: song.gone };
  songNext = null;
  remember("song-now", JSON.stringify(songNow));
  drawSetlists();
}

const setlistOf = (id) => setlists.find((list) => list.id === id);

/**
 * The list that is played from, the place of a song in it, and the songs `before` and `after` it. If the song was taken
 * out, `isGone` says so, and it is between those two. `null` if there is nothing to play from.
 */
function placeInSet({ list: id, song, gone } = {}) {
  const list = setlistOf(id);
  if (!list?.songs.length) return null;
  const { songs } = list;
  const at = songs.findIndex((one) => one.id === song);
  if (at >= 0) return { list, at, before: songs[at - 1], after: songs[at + 1], isGone: false };
  if (!gone) return null;
  // Others may have been taken out or moved since.
  const [before, after] = [gone.before, gone.after].map((ids) =>
    ids.map((one) => songs.find((other) => other.id === one)).find(Boolean));
  // If nothing is left of those after it, others may have been added since.
  return { list, at, before, after: after ?? songs[songs.indexOf(before) + 1], isGone: true };
}

/** What a song is called: by its own name, or else by that of its preset. */
const songInWords = ({ name, preset }) => name || presets[preset]?.name;

/** Take the lists from the server. */
function takeSetlists(lists) {
  const on = placeInSet(songNow ?? undefined);
  setlists = lists;
  if (on && !on.isGone && !placeInSet(songNow)) { // its sound plays on, and the set goes on
    const ids = on.list.songs.map((song) => song.id);
    songNow.gone = {
      name: songInWords(on.list.songs[on.at]), before: ids.slice(0, on.at).reverse(), after: ids.slice(on.at + 1),
    };
    remember("song-now", JSON.stringify(songNow));
  }
  named = null; // it was taken, so no later problem is about it
  const added = newList !== null && lists.find((list) => list.name === newList);
  drawSetlists();
  if (added) {
    newList = null;
    openList(added.id);
  }
}

/** Show them, wherever they are in sight. */
function drawSetlists() {
  if (carried?.strip === $("song-list") && carried.dropped) stopCarrying();
  if (state) drawStage(); // with the song that is on
  if (pageNow() === "setlists") drawListOfLists();
  if (pageNow() === "setlist") drawSongs();
}

/** Every set list, by name. */
function drawListOfLists() {
  const none = "No set lists yet. Make one, and add songs in the order you play them, each with its preset.";
  write("setlists-note", offline ? "Set lists do not work offline." : setlists.length ? "" : none);
  $("new-setlist").hidden = Boolean(offline);
  const giveBack = keepFocus($("setlist-list"));
  const sorted = offline ? [] : setlists.toSorted((a, b) => alphabetically(a.name, b.name));
  $("setlist-list").replaceChildren(...sorted.map(({ id, name, songs }) => {
    const isOn = placeInSet(songNow ?? undefined)?.list.id === id;
    const open = element("button", { type: "button", onclick: () => openList(id) },
      element("span", { textContent: name }),
      element("span", {
        className: isOn ? "playing" : "what", textContent: `${isOn ? "Playing · " : ""}${plural(songs.length, "song")}`,
      }));
    open.dataset.list = id;
    return open;
  }));
  giveBack();
}

/** Open the page of one. */
function openList(id) {
  shownList = id;
  remember("shown-set-list", id);
  openPage("setlist");
  drawSetlists();
}

/** The songs of the list that is open. */
function drawSongs() {
  const list = offline ? null : setlistOf(shownList);
  const on = placeInSet(songNow ?? undefined);
  const isOn = Boolean(list) && on?.list === list;
  const onNow = isOn && !on.isGone ? on.at : null;
  write("setlist-title", list?.name ?? "Set list");
  for (const id of ["song-list", "add-songs", "change-setlist"]) $(id).hidden = !list;
  $("stop-set").hidden = !isOn;
  if (!list) {
    write("setlist-note", offline ? "Set lists do not work offline." : "This set list is no longer there.");
    return;
  }
  const note = "Tap a song to play from there. Press one for a moment to drag it to another place.";
  write("setlist-note", !list.songs.length ? "No songs yet. Add the first one." : state?.read_only ? "" : note);
  const drawnFrom = JSON.stringify([list, onNow, state?.read_only,
    list.songs.map(({ preset }) => presets[preset]?.name), isNumbered()]);
  if (drawnFrom === drawnList) return;
  drawnList = drawnFrom;
  if (carried?.strip === $("song-list")) stopCarrying(); // what it was carried over is replaced
  const giveBack = keepFocus($("song-list"));
  $("song-list").replaceChildren(...list.songs.map((song, at) => songRow(list, song, at, onNow === at)));
  giveBack();
}

/** One song in the list, with a button to change it. */
function songRow(list, song, at, isOn) {
  const preset = presets[song.preset];
  const sound = preset ? presetInWords(preset) : "";
  const play = element("button", {
    type: "button", disabled: Boolean(state?.read_only), onclick: () => playSong(list, song, true),
    ariaCurrent: isOn ? "true" : null,
  }, element("span", { textContent: `${at + 1}. ${songInWords(song)}` }),
  element("span", { className: isOn ? "playing" : "what", textContent: sound }));
  play.dataset.song = song.id;
  const more = element("button", {
    type: "button", textContent: "…", ariaLabel: `Change or remove ${songInWords(song)}`,
    onclick: () => openSong(list, song),
  });
  more.dataset.change = song.id;
  return element("div", { className: "track-row song" }, play, more);
}

/* ---------- Playing ---------- */

/** Whether the pedal is still on its way to another preset. */
const isUnderWay = () => Boolean(steps)
  || Boolean(songNext && !songNext.isUnsure && Date.now() - songNext.since < ANSWER);

/** Play a song from a list: load its preset, unless that is on, and `look` at it on the Live page. */
function playSong(list, song, look = false) {
  const next = { list: list.id, song: song.id };
  if (song.preset === state.preset && !isUnderWay()) {
    setSong(next);
    if (look) openPage("sound");
    return;
  }
  load(song.preset, look, null, next);
}

/** The song that was tapped is on once the pedal has its preset. Until then, and without it, the last one stays. */
function arriveAtSong() {
  if (!songNext) return;
  if (Date.now() - songNext.since > ANSWER) songNext = null; // whoever loads that preset now means something else
  else if (state.epoch !== songNext.epoch && state.preset === songNext.preset) setSong(songNext);
}

/** Go to the next song or the one before. Quick taps count from where those before them lead. */
function stepSong(by) {
  const now = placeInSet(songNext && isUnderWay() ? songNext : songNow);
  const song = by < 0 ? now?.before : now?.after;
  if (song) playSong(now.list, song);
}
$("set-back").onclick = () => stepSong(-1);
$("set-on").onclick = () => stepSong(1);
$("open-set").onclick = () => openList(songNow.list);
$("stop-set").onclick = () => {
  setSong(null);
  $("add-songs").focus({ preventScroll: true }); // as this button goes
};

/** The set list that is played from, if any can be now. */
const setOnLive = () => (offline || state.read_only || !songNow ? null : placeInSet(songNow));

/** Say on the Live page which song is on, and which comes next. */
function drawSet() {
  const now = setOnLive();
  $("set-now").hidden = !now;
  if (!now) return;
  const { list: { songs, name }, at, before, after, isGone } = now;
  // Somebody can step to another preset with a foot. Which song that is for, nobody can know.
  const isElsewhere = !isGone && songs[at].preset !== state.preset;
  const where = isElsewhere ? ` is on ${asOnPedal(presets[songs[at].preset].label)}` : "";
  write("set-song", isGone ? `${songNow.gone.name}: removed from ${name}`
    : `${at + 1} of ${songs.length}${where}: ${songInWords(songs[at])}`);
  write("set-next", after ? `Next: ${songInWords(after)}` : isGone ? "No more songs after it" : `Last song of ${name}`);
  // At either end, an arrow can no longer be used. What the keyboard was on must not get lost with it.
  const isAtEnd = (!before && document.activeElement === $("set-back"))
    || (!after && document.activeElement === $("set-on"));
  $("set-back").disabled = !before;
  $("set-on").disabled = !after;
  if (isAtEnd) $("open-set").focus({ preventScroll: true });
  $("set-back").ariaLabel = before ? `Previous song: ${songInWords(before)}` : "Previous song";
  $("set-on").ariaLabel = after ? `Next song: ${songInWords(after)}` : "Next song";
}

/* ---------- Changing ---------- */

/** Ask what to call a new list, or one that is there. */
function askForName(list) {
  $("name-setlist-title").textContent = list ? `Rename ${list.name}` : "New set list";
  $("setlist-name").value = list?.name ?? "";
  $("confirm-name-setlist").textContent = list ? "Rename" : "Create";
  $("name-setlist-form").onsubmit = (event) => {
    event.preventDefault();
    if (isHeld()) return;
    $("name-setlist").close();
    const name = $("setlist-name").value.trim();
    if (name === list?.name) return;
    if (!list) newList = name;
    const again = () => $("name-setlist").showModal();
    send(list ? { type: "rename_setlist", id: list.id, name } : { type: "add_setlist", name }, again);
  };
  $("name-setlist").showModal();
}
$("new-setlist").onclick = () => askForName(null);
$("rename-setlist").onclick = () => askForName(setlistOf(shownList));
$("cancel-name-setlist").onclick = () => $("name-setlist").close();

/** Ask before something goes. */
function askToTakeOut(title, text, button, go) {
  $("take-out-title").textContent = title;
  $("take-out-text").textContent = text;
  $("confirm-take-out").textContent = button;
  $("confirm-take-out").onclick = () => {
    $("take-out").close();
    go();
  };
  $("take-out").showModal();
}
$("cancel-take-out").onclick = () => $("take-out").close();
$("delete-setlist").onclick = () => {
  const { id, name } = setlistOf(shownList);
  const text = "This deletes it on every phone. The presets in it stay as they are.";
  askToTakeOut(`Delete ${name}?`, text, "Delete", () => {
    if (send({ type: "delete_setlist", id })) openPage("setlists");
  });
};

/** Offer the presets for a song, by slot. */
function listForSong(select, chosen) {
  select.replaceChildren(...presetOptions(chosen));
  select.value = chosen;
}

$("add-songs").onclick = () => {
  listForSong($("new-song-preset"), state.preset);
  $("new-song-name").value = "";
  write("add-song-status", "");
  $("add-song").showModal();
};
$("close-add-song").onclick = () => $("add-song").close();
// It stays open, as a list has many songs.
$("add-song-form").onsubmit = (event) => {
  event.preventDefault();
  const [preset, name] = [Number($("new-song-preset").value), $("new-song-name").value.trim()];
  if (!send({ type: "add_song", setlist: shownList, name, preset })) return;
  write("add-song-status", `Added ${songInWords({ name, preset })}.`);
  $("new-song-name").value = "";
};

/** Offer what can be done with a song. */
function openSong(list, song) {
  const title = songInWords(song);
  const place = list.songs.indexOf(song);
  $("song-title").textContent = title;
  $("song-name").value = song.name;
  listForSong($("song-preset"), song.preset);
  $("song-place").replaceChildren(...list.songs.map((_, at) => element("option", { value: at, textContent: at + 1 })));
  $("song-place").value = place;
  const which = { setlist: list.id, song: song.id };
  $("song-form").onsubmit = (event) => {
    event.preventDefault();
    $("song").close();
    const [name, preset] = [$("song-name").value.trim(), Number($("song-preset").value)];
    // What was not changed here may have been elsewhere meanwhile, such as by moving the preset.
    const now = setlistOf(list.id)?.songs.find(({ id }) => id === song.id) ?? song;
    const wish = {
      name: name === song.name ? now.name : name, preset: preset === song.preset ? now.preset : preset,
    };
    if (wish.name !== now.name || wish.preset !== now.preset) send({ type: "change_song", ...which, ...wish });
    const to = Number($("song-place").value);
    if (to !== place) send({ type: "move_song", ...which, to });
  };
  $("remove-song").onclick = () => {
    $("song").close();
    const text = `This removes it from ${list.name} on every phone. Its preset stays as it is.`;
    askToTakeOut(`Remove ${title}?`, text, "Remove",
      () => send({ type: "remove_song", ...which }));
  };
  $("song").showModal();
}
$("close-song").onclick = () => $("song").close();
