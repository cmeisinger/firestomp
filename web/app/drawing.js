/* What is said for a few seconds, and names and pictures of gear. */

let messageTimer = 0;

/**
 * Say something for a few seconds, or until it is tapped if it `stays`. What went wrong, or is lost, has another color
 * than what `isGood`.
 */
function say(text, isGood = false, stays = false) {
  $("message").classList.toggle("good", isGood);
  placeMessage();
  write("message", asOnPedal(text)); // not read aloud again if it is still the same
  $("message").hidden = false;
  clearTimeout(messageTimer);
  if (!stays) messageTimer = setTimeout(() => { $("message").hidden = true; }, 5000);
}

$("message").onclick = () => { $("message").hidden = true; };
document.addEventListener("keydown", ({ key }) => { if (key === "Escape") $("message").hidden = true; });

/** Have what is said in the sheet or question that is open, as anything outside is behind it. */
function placeMessage() {
  const place = [...document.querySelectorAll("dialog[open]")].at(-1) ?? document.body;
  if ($("message").parentNode !== place) place.append($("message"));
}
// This is not passed up from a dialog, so it has to be caught on the way down.
document.addEventListener("close", placeMessage, true);

/* ---------- Drawing ---------- */

/** Show everything as HX Edit does: Line 6's names and drawings, and no descriptions, as it has none. */
let asLine6 = recall("line6-names") === "yes";

/** Real gear first. Helix's own name goes underneath, to match the pedal's screen. */
const title = (model) => (asLine6 ? model.name : model.based_on ?? model.name);
const helixName = (model) => (model.based_on && !asLine6 ? `Helix: ${model.name}` : "");
const imageOf = (model) => (asLine6 ? model.drawing : model.picture);
const addressOf = (file) => `/pictures/${encodeURIComponent(file)}`;

/** A list, so that a model without a picture adds nothing. Its name is always next to it, so it needs
 *  no description. */
function picture(model) {
  // Line 6 has no drawings of microphones, and not every one has a photo.
  const src = imageOf(model) ? addressOf(imageOf(model)) : model.category === MICROPHONE && "/microphone.svg";
  return src ? [element("img", { className: "picture", alt: "", loading: "lazy", src })] : [];
}

/** Reuse a container's buttons, so a redraw never takes one from under a finger. */
function reuse(container, count) {
  while (container.children.length > count) container.lastChild.remove();
  while (container.children.length < count) container.append(element("button", { type: "button" }));
  return [...container.children];
}
