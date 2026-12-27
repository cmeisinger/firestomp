/* The Look page: colors, how the Live page looks, and whose names gear goes by. */

/* ---------- Colors ---------- */

const palettes = [...document.querySelectorAll("#palettes button")];

/** Show the app in one of the palettes. The colors themselves are in app.css. */
function usePalette(name) {
  document.documentElement.dataset.palette = name;
  for (const button of palettes) button.ariaPressed = String(button.dataset.palette === name);
  const chosen = palettes.find((button) => button.dataset.palette === name);
  $("palette-summary").textContent = chosen.querySelector(".palette-name").textContent;
  // The phone's own bar at the top takes this color.
  const ground = getComputedStyle(document.documentElement).getPropertyValue("--ground");
  document.querySelector("meta[name=theme-color]").content = ground;
}
for (const button of palettes) {
  const { palette } = button.dataset;
  button.onclick = () => {
    blend(() => usePalette(palette));
    remember("palette", palette);
  };
}
// Also for one that is no longer there. The first in the list is not the plainest.
usePalette(palettes.some(({ dataset }) => dataset.palette === recall("palette")) ? recall("palette") : "ember");

/* ---------- Look ---------- */

const looks = [...document.querySelectorAll("#looks button")];

/** Show the Live page in one of the looks. What each is like is in app.css. */
function useLook(name) {
  look = document.documentElement.dataset.look = name;
  isEditing = false;
  for (const button of looks) button.ariaPressed = String(button.dataset.look === name);
  const chosen = looks.find((button) => button.dataset.look === name);
  $("look-summary").textContent = chosen.querySelector(".look-name").textContent;
  if (state) draw();
}
for (const button of looks) {
  button.onclick = () => {
    blend(() => useLook(button.dataset.look));
    remember("look", button.dataset.look);
  };
}
useLook((looks.find(({ dataset }) => dataset.look === recall("look")) ?? looks[0]).dataset.look);

/* ---------- Whose names ---------- */

/** Which names are used, and so whether there are photos to credit. */
function drawNames() {
  $("names-real").ariaPressed = String(!asLine6);
  $("names-line6").ariaPressed = String(asLine6);
  $("open-credits").hidden = asLine6 || !photos.length;
}

/** Go by Line 6's names, or by those of the real gear. */
function nameAs(line6) {
  asLine6 = line6;
  remember("line6-names", line6 ? "yes" : "no");
  drawNames();
  pieces.clear(); // so that every card is made again
  draw();
  drawGear();
}
$("names-real").onclick = () => blend(() => nameAs(false));
$("names-line6").onclick = () => blend(() => nameAs(true));
