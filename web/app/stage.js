/* The Live page in large letters, for playing. */

const REST = 2500; // after this long without a tap, the next one starts a new tempo
const TAPS = 5; // how many count
let taps = []; // when the tempo was tapped

/** What is only there to play with: big steps, favorites and the tempo to tap. */
function drawStage() {
  const isStage = look === "stage";
  const isPlaying = isStage && !isEditing;
  $("live").classList.toggle("playing", isPlaying);
  $("live").classList.toggle("has-stage", isStage);
  $("steps").hidden = !isPlaying || state.read_only || Boolean(setOnLive()); // that has its own
  $("quick").hidden = !isPlaying || state.read_only;
  drawSet();
  if (!isStage) return;
  $("switch-stage").textContent = isPlaying ? "Edit sound" : "Back to stage";
  $("tap-tempo").hidden = !isPlaying || state.read_only;
  write("tap-tempo", `Tap ${Math.round(state.tempo)}`);
  $("tap-tempo").ariaLabel = `Tempo ${Math.round(state.tempo)}. Tap in time for another.`;
  for (const [id, by, words] of [["step-back", -1, "Previous"], ["step-on", 1, "Next"]]) {
    const { name } = presets[(state.preset + by + presets.length) % presets.length] ?? {};
    write(id, `${words}: ${name}`);
  }
  const starred = presets.filter((p) => favorites.has(p.index));
  $("quick-none").hidden = starred.length > 0 || keepsEdits();
  reuse($("quick-list"), starred.length).forEach((button, i) => {
    const { index, label, name } = starred[i];
    const words = `${asOnPedal(label)} ${name}`;
    if (button.textContent !== words) button.textContent = words;
    button.ariaCurrent = index === state.preset ? "true" : null;
    button.onclick = () => { if (index !== state.preset) load(index); };
  });
}

/** Go between playing and editing. */
$("switch-stage").onclick = () => {
  isEditing = !isEditing;
  draw();
  scrollTo(0, 0);
};
$("step-back").onclick = () => stepPreset(-1);
$("step-on").onclick = () => stepPreset(1);

/** The tempo is the average of the last few taps. A single one changes nothing. */
$("tap-tempo").onclick = () => {
  const now = performance.now();
  if (now - taps.at(-1) > REST) taps = [];
  taps = [...taps, now].slice(-TAPS);
  if (taps.length < 2) return;
  const beat = (now - taps[0]) / (taps.length - 1);
  edit({ type: "set_tempo", bpm: clamp(Math.round(60000 / beat), 40, 240) });
};
