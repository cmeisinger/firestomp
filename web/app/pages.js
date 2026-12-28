/* Which page is showing, and going from one to another. */

const UNDER_SYSTEM = ["backups", "remote", "files", "settings", "preferences", "responses", "look", "colors",
  "firmware", "updates", "wifi", "usage"];
/** Where to find what had a page of its own, for old bookmarks. */
const MOVED = { "#export": "files", "#import": "files" };
const PAGES = ["sound", "presets", "gear", "tracks", "tuner", "system", ...UNDER_SYSTEM];
const pageNow = () => MOVED[location.hash] ?? PAGES.find((page) => location.hash === `#${page}`) ?? "sound";
const onPresets = () => pageNow() === "presets";

/** Start on the Live page, whichever one the address remembers. Losing the
 *  connection does not do this, so that people come back to where they were. */
function soundFirst() {
  history.replaceState(null, "", "#sound");
}
soundFirst();

let shownPage = null; // the last one, to know which way the next one lies

/** The address says which page is open, so going back works. */
function showPage() {
  const [last, now] = [shownPage, pageNow()].map((page) => PAGES.indexOf(page));
  $("app").dataset.way = last < 0 ? "in" : now < last ? "back" : "on";
  shownPage = pageNow();
  for (const page of PAGES) $(page).hidden = page !== pageNow();
  const tab = UNDER_SYSTEM.includes(pageNow()) ? "system" : pageNow();
  for (const link of $("tabs").querySelectorAll("a")) {
    link.ariaCurrent = link.id === `tab-${tab}` ? "page" : null;
  }
  if (onPresets()) {
    $("search").value = "";
    chooseDeleted(false);
    chooseMoved(false);
    moveAsked = null;
    drawMoving();
    drawPresetList();
    $("preset-list").querySelector("[aria-current]")?.scrollIntoView({ block: "center" });
  } else {
    toShow = null; // there already, or somewhere else on purpose
    scrollTo(0, 0);
  }
  if (pageNow() === "backups") loadBackups();
  if (pageNow() === "files") listSlots($("export-preset"), state?.preset);
  if (["settings", "preferences"].includes(pageNow())) openSettings();
  if (pageNow() === "firmware" && state) drawFirmware();
  if (["system", "updates"].includes(pageNow())) {
    looked = 0;
    openUpdates();
  }
  if (pageNow() === "wifi") {
    write("wifi-status", "");
    openWifi();
  }
  if (pageNow() === "usage") {
    write("usage-status", "");
    openUsage();
    openResources();
  }
  if (pageNow() === "tracks") drawTracks();
  else if (!isAdding) write("tracks-status", "");
  if (pageNow() === "remote") openRemote();
  else $("key-secret").value = ""; // nobody else should find it there
  if (pageNow() === "responses" && !offline) send({ type: "read_responses" });
  keepAwake();
  tune();
  const heading = $(shownPage).querySelector("h1"); // the Live page has a button in that place
  document.title = heading ? `${heading.textContent} – Firewalker` : "Firewalker";
  // What was tapped may be on the page that has gone. Those who go by keyboard or by ear then start at the top.
  if (last >= 0 && last !== now && !document.activeElement.closest("#tabs")) {
    if (heading) heading.tabIndex = -1;
    (heading ?? $("open-presets")).focus({ preventScroll: true });
  }
}
addEventListener("hashchange", showPage); // going back, or an address typed in

/** Open a page. Setting `location.hash` or following a link would do, but Safari on
 *  an iPhone (seen with 27.2) then loads the whole app again, a moment later. */
function openPage(page) {
  if (page === pageNow()) return;
  history.pushState(null, "", `#${page}`);
  showPage();
}

/** The same for every link to a page. One opened in a new tab is the browser's business. */
document.addEventListener("click", (event) => {
  const link = event.target.closest('a[href^="#"]');
  if (!link || event.ctrlKey || event.metaKey || event.shiftKey) return;
  event.preventDefault();
  openPage(link.hash.slice(1));
});
$("open-presets").onclick = () => openPage("presets");
