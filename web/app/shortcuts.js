/* Which pages are in the bar at the bottom, and the page to choose them. */

/** More do not fit on a narrow phone. */
const MOST_SHORTCUTS = 4;
const FIRST_SHORTCUTS = ["sound", "presets", "tuner", "ideas"];

/** The pages that somebody chose. One of them may not be in the menu, now or any more. */
let shortcuts = recall("shortcuts")?.split(",") ?? FIRST_SHORTCUTS;

/** Every page of the menu that can be opened, and its name. Gear is not there without Line 6's files. */
function inMenu() {
  const links = [...$("menu").children].filter((link) => !link.hidden);
  return links.map(({ hash, textContent: name }) => ({ page: hash.slice(1), name }));
}

/** What is in the bar, in the order of the menu. */
const inBar = () => inMenu().filter(({ page }) => shortcuts.includes(page)).slice(0, MOST_SHORTCUTS);

/** Put these in place of what is there. The keyboard stays where it was, if that is still one of them. */
function refill(id, all) {
  const focused = document.activeElement?.id;
  $(id).replaceChildren(...all);
  all.find((one) => one.id === focused)?.focus();
}

/** Put the shortcuts into the bar, and say in Settings which they are. */
function drawBar() {
  const all = inBar();
  const link = ({ page, name }) => element("a", { id: `bar-${page}`, href: `#${page}`, textContent: name });
  refill("bar-pages", all.map(link));
  $("bar-pages").hidden = all.length === 0;
  write("shortcuts-summary", all.map(({ name }) => name).join(", ") || "None");
  drawShortcuts();
  drawMenu();
}

/** The list to choose from. With as many as fit, the others wait until one of these is off. The page always says so,
 *  as rows that move for a sentence would do that under a finger. */
function drawShortcuts() {
  const pages = inBar().map(({ page }) => page);
  const isFull = pages.length >= MOST_SHORTCUTS;
  const rows = inMenu().map(({ page, name }) => {
    const isOn = pages.includes(page);
    return element("button", { id: `shortcut-${page}`, type: "button", role: "switch", className: "option-row",
      ariaChecked: String(isOn), ariaDisabled: String(isFull && !isOn),
      onclick: () => (isFull && !isOn ? say("Four are on. Switch one off first.") : switchShortcut(page)) }, name,
      element("span", { className: "on-off", textContent: isOn ? "On" : "Off", ariaHidden: "true" }));
  });
  refill("shortcut-list", rows);
}

/** Take a page into the bar, or out of it. One that is not in the menu now goes if there would be too many. */
function switchShortcut(page) {
  if (shortcuts.includes(page)) shortcuts = shortcuts.filter((one) => one !== page);
  else if (shortcuts.length < MOST_SHORTCUTS) shortcuts = [...shortcuts, page];
  else shortcuts = [...inBar().map((one) => one.page), page];
  remember("shortcuts", shortcuts.join(","));
  drawBar();
}
drawBar(); // and again once it is known whether there is any gear
