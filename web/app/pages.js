/* Which page is showing, and going from one to another. */

const UNDER_SYSTEM = ["backups", "remote", "files", "settings", "preferences", "responses", "look", "colors",
  "shortcuts", "firmware", "updates", "wifi", "usage"];
/** Where to find what had a page of its own, for old bookmarks. */
const MOVED = { "#export": "files", "#import": "files" };
const PAGES = ["sound", "presets", "tracks", "tuner", "ideas", "s3-ideas", "setlists", "setlist", "gear", "system",
  ...UNDER_SYSTEM];
/** The pages that are opened from another one in the menu, other than Settings. */
const UNDER_OTHERS = { setlist: "setlists", "s3-ideas": "ideas" };
const pageNow = () => MOVED[location.hash] ?? PAGES.find((page) => location.hash === `#${page}`) ?? "sound";
const onPresets = () => pageNow() === "presets";

/** Start on the Live page, whichever one the address remembers. Losing the
 *  connection does not do this, so that people come back to where they were. */
function soundFirst() {
  history.replaceState(null, "", "#sound");
}
soundFirst();

/** Nothing on the page can be used without a connection, or behind the menu. */
function holdPage() {
  $("app").inert = (!isOnline && !offline) || !$("menu").hidden;
  $("app").classList.toggle("late", isLate());
  $("offline").inert = !$("menu").hidden; // that is over it
}

/** Say how much of the screen the phone's keyboard covers, so that questions stay above it. Not while somebody has
 *  zoomed in, as what is out of sight then is so on purpose. */
function leaveRoom() {
  const { height, offsetTop, scale } = visualViewport;
  const isWhole = scale < 1.01;
  const above = isWhole ? Math.max(0, offsetTop) : 0;
  const below = isWhole ? Math.max(0, document.documentElement.clientHeight - height - offsetTop) : 0;
  document.documentElement.style.setProperty("--above", `${above}px`);
  document.documentElement.style.setProperty("--keyboard", `${below}px`);
}
for (const change of ["resize", "scroll"]) visualViewport.addEventListener(change, leaveRoom);

/** Open or close the menu. The bar can be used meanwhile. */
function showMenu(isOpen) {
  if ($("menu").hidden === !isOpen) return;
  $("menu").hidden = $("menu-back").hidden = !isOpen;
  $("open-menu").ariaExpanded = String(isOpen);
  holdPage();
  // Those who go by keyboard or by ear are in it at once. Whoever tapped sees no frame around the first one.
  const shown = [...$("menu").querySelectorAll("a")].filter((item) => item.checkVisibility());
  (shown.find((item) => item.ariaCurrent) ?? shown[0])?.focus({ focusVisible: false });
}

/** Close the menu and stay on the page. The keyboard is then where it was before. */
function leaveMenu() {
  if ($("menu").hidden) return;
  showMenu(false);
  $("open-menu").focus();
}
$("open-menu").onclick = () => ($("menu").hidden ? showMenu(true) : leaveMenu());
$("menu-back").onclick = leaveMenu;
addEventListener("keydown", ({ key }) => {
  if (key === "Escape" && !document.querySelector("dialog[open]")) leaveMenu(); // one thing at a time
});

/** Mark the page in the bar and in the menu that this one belongs to. */
function drawMenu() {
  const page = pageNow();
  const above = UNDER_SYSTEM.includes(page) ? "system" : UNDER_OTHERS[page] ?? page;
  const links = [...$("bar-pages").children, ...$("menu").children];
  for (const link of links) link.ariaCurrent = link.hash === `#${above}` ? "page" : null;
}

let shownPage = null; // the last one, to know which way the next one lies

/** The address says which page is open, so going back works. */
function showPage() {
  const [last, now] = [shownPage, pageNow()].map((page) => PAGES.indexOf(page));
  $("app").dataset.way = last < 0 ? "in" : now < last ? "back" : "on";
  shownPage = pageNow();
  for (const page of PAGES) $(page).hidden = page !== pageNow();
  showMenu(false);
  drawMenu();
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
  drawIdeas();
  if (pageNow() === "ideas") openIdeas();
  if (pageNow() === "s3-ideas") openS3Ideas();
  drawSetlists();
  if (pageNow() === "remote") openRemote();
  else $("key-secret").value = ""; // nobody else should find it there
  if (pageNow() === "responses" && !offline) send({ type: "read_responses" });
  keepAwake();
  tune();
  const heading = $(shownPage).querySelector("h1"); // the Live page has a button in that place
  document.title = heading ? `${heading.textContent} – Firewalker` : "Firewalker";
  // What was tapped may be on the page that has gone. Those who go by keyboard or by ear then start at the top.
  if (last >= 0 && last !== now && !document.activeElement.closest("#bottom-bar")) {
    if (heading) heading.tabIndex = -1;
    (heading ?? $("open-presets")).focus({ preventScroll: true });
  }
}
// Going back, or an address typed in.
addEventListener("hashchange", () => {
  const sheet = document.activeElement.closest("dialog[open]") ?? [...document.querySelectorAll("dialog[open]")].at(-1);
  if (!sheet || !shownPage) return showPage();
  // Going back closes what is on top of the page, and the page stays.
  history.pushState(null, "", `#${shownPage}`);
  if (sheet.dispatchEvent(new Event("cancel", { cancelable: true }))) sheet.close();
});

/** Open a page. Setting `location.hash` or following a link would do, but Safari on
 *  an iPhone (seen with 27.2) then loads the whole app again, a moment later. */
function openPage(page) {
  if (page === pageNow()) {
    leaveMenu();
    return;
  }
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
