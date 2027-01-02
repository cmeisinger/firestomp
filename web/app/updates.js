/* A new version of the app, the passcode, and news from the server and commands to it. */

let build = null; // what the server ran when this page was loaded
let left = null; // where the app was when the connection was lost
let refreshTimer = 0;

/** How long after leaving it somebody still wants to be back in the same place, in milliseconds. */
const STILL_THERE = 60_000;

/** Where somebody is, to bring them back there. */
const placeNow = () => ({
  page: pageNow(), scrolled: scrollY, at: Date.now(), cards: [...open], openIn, isEditing,
});

/** Load the app again if the server has another version now, as the old one may not fit it. */
async function checkBuild() {
  const now = await fetch("/build").then((response) => (response.ok ? response.text() : null), () => null);
  if (!now) return;
  build ??= now;
  write("build", build);
  if (now !== build) refresh();
}

/** Whether loading the app again would take something out of somebody's hands. */
// An unanswered question about offline changes is asked again, and then sends to the server that there is now.
const isAtWork = () => Boolean(offline || carried || saving || looking || isAdding || pageNow() === "remote"
  || document.querySelector("dialog[open]:not(#ask-sending), .slider.moving, input:focus"));

/** Load the app again, as soon as nobody minds, and remember where it was. */
function refresh() {
  clearTimeout(refreshTimer);
  if (isAtWork()) {
    refreshTimer = setTimeout(refresh, 1000);
    return;
  }
  const place = started ? placeNow() : left;
  try { sessionStorage.setItem("place", JSON.stringify(place)); } catch { /* then it begins at the start */ }
  location.reload();
}

/** Where the app was before it loaded itself again. It is only told once, so that nothing can go round in circles. */
function takePlace() {
  try {
    const place = JSON.parse(sessionStorage.getItem("place"));
    sessionStorage.removeItem("place");
    return place;
  } catch {
    return null;
  }
}
let place = takePlace();

/** Go back there once the pedal is, too, or to where the app was before a short loss of the connection. */
function goBack() {
  const isUpdated = Boolean(place);
  if (!(place ?? left) || offline || !isConnected()) return;
  const { page, scrolled, at, cards, openIn: preset, isEditing: wasEditing } = place ?? left;
  place = left = null;
  if (started || Date.now() - at > STILL_THERE) {
    drawStart(); // it stays there, and may have something to ask
    return;
  }
  history.replaceState(null, "", `#${page}`);
  if (preset === state.preset) for (const id of cards) open.add(id);
  isEditing = wasEditing;
  draw();
  toApp();
  scrollTo(0, scrolled);
  // A finger may be on its way to a button of the start page.
  document.body.inert = true;
  setTimeout(() => { document.body.inert = false; }, 500);
  if (isUpdated) say("The app was updated.", true);
}
checkBuild();

/** Show a form for the passcode where the start page was. */
function askPasscode() {
  if ($("sign-in") || offline) return;
  const input = element("input", {
    inputMode: "numeric", autocomplete: "off", maxLength: 20, ariaLabel: "Passcode",
  });
  const problem = element("p", { role: "status" });
  const button = element("button", { textContent: "Connect" });
  const form = element("form", { id: "sign-in", className: "sign-in" },
    element("h1", { textContent: "Passcode" }),
    element("p", { textContent: "It is in the file passcode.txt on the server." }),
    input, button, problem);
  form.onsubmit = async (event) => {
    event.preventDefault();
    button.disabled = true;
    try {
      const response = await fetch("/passcode", { method: "POST", body: input.value });
      if (response.ok) {
        form.remove();
        retry = 0;
        connect();
        loadModels();
        loadPhotos();
        loadPlaceholder();
        return;
      }
      problem.textContent = "That is not the passcode.";
      input.select();
    } catch {
      problem.textContent = "The server did not answer. Try again.";
    }
    button.disabled = false;
  };
  document.body.append(form);
  toStart(); // with this in its place
}

/**
 * Whether nothing can be sent for now, as the server is silent, and say so. What was asked before may still be
 * answered. So whoever notes what it waits for asks this first, and leaves those notes alone.
 */
function isHeld() {
  if (offline || socket?.readyState !== WebSocket.OPEN || !isLate()) return false;
  say("The server is not answering right now, so this was not done. Try again.");
  placeMessage();
  return true;
}

/** What is still wanted if the server only hears it later. */
const LATE_IS_FINE = ["stop_recording", "pause_track"];

/**
 * Pass a command on to the pedal, or to the pretend one while offline. Says whether it could, also to people.
 * `again` brings the question back that somebody typed it in, if it is refused or cannot be sent.
 */
function send(command, again = null) {
  const isLookup = command.type.startsWith("read_"); // for what the app only looks up
  if (!isLookup && !LATE_IS_FINE.includes(command.type) && isHeld()) {
    if (state) draw();
    again?.();
    placeMessage(); // on top of the question
    return false;
  }
  if (again || offline) named = again && { again, request: commands += 1 };
  if (offline) return pretend(command);
  if (socket?.readyState === WebSocket.OPEN) {
    if (command.discard && state.edited && state.backups) {
      dropping = { epoch: state.epoch, count: state.backups.dropped };
    }
    socket.send(JSON.stringify(again ? { ...command, request: commands } : command));
    return true;
  }
  forgetAnswers(false);
  if (state) draw();
  if (!isLookup) say("There is no connection right now, so nothing was changed. Try again.");
  named = null;
  again?.(); // only the question of this command, not of an earlier one
  placeMessage(); // on top of the question
  return false;
}

/** Stop waiting for what the server has not answered: with another connection, it never will. */
function forgetAnswers(wasSent = true) {
  if (saving && state && wasSent) unsureSave = state.preset;
  saving = bringing = leaving = false;
  noted = forgotten = null;
  offerToStop();
  goOn = savedAs = dropping = null;
  stepping = awaited = toShow = requested = toPlay = steps = swapping = wantedVersion = surprise = null;
  newList = null;
  // The pedal may have been asked before the line was lost, so the song can still come.
  if (songNext) songNext.isUnsure = true;
}

/** Send an edit to the preset that is on screen now. */
function edit(command) {
  send({ ...command, epoch: state.epoch });
}

setInterval(() => {
  const silence = document.hidden ? 0 : Date.now() - lastHeard;
  if (silence > SILENCE) {
    setOnline(false);
    connect();
  } else if ($("link").hidden === (silence > QUIET)) drawConnection();
}, 500);

// iOS suspends the page when the phone locks, and the socket rarely survives.
document.addEventListener("visibilitychange", () => {
  keepAwake();
  tune();
  const isDead = socket?.readyState !== WebSocket.OPEN || Date.now() - lastHeard > SILENCE;
  if (!document.hidden && isDead) {
    retry = 0;
    stopWaiting(); // the time asleep does not count
    setOnline(false);
    connect();
  } else if (!document.hidden) {
    lastHeard = Date.now(); // nor does it here, and the server gets a moment to be heard again
  }
});

/** Take in what the server says. While offline it is only kept for later. */
function receive(message) {
  if (message.type === "tick") keepAwake(); // in case the phone refused before
  if (message.type in heard) heard[message.type] = message;
  if (message.type === "state") {
    retry = 0;
    $("sign-in")?.remove();
    $("start").hidden = started;
    setOnline(true);
    checkConnection();
  }
  if (!offline) show(message);
  if (message.type === "state") followBackups(message.backups?.latest);
  if (message.type === "state") goBack();
}

/** Draw what a message brings, from the server or the pretend pedal. */
function show(message) {
  switch (message.type) {
    case "presets":
      presets = message.presets;
      named = null;
      if (state) {
        drawName();
        drawStage();
        if ($("save-as").open) fillSaveAs();
        drawTracks(); // some say which preset they are for
        drawSetlists();
      }
      if (onPresets()) drawPresetList();
      break;
    case "favorites":
      favorites = new Set(message.presets);
      if (state) drawStage();
      if (onPresets()) drawPresetList();
      break;
    case "notes":
      notes = message.notes;
      if (offline) named = null; // it was taken. The server's can be news of what somebody else wrote
      if (state) drawNote();
      break;
    case "kept_blocks":
      takeKept(message.blocks);
      break;
    case "setlists":
      takeSetlists(message.setlists);
      break;
    case "tracks":
      tracks = message;
      drawTracks();
      break;
    case "player":
      player = { ...message, since: performance.now() };
      drawTracks();
      drawIdeas();
      break;
    case "ideas":
      takeIdeas(message);
      break;
    case "recorder":
      takeRecorder(message);
      break;
    case "state": {
      const wasNumbered = isNumbered();
      state = message;
      draw();
      askAfterAll();
      sayWhetherSaved();
      goOnStepping();
      playAwaited();
      arriveAtSong();
      if (isNumbered() !== wasNumbered) {
        if (onPresets()) drawPresetList();
        drawSetlists();
      }
      break;
    }
    case "error":
      saving = false;
      goOn = forgotten = stepping = savedAs = wantedVersion = dropping = waitingFor = surprise = null;
      bringing = leaving = false;
      noted = null;
      awaited = toShow = toPlay = askedAt = steps = songNext = newList = null;
      write("add-song-status", "");
      if (carried?.dropped) stopCarrying();
      if (offline || (message.request && message.request === named?.request)) nameAgain();
      say(swapping ? notSwapped(message.message) : message.message);
      if (state) draw(); // put back anything shown ahead of the pedal
      break;
  }
}
