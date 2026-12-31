/* Several tries of a sound, to switch between them and see how they differ. */

const MOST_TRIES = 6; // as the server has it

let comparedTries = null; // what the list on screen was made from

const keepTry = () => edit({ type: "keep_try" });

/** Playing one while the pedal is still busy with another would get lost. */
const hearTry = (number) => { if (stepping !== state.epoch) step("hear_try", { number }); };

/** The strip with the numbers, once there is a try, and the button for the first one. */
function drawTries() {
  const tries = offline || state.read_only ? [] : state.tries;
  $("keep-first").hidden = Boolean(offline || state.read_only || tries.length);
  $("keep-first").disabled = state.comparing;
  $("tries").hidden = !tries.length;
  reuse($("try-list"), tries.length).forEach((button, i) => {
    const number = tries[i];
    button.textContent = number;
    button.ariaLabel = `Try ${number}`;
    button.ariaPressed = String(number === state.trying && !state.comparing);
    button.disabled = state.comparing; // the saved version is only to be heard
    button.onclick = () => hearTry(number);
  });
  // What is a try already is not kept twice.
  $("keep-try").disabled = state.comparing || state.trying !== null || tries.length >= MOST_TRIES;
  if (!tries.length) $("compare-tries").close();
  if ($("compare-tries").open) listTries();
}
$("keep-first").onclick = $("keep-try").onclick = keepTry;
$("open-tries").onclick = () => {
  comparedTries = null;
  $("compare-tries").showModal();
  listTries();
  $("close-tries").focus({ preventScroll: true });
};
$("close-tries").onclick = () => $("compare-tries").close();

/** All of them, each with what is different from what is playing. */
function listTries() {
  const { tries, trying, epoch, comparing } = state;
  const from = JSON.stringify([tries, trying, epoch, comparing]);
  if (from === comparedTries) return;
  comparedTries = from;
  const giveBack = keepFocus($("tries-compared"));
  $("tries-compared").replaceChildren(...tries.map((number) => {
    const how = element("span", { className: "what", textContent: number === trying ? "Playing now" : "" });
    if (number !== trying) {
      ask(`/tries/${number}`).then((found) => {
        how.textContent = changesInShort(found && changesSince(found.now, found.then));
      });
    }
    return element("div", { className: "track-row" },
      element("button", { type: "button", disabled: comparing, onclick: () => hearTry(number) },
        element("span", { textContent: `Try ${number}` }), how),
      element("button", {
        type: "button", textContent: "×", ariaLabel: `Delete try ${number}`,
        onclick: () => edit({ type: "drop_try", number }),
      }));
  }));
  giveBack();
}
