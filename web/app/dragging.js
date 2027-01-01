/* Pressing and holding something to carry it somewhere else: a block, a preset or a song. */

/* Press and hold a block to carry it somewhere else, along the row or up and down
   the cards, a preset to another slot in the list, or a song up and down its set list.
   A swipe still scrolls. */

const HOLD = 300; // how long to press before a block lifts
const STRAY = 10; // how far a finger can wander and still be holding
const AWAY = 80; // letting go this far above or below changes nothing
const EDGE = 44; // carrying a block this close to the end scrolls to the rest
const ANSWER = 4000; // the pedal has answered long before, or will not

let pressed = null; // a finger on a block or preset that has not lifted yet
let carried = null; // the block or preset that is on its way
let swallow = false; // letting go of what is carried is not a tap
let tapped = null; // the preset load a tap began in, as it is not meant for the next one

for (const strip of [$("chain"), $("pieces"), $("preset-list"), $("song-list")]) {
  strip.addEventListener("pointerdown", (event) => press(event, strip));
  // Or it would scroll away under the finger that carries something.
  strip.addEventListener("touchmove", (event) => { if (carried) event.preventDefault(); }, { passive: false });
  // Some browsers have their own uses for holding or dragging a picture.
  for (const own of ["contextmenu", "dragstart"]) {
    strip.addEventListener(own, (event) => { if (pressed || carried) event.preventDefault(); });
  }
  strip.addEventListener("click", (event) => {
    // From a keyboard, detail is 0.
    // A preset or song in a list is the same one, whatever is playing.
    const isLate = ![$("preset-list"), $("song-list")].includes(strip) && tapped !== state.epoch;
    if (event.detail && (swallow || isLate)) event.stopPropagation();
  }, true);
}

/** Note a finger or mouse button on a block or preset, which may turn out to lift it. */
function press(event, strip) {
  swallow = false;
  tapped = state?.epoch;
  // A card is held by its name. The rest of it has uses of its own.
  const held = event.target.closest(".block:not(.add, .begin), .toggle, [data-index], [data-song]");
  if (!held || carried || !event.isPrimary || event.button || state.read_only) return;
  const isAlone = strip === $("pieces") && look === "board"; // the only card there
  if (strip === $("preset-list") ? isDeleting || keepsEdits() : moving || isAlone) return;
  pressed = {
    strip, node: held.closest(".block, .piece, .slot-tile, .song"), epoch: state.epoch,
    pointer: event.pointerId, mouse: event.pointerType === "mouse", x: event.clientX, y: event.clientY,
  };
  if (!pressed.mouse) pressed.timer = setTimeout(lift, HOLD);
}

addEventListener("pointermove", (event) => {
  const { pointerId, clientX: x, clientY: y } = event;
  if (pressed?.pointer === pointerId && Math.hypot(x - pressed.x, y - pressed.y) >= STRAY) {
    // A mouse has no other use for this. A finger is scrolling.
    if (pressed.mouse) lift();
    else letGo();
  }
  if (carried?.pointer === pointerId) carry(x, y);
});
for (const end of ["pointerup", "pointercancel"]) {
  addEventListener(end, (event) => {
    letGo();
    if (carried?.pointer === event.pointerId) putDown(end === "pointerup");
  });
}
addEventListener("keydown", (event) => { if (carried && event.key === "Escape") putDown(false); });

/** It was not for lifting after all, or has done so. */
function letGo() {
  clearTimeout(pressed?.timer);
  pressed = null;
}

/** Take what is pressed off the page, to follow the finger. */
function lift() {
  const { strip, node, pointer, x, y, epoch } = pressed;
  letGo();
  if (!node.isConnected) { // the list was drawn again under the finger, and what is there now was not chosen
    swallow = true;
    return;
  }
  if (epoch !== state.epoch || state.read_only) return;
  const isSong = strip === $("song-list");
  const upright = isSong || strip === $("pieces");
  const listed = strip === $("preset-list");
  const wraps = strip.classList.contains("wraps");
  const tiles = listed ? slotsIn(strip) : isSong ? songsIn(strip) : placesIn(strip);
  const from = tiles.find((tile) => tile.nodes.includes(node));
  const box = node.getBoundingClientRect();
  const ghost = upright ? headsOf(from) : listed ? element("div", { className: "bank" }, node.cloneNode(true))
    : node.cloneNode(true);
  ghost.inert = true;
  ghost.classList.add("ghost");
  Object.assign(ghost.style, { width: `${from.width}px`, height: upright ? "" : `${box.height}px` });
  document.body.append(ghost);
  // An open card is taller than what is carried of it.
  const part = upright ? ghost.children[from.nodes.indexOf(node)] : ghost;
  const inX = x - box.x + (upright ? part.offsetLeft : 0);
  const inY = upright ? part.offsetTop + Math.min(y - box.y, part.offsetHeight) : y - box.y;
  carried = {
    strip, upright, listed, isSong, wraps, pointer, epoch, tiles, from, to: from, ghost, startX: x, startY: y, inX, inY,
  };
  swallow = true;
  strip.classList.add("carrying");
  for (const own of from.nodes) own.classList.add("lifted");
  carry(x, y);
  creep();
}

/** Every place in the row or the list of cards, as it is before anything makes room. */
function placesIn(strip) {
  const start = strip.getBoundingClientRect();
  const tiles = [];
  for (const child of strip.children) {
    if (child.classList.contains("begin")) continue; // nothing can be moved there
    if (child.classList.contains("included")) {
      tiles.at(-1).nodes.push(child); // a cab goes where its amp goes
      continue;
    }
    const { x, y, width, height } = child.getBoundingClientRect();
    const id = Number(child.dataset.place);
    const { lane } = [...state.blocks, ...state.spots].find((b) => b.id === id);
    tiles.push({
      id, lane, nodes: [child], free: child.classList.contains("add"),
      x: x - start.x + strip.scrollLeft, y: y - start.y, width, height,
    });
  }
  return tiles;
}

/** Every slot in the list of presets that is on screen. */
function slotsIn(list) {
  const start = list.getBoundingClientRect();
  return [...list.querySelectorAll(".slot-tile")].map((node) => {
    const { x, y, width, height } = node.getBoundingClientRect();
    const id = Number(node.firstChild.dataset.index);
    return { id, nodes: [node], x: x - start.x, y: y - start.y, width, height };
  });
}

/** Every song in the set list. */
function songsIn(list) {
  const start = list.getBoundingClientRect();
  return [...list.children].map((node) => {
    const { x, y, width, height } = node.getBoundingClientRect();
    return { id: Number(node.firstChild.dataset.song), nodes: [node], x: x - start.x, y: y - start.y, width, height };
  });
}

/** What is carried of a song, or of a card: its name and switch, and those of a cab that comes along. */
function headsOf(tile) {
  const { className } = tile.nodes[0].parentNode;
  const heads = element("div", { className }, ...tile.nodes.map((node) => node.cloneNode(true)));
  for (const extra of heads.querySelectorAll(".piece > [id], .actions > :not(.switch)")) extra.remove();
  return heads;
}

/** Follow the finger, and show where it would go. */
function carry(x, y) {
  if (carried.dropped) return;
  Object.assign(carried, { x, y });
  const { strip, upright, listed, wraps, tiles, from, ghost, startX, inX, inY } = carried;
  ghost.style.translate = `${(upright ? startX : x) - inX}px ${y - inY}px`; // cards only go up and down
  const row = strip.getBoundingClientRect();
  carried.away = y < row.top - AWAY || y > row.bottom + AWAY;
  // By the middle of the block, wherever it is being held.
  const middleX = x - inX + from.width / 2 - row.x + strip.scrollLeft;
  const middleY = y - inY + from.height / 2 - row.y;
  // The nearest path or row first, then the nearest place along it. Cards go by their
  // tops, as an open one is much taller than the others.
  const far = (tile) => (upright ? Math.abs(tile.y - (y - inY - row.y))
    : Math.abs(tile.y + tile.height / 2 - middleY) * 1000 + Math.abs(tile.x + tile.width / 2 - middleX));
  // On the bar that adds something there, while there is one
  const isAtStart = wraps && strip.querySelector(".begin") && y - row.y < tiles[0].y;
  const nearest = () => tiles.reduce((best, tile) => (far(tile) < far(best) ? tile : best));
  const to = carried.away ? from : isAtStart ? tiles[0] : nearest();
  if (to === carried.to) return;
  carried.to = to;
  if (listed) markTarget();
  else makeRoom();
}

/** Point out the slot a preset would go to. What happens to the one there is asked afterwards. */
function markTarget() {
  const { tiles, from, to } = carried;
  for (const tile of tiles) tile.nodes[0].classList.toggle("target", tile === to && to !== from);
}

/** Show the places as they would be: the same way as the pedal does it. */
function makeRoom() {
  const { strip, upright, wraps, tiles, from, to } = carried;
  if (upright) {
    restack();
    return;
  }
  if (wraps) {
    const order = [...tiles];
    order.splice(tiles.indexOf(to), 0, ...order.splice(tiles.indexOf(from), 1));
    order.forEach((tile, i) => {
      tile.nodes[0].style.translate = `${tiles[i].x - tile.x}px ${tiles[i].y - tile.y}px`;
    });
    return;
  }
  const step = from.width + parseFloat(getComputedStyle(strip).columnGap);
  const right = to.x > from.x;
  for (const tile of tiles) {
    let [x, y] = [0, 0];
    if (tile === from) {
      x = (right && to.lane === from.lane ? to.x + to.width - from.width : to.x) - from.x;
      y = to.y - from.y;
    } else if (to.lane !== from.lane) {
      if (tile === to && !to.free) [x, y] = [from.x - to.x, from.y - to.y]; // they change places
    } else if (tile.lane === from.lane && !(tile === to && to.free)) {
      if (right && tile.x > from.x && tile.x <= to.x) x = -step;
      if (!right && tile.x < from.x && tile.x >= to.x) x = step;
    }
    tile.nodes[0].style.translate = `${x}px ${y}px`;
  }
}

/** The same for the cards, which are not all as tall. */
function restack() {
  const { strip, tiles, from, to } = carried;
  const order = [...tiles];
  const [old, now] = [tiles.indexOf(from), tiles.indexOf(to)];
  if (from.lane === to.lane) order.splice(now, 0, ...order.splice(old, 1));
  else [order[old], order[now]] = [to, from]; // they change places
  const gap = parseFloat(getComputedStyle(strip).rowGap);
  let top = 0;
  for (const { nodes, y } of order) {
    for (const node of nodes) {
      node.style.translate = `0px ${top - y}px`;
    }
    top += nodes.reduce((sum, node) => sum + node.offsetHeight + gap, 0);
  }
}

/** Scroll the row, or the page, while something is held at the end of it. */
function creep() {
  if (!carried || carried.dropped) return;
  const { strip, upright, listed, wraps, x, y, startX, startY, away } = carried;
  const row = strip.getBoundingClientRect();
  const isDown = upright || listed || wraps;
  const top = listed ? Math.max($("presets-head").getBoundingClientRect().bottom, 0) : 0;
  const [at, start, first, last] = isDown ? [y, startY, top + EDGE, $("bottom-bar").getBoundingClientRect().top - EDGE]
    : [x, startX, Math.max(row.left, 0) + EDGE, Math.min(row.right, innerWidth) - EDGE];
  let past = Math.min(at - first, 0) + Math.max(at - last, 0);
  // The page goes on beyond them, but there is nowhere to go there.
  if (isDown && (past < 0 ? row.top > first : row.bottom < last)) past = 0;
  if (past && !away && Math.abs(at - start) > STRAY) {
    const by = clamp(past / 4, -12, 12);
    if (isDown) scrollBy(0, by);
    else strip.scrollLeft += by;
    carry(x, y);
  }
  requestAnimationFrame(creep);
}

/** Let go of what is carried. It goes back unless it is to `keep` its new place. */
function putDown(keep) {
  const { tiles, from, to, epoch, ghost, listed, isSong } = carried;
  if (!keep || to === from || listed || isHeld()) {
    stopCarrying();
    if (listed && keep && to !== from) askToMove(from.id, to.id);
    return;
  }
  // It stays where it was put until the pedal says where it is.
  carried.dropped = true;
  carried.timer = setTimeout(stopCarrying, ANSWER);
  ghost.remove();
  for (const node of from.nodes) node.classList.remove("lifted");
  if (isSong) send({ type: "move_song", setlist: shownList, song: from.id, to: tiles.indexOf(to) });
  else send({ type: "move_block", epoch, block: from.id, to: to.id });
}

/** Put everything back as the pedal last said. */
function stopCarrying() {
  letGo();
  if (!carried) return;
  const { strip, ghost, tiles, from, timer, dropped, isSong } = carried;
  carried = null;
  clearTimeout(timer);
  if (dropped && !isSong) open.clear(); // the pedal numbers blocks by their place
  ghost.remove();
  strip.classList.remove("carrying");
  for (const node of from.nodes) node.classList.remove("lifted");
  for (const node of tiles.flatMap((tile) => tile.nodes)) {
    node.style.translate = "";
    node.classList.remove("target");
  }
}
