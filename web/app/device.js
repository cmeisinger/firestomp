/* The pages for the pedal's own settings, and how slots are numbered. */

/* ---------- Device settings ---------- */

let settings = null; // what there is to set, once fetched

/** Look up how the pedal is set up. Its own menu may have been used meanwhile. */
async function openSettings() {
  if (!offline) send({ type: "read_settings" });
  settings ??= await ask("/settings");
  for (const page of ["settings", "preferences"]) {
    $(`${page}-list`).replaceChildren(...(settings ?? []).filter((s) => s.page === page).map(settingRow));
  }
  if (state) drawSettings();
}

/** A menu for one setting. */
function settingRow({ id, name, note, choices: named }) {
  const select = element("select", {
    className: "search",
    onchange: () => send({ type: "set_setting", setting: id, value: Number(select.value) }),
  }, ...byName(named).map((choice) => element("option", choice)));
  select.dataset.setting = id;
  return element("label", {}, name, element("span", { className: "what", textContent: note }), select);
}

/** Show where each setting stands. Those the pedal does not have are left out. */
function drawSettings() {
  const { settings: now, backups, read_only: isLocked } = state;
  const hasAny = Object.keys(now).length > 0;
  const isBusy = Boolean(backups) && backups.restoring !== null;
  for (const select of document.querySelectorAll("[data-setting]")) {
    const value = now[select.dataset.setting];
    select.closest("label").hidden = value === undefined;
    select.value = value;
    select.disabled = isLocked || isBusy;
  }
  let words = "These belong to the pedal, not to a preset. A change counts at once, for every preset.";
  if (offline) words = "The pedal keeps these. Connect to it to see them.";
  else if (!hasAny) words = "The pedal did not say how it is set up. Open this page again.";
  else if (!settings) words = "The settings could not be loaded. Open this page again.";
  else if (isLocked) words = "This server only looks at the pedal, so nothing can be changed here.";
  write("settings-status", words);
}

$("stereo-side").value = recall("stereo-side") ?? "left";
$("stereo-side").onchange = () => remember("stereo-side", $("stereo-side").value);

/* ---------- Slot labels ---------- */

/** The number that some people set the pedal to show instead of 01A. */
const isNumbered = () => state?.settings[27] === 1;

/** Words with preset slots called as the pedal's screen calls them now. */
const asOnPedal = (words) => (isNumbered() ? words.replace(/\b(\d\d)([A-D])\b/g, (_, bank, letter) =>
  String((bank - 1) * 4 + "ABCD".indexOf(letter)).padStart(3, "0")) : words);
