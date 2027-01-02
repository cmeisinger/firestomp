/* The Updates page: newer versions of this app, and whether the installed files are as they should be. */

let updatesTimer = 0;
let updatesAsked = 0; // counts the questions, as an earlier one can be answered last
let looked = 0; // how often the settings page has asked, while it is open
let installing = null; // the version that somebody just asked for, until the server says how it goes
let installingSince = 0;
let notBegun = null; // the one that the Pi did not begin to install
const TOO_LATE = 60_000; // The Pi begins within seconds
let checkedAt = 0; // when the last check was
let isChecking = false; // somebody waits for another one

/** Show which version this is, what is newer, and what the Pi is doing about it. */
async function openUpdates() {
  clearTimeout(updatesTimer);
  const turn = ++updatesAsked;
  const about = await ask("/update");
  if (turn !== updatesAsked || !["system", "updates"].includes(pageNow())) return;
  if (about) drawUpdates(about);
  // Soon after the settings are opened, the server has looked for a newer version.
  looked = pageNow() === "system" ? looked + 1 : 0;
  if (pageNow() === "updates" || (!about?.newest && looked < 3)) updatesTimer = setTimeout(openUpdates, 3000);
}

/** All that the server knows about versions. */
function drawUpdates({ version, build: commit, newest, can_install: canInstall, can_check: canCheck, work, check }) {
  write("version-now", `You have version ${version}, build ${commit}.`);
  const isNews = Boolean(newest?.is_newer);
  write("update-summary", isNews ? `Version ${newest.version} is available.`
    : "Newer versions of this app, and a check of its files.");
  if (work?.state && [installing, notBegun].includes(work.version)) installing = notBegun = null;
  else if (installing && Date.now() - installingSince > TOO_LATE) {
    notBegun = installing;
    installing = null;
  }
  const isWorking = Boolean(installing) || work?.state === "working";
  const going = installing ?? work?.version;
  if (isWorking) {
    write("update-status", `Installing version ${going}. That takes a minute or two. The app comes back by itself.`);
  } else if (notBegun) {
    write("update-status", `The Pi did not begin to install version ${notBegun}. Updates from the app may be switched`
      + " off on the Pi. Installing a version by hand switches them on again.");
  } else if (work?.words) write("update-status", work.words);
  else if (isNews) write("update-status", "");
  else if (work?.state === "done" && work.version === version) {
    write("update-status", `Version ${version} is installed.`);
  } else if (newest) write("update-status", "That is the newest version.");
  $("update-offer").hidden = !isNews || isWorking;
  $("look-for-update").disabled = isWorking;
  if (isNews) {
    write("offer-title", `Version ${newest.version}`);
    write("offer-notes", plain(newest.notes));
    $("install-update").hidden = !canInstall;
    $("install-update").onclick = () => askToInstall(newest.version, version);
  }
  $("offer-link").hidden = !newest;
  if (newest) {
    $("offer-page").href = newest.page;
    write("offer-page", `Read about version ${newest.version} on GitHub`);
  }
  $("installation").hidden = !canCheck;
  // One built between releases can be newer than the newest release, which then is no repair for it.
  const isRepair = canInstall && !isWorking && (isNews || newest?.version === version);
  // What was found before the last installation says nothing about these files.
  const isOld = work?.state === "done" && work.at > check?.at;
  drawCheck(isOld ? null : check, isRepair ? newest.version : null, version);
  if (isOld && !isChecking) {
    write("check-status", `Not checked since version ${work.version} was installed.`);
    $("check-list").replaceChildren();
  }
}

/** The lines of a text, each with those that go on with it. A point, a heading and an empty line begin anew. */
function wholeLines(text) {
  const lines = [];
  for (const line of text.split(/\r?\n/)) {
    const before = lines.at(-1);
    const isNew = !before || before.startsWith("#") || /^\s*(#|[-*] |\d+\. |$)/.test(line);
    if (isNew) lines.push(line);
    else lines[lines.length - 1] = `${before} ${line.trim()}`;
  }
  return lines.join("\n");
}

/** What is new, without the signs that make headings and links on GitHub, and without line breaks inside a sentence. */
const plain = (notes) => wholeLines(notes).replace(/^#+\s*/gm, "").replace(/\*\*|`/g, "")
  .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1").replace(/^[-*] /gm, "• ").trim();

/** What the last check of the files found, and the version that can be installed to repair it, if there is one. */
function drawCheck(check, repair, now) {
  const at = check?.at ?? 0;
  if (isChecking && at === checkedAt) return; // still at it
  isChecking = false;
  checkedAt = at;
  $("check-installation").disabled = false;
  $("repair").hidden = true;
  if (!check) return;
  const { version, files, changed, missing, unknown, rights, published } = check;
  const found = [
    ...changed.map((name) => `Changed: ${name}`), ...missing.map((name) => `Missing: ${name}`),
    ...unknown.map((name) => `Not from Firewalker: ${name}`),
    ...rights.map((name) => `Others could change it: ${name}`),
  ];
  const list = {
    same: " The list of checksums is the published one.",
    other: " The list of checksums is not the published one, as with a version built between releases.",
    none: " No list was published for this version to compare with.",
    unknown: " The published list of checksums could not be looked up.",
  }[published] ?? "";
  if (!version) write("check-status", "There is no list of what was installed. Install the app again, then check.");
  else if (!found.length) {
    write("check-status", `${when(check.at)}: all ${files} files are as they were installed.${list}`);
  } else {
    const what = found.length === 1 ? "1 thing is" : `${found.length} things are`;
    write("check-status", `${when(check.at)}: ${what} not as installed.${list}`);
  }
  const most = 20; // enough to see what is wrong
  const more = found.length > most ? [`And ${found.length - most} more`] : [];
  $("check-list").replaceChildren(...[...found.slice(0, most), ...more].map((text) => element("li", {}, text)));
  $("repair").hidden = !repair || !found.length;
  write("repair", repair === now ? `Install version ${repair} again` : `Repair by installing version ${repair}`);
  $("repair").onclick = () => askToInstall(repair, now);
}

/** Say what an update does, before it does it. */
function askToInstall(version, now) {
  $("confirm-update-title").textContent = version === now ? `Install version ${version} again?`
    : `Install version ${version}?`;
  $("confirm-update-text").textContent = "The app is gone for a minute or two, for everybody who uses it. Your presets"
    + ` and settings stay. If it does not start, ${version === now ? "it says so here" : `version ${now} comes back`}.`
    + (state?.edited ? " Your unsaved changes to the preset that is playing may be lost. Save them first." : "");
  $("yes-update").onclick = async () => {
    $("confirm-update").close();
    if (await tellUpdates({ to: "install", version })) {
      installing = version;
      installingSince = Date.now();
      notBegun = null;
      write("update-status", `Installing version ${version}…`);
      $("update-offer").hidden = true;
      $("repair").hidden = true;
    }
  };
  $("confirm-update").showModal();
}
$("no-update").onclick = () => $("confirm-update").close();

$("look-for-update").onclick = async () => {
  $("look-for-update").disabled = true;
  write("update-status", "Looking on GitHub…");
  const isDone = await tellUpdates({ to: "look" });
  $("look-for-update").disabled = false;
  write("update-status", "");
  if (isDone) openUpdates();
};

$("check-installation").onclick = async () => {
  if (!await tellUpdates({ to: "check" })) return;
  isChecking = true;
  $("check-installation").disabled = true;
  $("check-list").replaceChildren();
  write("check-status", "Checking…");
};

/** Ask the server for something. Says whether it does it. */
async function tellUpdates(wish) {
  const headers = { "Content-Type": "application/json" };
  try {
    const answer = await fetch("/update", { method: "POST", headers, body: JSON.stringify(wish) });
    if (answer.ok) return true;
    say((await answer.json()).problem);
  } catch {
    say("The server did not answer. Try again.");
  }
  return false;
}
