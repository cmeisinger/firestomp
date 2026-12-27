/* Dividing a preset over two signal paths. */

let dividing = {}; // what the dialog shows, and the preset load it is for

/** Where the paths part and meet, while there is something on the second one. */
const forkOf = (blocks) => (blocks.some((b) => b.lane > 0) ? state.fork : null);

/** The blocks in the order the sound meets them. Side by side, the first path goes first. */
function inOrder() {
  const blocks = wholeBlocks();
  const fork = forkOf(blocks);
  const part = ({ position }) => (!fork || position < fork.split ? 0 : position < fork.join ? 1 : 2);
  return blocks.sort((a, b) => part(a) - part(b) || a.lane - b.lane || a.position - b.position);
}

$("open-paths").onclick = () => {
  const blocks = inOrder();
  const fork = forkOf(blocks);
  const main = blocks.filter((b) => b.lane === 0);
  // The ends go by the block they come after, so that they stay there when others change paths.
  const lastBefore = (position) => main.findLast((b) => b.position < position)?.id ?? null;
  dividing = {
    epoch: state.epoch, blocks, second: new Set(blocks.filter((b) => b.lane > 0).map((b) => b.id)),
    split: fork && lastBefore(fork.split), join: fork && lastBefore(fork.join),
  };
  drawPaths();
  $("paths").showModal();
};
$("cancel-paths").onclick = () => $("paths").close();

/** The blocks that stay on the first path. */
const onFirst = () => dividing.blocks.filter((b) => !dividing.second.has(b.id));

/** How many blocks of the first path come before the one `after` which something is, and with it. */
const countTo = (after) => onFirst().findIndex((b) => b.id === after) + 1;

/** Give a block the other path. */
function changePath({ id }) {
  const { second } = dividing;
  if (!second.delete(id)) {
    const main = onFirst();
    const at = main.findIndex((b) => b.id === id);
    const before = (steps) => main[at - steps]?.id ?? null;
    if (second.size) {
      for (const end of ["split", "join"]) if (dividing[end] === id) dividing[end] = before(1);
    } else {
      // Beside the block before it, or for the first one, the block after it.
      dividing.split = before(2);
      dividing.join = before(1) ?? main[at + 1]?.id;
    }
    second.add(id);
  }
  drawPaths();
}

/** Show which block is on which path, and where the two part and meet. */
function drawPaths() {
  const { blocks, second } = dividing;
  const main = onFirst();
  if (countTo(dividing.join) < countTo(dividing.split)) dividing.join = dividing.split;
  reuse($("paths-blocks"), blocks.length).forEach((button, i) => {
    const isSecond = second.has(blocks[i].id);
    button.className = "on-path";
    button.ariaPressed = String(isSecond);
    button.replaceChildren(element("span", { textContent: title(blocks[i]) }),
      element("span", { className: "what", textContent: isSecond ? "Path 2" : "Path 1" }));
    button.onclick = () => changePath(blocks[i]);
  });
  $("paths-ends").hidden = !second.size;
  const places = [{ value: "", textContent: "At the start" },
    ...main.map((b) => ({ value: b.id, textContent: `After ${title(b)}` }))];
  for (const [end, first] of [["split", 0], ["join", countTo(dividing.split)]]) {
    const select = $(`paths-${end}`);
    select.replaceChildren(...places.slice(first).map((place) => element("option", place)));
    select.value = dividing[end] ?? "";
    select.onchange = () => {
      dividing[end] = select.value === "" ? null : Number(select.value);
      drawPaths();
    };
  }
  const beside = main.slice(countTo(dividing.split), countTo(dividing.join));
  const names = beside.map(title).join(", ") || "Nothing, so the sound goes on as it is";
  const others = blocks.filter((b) => second.has(b.id)).map(title).join(", ");
  $("paths-text").textContent = second.size
    ? `Side by side: ${names}, and on path 2: ${others}.` : "Everything is on one path.";
}

$("paths-form").onsubmit = (event) => {
  event.preventDefault();
  const { epoch, second, split, join } = dividing;
  const paths = second.size ? { second: [...second], split: countTo(split), join: countTo(join) }
    : { second: [], split: 0, join: 0 };
  $("paths").close();
  open.clear(); // the pedal numbers blocks by their place
  send({ type: "set_paths", epoch, paths });
};
