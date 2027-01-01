/* Keeping the screen on, the live connection to the server, and what the start page says about it. */

/* ---------- The screen ---------- */

let awake = null; // what keeps the screen on, while it does
let isAsking = false;
const wantsAwake = () => recall("stay-awake") !== "no";

const PLAYED_ON = ["sound", "tracks", "tuner"]; // the pages for both hands on the guitar

/** Keep the screen on while somebody plays: on one of those pages, with the pedal there. Also while songs or
 *  offline changes go to the server, as a phone that sleeps stops that. */
async function keepAwake() {
  // Offline changes are sent from the start page.
  const isBusy = () => isSending || (started && (PLAYED_ON.includes(pageNow()) || isAdding));
  const isWanted = () => wantsAwake() && isBusy() && isConnected() && !offline && !document.hidden;
  if (!isWanted()) {
    awake?.release();
    awake = null;
    return;
  }
  // Phones only have this on an encrypted connection. They let go of it whenever the app is out of sight.
  if (!navigator.wakeLock || isAsking || (awake && !awake.released)) return;
  isAsking = true;
  try {
    awake = await navigator.wakeLock.request("screen");
  } catch { /* such as with a low battery. The next news from the pedal tries again. */ }
  isAsking = false;
  if (!isWanted()) keepAwake();
}

/** Show whether the screen stays on. */
function drawAwake() {
  const isOn = Boolean(navigator.wakeLock) && wantsAwake();
  $("stay-awake").ariaChecked = String(isOn);
  $("stay-awake").disabled = !navigator.wakeLock;
  $("awake-state").textContent = isOn ? "On" : "Off";
  $("awake-summary").textContent = navigator.wakeLock
    ? "While the Live page, the tracks or the tuner are open and the pedal is connected."
    : "Only works at an address that starts with https.";
}
$("stay-awake").onclick = () => {
  remember("stay-awake", wantsAwake() ? "no" : "yes");
  drawAwake();
};
drawAwake();

/* ---------- Connection ---------- */

let socket = null;
let lastHeard = 0;
let retry = 0;
let retryTimer = 0;

/** Open the live connection, in place of the one there was. */
function connect() {
  clearTimeout(retryTimer);
  if (socket) {
    socket.onclose = socket.onmessage = socket.onopen = null;
    socket.close();
    forgetAnswers();
  }
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  socket = new WebSocket(`${scheme}://${location.host}/live`);
  lastHeard = Date.now();
  // The server may have been away, for an update or a restart.
  socket.onopen = () => {
    checkBuild();
    showUptime();
    askForDamage();
    askWhetherTaken();
    if (!placeholder) loadPlaceholder(); // the server was away when the page was opened
  };
  socket.onmessage = (event) => {
    lastHeard = Date.now();
    if (isLate()) drawConnection(); // first, as what follows may send something
    receive(JSON.parse(event.data));
  };
  socket.onclose = () => {
    forgetAnswers();
    setOnline(false);
    // A refusal looks the same as being out of reach, so ask which it was.
    // Without Line 6's files, the server has a page that asks for them in place of the app, and none of this.
    fetch("/models").then(({ status }) => ({ 401: askPasscode, 404: refresh })[status]?.(), () => {});
    retryTimer = setTimeout(connect, Math.min(500 * 2 ** retry++, 5000));
  };
}

/** A phone that just woke up needs a moment. Longer than this is a lost connection. */
const PATIENCE = 3000;
// The last of each from the server.
const heard = { presets: null, favorites: null, notes: null, setlists: null, tracks: null, player: null,
  ideas: null, recorder: null, state: null };
let isOnline = false;
let lostTimer = 0;
const WAY_BACK_LASTS = 15 * 60 * 1000;
let wayBack = recallWayBack(); // what to do if the phone loses the app while the Pi changes its Wi-Fi

/** Keep that, also if somebody loads the app again meanwhile. */
function keepWayBack(words) {
  wayBack = words;
  remember("way-back", words ? JSON.stringify({ words, since: Date.now() }) : "");
}
/** What was kept, unless it is so old that it is about another time. */
function recallWayBack() {
  const kept = recall("way-back");
  if (!kept) return null;
  try {
    const { words, since } = JSON.parse(kept);
    return Math.abs(Date.now() - since) < WAY_BACK_LASTS ? words : null;
  } catch {
    return null; // whatever stands there must not keep the app from starting
  }
}

/** Note whether the server is there. A short absence is not worth interrupting anyone for. */
function setOnline(online) {
  if (online && !isOnline) keepWayBack(null);
  isOnline = online;
  if (online) stopWaiting();
  else if (!lostTimer) {
    lostTimer = setTimeout(() => {
      stopWaiting();
      if (!document.hidden) checkConnection();
    }, PATIENCE);
  }
  drawConnection();
}

/** The server is back, or has been given up on. */
function stopWaiting() {
  clearTimeout(lostTimer);
  lostTimer = 0;
}

const isConnected = () => isOnline && !heard.state.problem;

/** Nothing on the other pages is true any more once the pedal is gone. */
function checkConnection() {
  if (!started || offline || isConnected()) return;
  // Somebody who had the pedal let go of wants the start page.
  left = isOnline && heard.state.released ? null : placeNow();
  toStart();
}

/** Whether the page says that the server is not heard. What is sent now could be carried out much later. */
const isLate = () => !$("link").hidden;

/** Show whether what is on screen is live, out of date, or a placeholder. */
function drawConnection() {
  const isQuiet = Date.now() - lastHeard > QUIET;
  $("link").hidden = (isOnline && !isQuiet) || !started || Boolean(offline); // the start page says so itself
  write("link", isOnline ? "Waiting for the server…" : "Reconnecting to the server…");
  holdPage();
  $("offline").hidden = !offline;
  write("offline-text", offlineInWords());
  drawStart();
  keepAwake();
  tune();
}

/* ---------- Start page ---------- */

let started = false; // each time the app is opened, the pedal comes first

/** The start page: is the pedal there? */
function drawStart() {
  if (started) return;
  const ready = isConnected();
  $("start").dataset.usb = ready ? "ready" : isOnline && heard.state.released ? "released" : "waiting";
  $("proceed").disabled = !ready;
  // Always there, so that the buttons below stay where a finger is about to land.
  $("switch-usb").disabled = !isOnline;
  write("switch-usb", ready ? "Disconnect" : "Reconnect");
  write("usb", connectionInWords(heard.state));
  drawOpenSending();
}

/** What the start page says, from what the pedal last said, if anything. */
function connectionInWords(pedal) {
  if (!isOnline && wayBack) return wayBack;
  if (!isOnline) return pedal ? "Lost the server. Reconnecting…" : "Connecting to the server…";
  if (pedal.problem) return pedal.problem;
  return pedal.simulated ? "Simulated pedal. No USB needed." : `Connected to the ${pedal.device}.`;
}

/** Such as `3 days, 4 hours`: the two largest units that say something. */
function lengthInWords(seconds) {
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  const parts = [["day", Math.floor(hours / 24)], ["hour", hours % 24], ["minute", minutes % 60]];
  const first = parts.findIndex(([, count]) => count > 0);
  if (first < 0) return "less than a minute";
  return parts.slice(first, first + 2).filter(([, count]) => count > 0)
    .map(([unit, count]) => `${count} ${unit}${count === 1 ? "" : "s"}`).join(", ");
}

/** Say on the start page how long the computer with the pedal has been on, if it knows. */
async function showUptime() {
  const seconds = await ask("/uptime");
  $("uptime").hidden = seconds === null;
  if (seconds !== null) write("uptime", `System up for ${lengthInWords(seconds)}`);
}

/** Leave the start page for the one the address names. */
function toApp() {
  started = true;
  place = left = null;
  $("start").hidden = true;
  $("app").hidden = $("bottom-bar").hidden = false;
  drawConnection();
  showPage();
}
$("proceed").onclick = toApp;
$("switch-usb").onclick = () => send({ type: "set_connected", connected: !isConnected() });

/** Back to the start page, with nothing left open or half done. */
function toStart() {
  started = false;
  shownPage = null;
  stopCarrying();
  showMenu(false);
  for (const dialog of document.querySelectorAll("dialog[open]")) dialog.close();
  $("app").hidden = $("bottom-bar").hidden = true;
  $("start").hidden = Boolean($("sign-in"));
  drawConnection();
  showUptime();
  scrollTo(0, 0);
}
