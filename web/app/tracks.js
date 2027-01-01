/* The Tracks page, and the player on the Live page. */

const PART_OF_SONG = 1024 * 1024; // as much of it as the server takes at once, in bytes
const TRAINER = { from: 60, step: 5 }; // what the speed trainer begins with, in percent
const TRIES = 5; // for each part, as Wi-Fi can be gone for a moment

let tracks = { tracks: [], stereo: false, may_play: true }; // what the server keeps
let player = { id: null, playing: false, at: 0, tempo: null, problem: null, since: 0 }; // what is on there
let shownTrack = null; // the one that the player on the page was made for, with its sliders
let listedTracks = null; // what the list on screen was drawn from
let isAdding = false;
let lastPlayed = null; // the track that played last, which the Live page offers to play on
let isPutAway = false; // paused on its own page, so the Live page need not offer it
let clockTimer = 0;

const trackNow = () => tracks.tracks.find((track) => track.id === player.id);

/** Seconds as minutes and seconds. */
const clock = (seconds) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, "0")}`;

/** Where the track is by now, in seconds. The server only says so once in a while. */
function trackPlace(track = trackNow()) {
  const gone = player.playing ? (performance.now() - player.since) / 1000 : 0;
  const at = player.at + gone * (player.tempo / 100);
  const [from, to] = track.loop ?? [0, Infinity];
  return player.at < to && at >= to ? from + ((at - from) % (to - from)) : Math.min(at, track.seconds);
}

/** Show the tracks, and the one that is on. */
function drawTracks() {
  drawLiveTrack();
  $("stereo").hidden = Boolean(offline);
  $("stereo").ariaChecked = String(tracks.stereo);
  write("stereo-state", tracks.stereo ? "On" : "Off");
  clearTimeout(clockTimer);
  if (pageNow() !== "tracks") return;
  const track = offline ? null : trackNow();
  for (const id of ["add-tracks", "track-list"]) $(id).hidden = Boolean(offline);
  write("tracks-note", tracksInWords());
  $("player").hidden = !track;
  if (track) drawPlayer(track);
  else shownTrack = null;
  drawTrackList();
}

/** What there is to say about them, if anything. */
function tracksInWords() {
  if (offline) return "The server plays these through your pedal, so they do not work offline.";
  if (!tracks.may_play) return "This server was started to look at the pedal, so it does not play tracks.";
  if (tracks.tracks.length) return "";
  return "Add songs from this device and play along. They come out of the pedal together with your guitar, and go on"
    + " when you change presets or lock your phone. Songs from streaming apps are locked, so those cannot be added.";
}

/** The track that is on, and how it goes. */
function drawPlayer(track) {
  if (shownTrack?.id !== track.id) shownTrack = makePlayer(track);
  write("track-name", track.name);
  shownTrack.place.show(trackPlace());
  shownTrack.volume.show(track.volume);
  shownTrack.tempo.show(track.tempo);
  write("play-track", player.playing ? "Pause" : "Play");
  $("play-track").disabled = !tracks.may_play;
  write("track-problem", player.problem ?? "");
  $("loop-now").hidden = !track.loop;
  if (track.loop) write("loop-text", `Loops from ${track.loop.map(clock).join(" to ")}`);
  drawTrainer(track);
  if (player.playing && !document.hidden) clockTimer = setTimeout(() => drawTracks(), 250);
}

/** The loop that gets faster, up to the tempo of the slider. */
function drawTrainer({ loop: part, trainer, tempo }) {
  $("trainer").hidden = !part;
  $("trainer-on").ariaChecked = String(Boolean(trainer));
  write("trainer-state", trainer ? "On" : "Off");
  $("trainer-choices").hidden = !trainer;
  if (!trainer) return;
  $("trainer-from").value = trainer.from;
  $("trainer-step").value = trainer.step;
  write("trainer-text", trainedInWords(trainer, tempo));
}

/** How far it got. */
function trainedInWords({ from }, tempo) {
  if (from >= tempo) return `To get faster, the loop has to begin below the tempo above, which is ${tempo}%.`;
  if (player.tempo >= tempo) return `Now at ${tempo}%, the tempo above.`;
  return `Now at ${player.tempo}%. It goes up to ${tempo}%, the tempo above.`;
}

/** Change how the loop gets faster. It begins again from there. */
function train(trainer) {
  send({ type: "train_track", id: player.id, trainer });
}
$("trainer-on").onclick = () => train(trackNow().trainer ? null : TRAINER);
for (const [name, least, most, step, sign] of [["from", 50, 115, 5, ""], ["step", 1, 10, 1, "+"]]) {
  const select = $(`trainer-${name}`);
  for (let value = least; value <= most; value += step) {
    select.append(element("option", { value, textContent: `${sign}${value}%` }));
  }
  select.onchange = () => train({ ...trackNow().trainer, [name]: Number(select.value) });
}

/** The slider to go elsewhere in a track or an idea. */
function placeSlider(song) {
  const { id, seconds } = song;
  return slider({
    name: "Position", value: trackPlace(song), min: 0, max: seconds, step: 1, patient: true,
    words: (at) => `${clock(at)} of ${clock(seconds)}`,
  }, false, (at) => send({ type: "seek_track", id, at }));
}

/** The sliders for a track. */
function makePlayer(track) {
  const { id, volume, tempo } = track;
  const place = placeSlider(track);
  const loud = slider({ name: "Track volume", value: volume, min: 0, max: 100, step: 1, unit: "%" }, false,
    (value) => send({ type: "set_track_volume", id, volume: value }));
  const speed = slider({ name: "Tempo", value: tempo, min: 50, max: 120, step: 5, unit: "%" }, false,
    (value) => send({ type: "set_track_tempo", id, tempo: value }));
  $("track-place").replaceChildren(place.node);
  $("track-volume").replaceChildren(loud.node);
  $("track-tempo").replaceChildren(speed.node);
  return { id, place, volume: loud, tempo: speed };
}

/** The preset that a track is for, if there is still one in that slot. */
function soundOf(track) {
  const preset = presets[track.preset];
  return preset && !isNew(preset) ? preset : null;
}

const presetInWords = ({ label, name }) => `${asOnPedal(label)} ${name}`;

/** All of them, by name. */
function drawTrackList() {
  const sounds = tracks.tracks.map(soundOf).map((sound) => sound && presetInWords(sound));
  const drawnFrom = JSON.stringify([tracks, sounds, player.id, player.playing]);
  if (drawnFrom === listedTracks) return;
  listedTracks = drawnFrom;
  const giveBack = keepFocus($("track-list"));
  const sorted = [...tracks.tracks].sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
  $("track-list").replaceChildren(...sorted.map((track) => {
    const isOn = track.id === player.id;
    const now = player.playing ? "Playing" : "Paused";
    const sound = soundOf(track);
    const more = sound ? ` · ${presetInWords(sound)}` : "";
    return element("div", { className: "track-row" },
      element("button", { type: "button", disabled: !tracks.may_play, onclick: () => toggleTrack(track.id) },
        element("span", { textContent: track.name }),
        element("span", {
          className: isOn ? "playing" : "what", textContent: (isOn ? now : clock(track.seconds)) + more,
        })),
      element("button", {
        type: "button", textContent: "…", ariaLabel: `Change or delete ${track.name}`, onclick: () => openTrack(track),
      }));
  }));
  giveBack();
}

/** Play a track or an idea, or pause it if it plays. A track's own preset comes first, but not on the Live page, where
 *  somebody has just chosen one. */
function toggleTrack(id) {
  const isPause = id === player.id && player.playing;
  const isHere = pageNow() === "tracks";
  isPutAway = isPause && (isHere || pageNow() === "ideas");
  if (isPause) {
    toPlay = null;
    send({ type: "pause_track" });
    return;
  }
  if (isHeld()) return;
  toPlay = null;
  // The server would say so too, but only after another preset was loaded in the middle of the recording.
  if (recorder?.is_on) {
    say("An idea is being recorded, so nothing else can play. Stop the recording first.");
    return;
  }
  const sound = isHere ? soundOf(tracks.tracks.find((track) => track.id === id)) : null;
  if (sound && sound.index !== state.preset) load(sound.index, false, id);
  else send({ type: ideas.some((idea) => idea.id === id) ? "play_idea" : "play_track", id });
}
$("play-track").onclick = () => toggleTrack(player.id);
$("restart-track").onclick = () => {
  const { id, loop: part } = trackNow();
  send({ type: "seek_track", id, at: part?.[0] ?? 0 });
};

/** Let somebody pause the track or idea without leaving the Live page, and play it on or again. */
function drawLiveTrack() {
  const idea = ideaNow();
  const track = offline ? null : trackNow() ?? idea;
  if (player.playing) lastPlayed = player.id;
  $("live-track").hidden = !track || !(player.playing || (track.id === lastPlayed && !isPutAway));
  if (!track) return;
  const words = `${player.playing ? "Pause" : "Play"} ${idea ? ideaName(idea) : track.name}`;
  write("live-track", player.problem ? `${words}\n${player.problem}` : words);
}
$("live-track").onclick = () => toggleTrack(player.id);

/** Repeat from here, or up to here. The other end stays where it was, if that is possible. */
function loop(isStart) {
  const { id, seconds, loop: part } = trackNow();
  const at = trackPlace();
  const [from, to] = part ?? [0, seconds];
  send({ type: "loop_track", id, part: isStart ? [at, to > at ? to : seconds] : [from < at ? from : 0, at] });
}
$("loop-from").onclick = () => loop(true);
$("loop-to").onclick = () => loop(false);
$("loop-off").onclick = () => {
  send({ type: "loop_track", id: player.id, part: null });
  $("loop-from").focus({ preventScroll: true }); // as this button goes
};
$("stereo").onclick = () => send({ type: "set_track_stereo", stereo: !tracks.stereo });

/** The presets to choose from in a menu, by slot. An unused slot is only there if it was `chosen`. */
const presetOptions = (chosen) => presets.filter((preset) => !isNew(preset) || preset.index === chosen)
  .map((preset) => element("option", { value: preset.index, textContent: presetInWords(preset) }));

/** Offer the presets that a track can be for, by slot. */
function listSounds(select, chosen) {
  select.replaceChildren(element("option", { value: "", textContent: "Whatever is on" }), ...presetOptions());
  select.value = chosen ?? "";
}

/** Offer what can be done with a track. */
function openTrack(track) {
  const { id, name } = track;
  const before = soundOf(track)?.index ?? null;
  listSounds($("track-sound"), before);
  $("track-title").textContent = name;
  $("track-new-name").value = name;
  $("track-form").onsubmit = (event) => {
    event.preventDefault();
    $("track").close();
    const now = $("track-new-name").value.trim();
    if (now && now !== name) send({ type: "rename_track", id, name: now });
    const { value } = $("track-sound");
    const preset = value ? Number(value) : null;
    if (preset !== before) send({ type: "set_track_preset", id, preset });
  };
  $("delete-track").onclick = () => {
    $("track").close();
    $("untrack-title").textContent = `Delete ${name}?`;
    $("confirm-untrack").onclick = () => {
      $("untrack").close();
      send({ type: "delete_track", id });
    };
    $("untrack").showModal();
  };
  $("track").showModal();
}
$("close-track").onclick = () => $("track").close();
$("cancel-untrack").onclick = () => $("untrack").close();

/** Ask the server something about a song that is on its way. An error says what went wrong. */
async function tellAboutSong(address, options) {
  for (let left = TRIES; ; left -= 1) {
    // Also nothing if it is not from this server, but from one in front of it while this one starts.
    const answer = await fetch(address, { method: "POST", ...options }).then((got) => got.json()).catch(() => null);
    if (answer?.problem) throw new Error(answer.problem);
    if (answer) return answer;
    if (left <= 1) throw new Error("The server did not answer. Try again.");
    await new Promise((done) => { setTimeout(done, 1000); });
  }
}

/** Send a song to the server, a part at a time. `tell` hears how much of it is there, from 0 to 1. */
async function addTrack(file, tell) {
  const { id } = await tellAboutSong("/tracks", {
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name: file.name.replace(/\.\w+$/, ""), size: file.size }),
  });
  for (let at = 0; ;) {
    tell(at / file.size);
    const answer = await tellAboutSong(`/tracks/${id}/${at}`, { body: file.slice(at, at + PART_OF_SONG) });
    if (answer.is_done) return;
    if (answer.is_checking) await new Promise((done) => { setTimeout(done, 1000); });
    at = answer.is_checking ? file.size : answer.at;
  }
}

$("choose-tracks").onclick = () => $("track-files").click();
$("track-files").onchange = async () => {
  const files = [...$("track-files").files];
  $("track-files").value = ""; // so that the same one can be chosen again
  if (!files.length) return;
  isAdding = true;
  $("choose-tracks").disabled = true;
  $("tracks-progress").hidden = false;
  const failed = [];
  for (const [at, file] of files.entries()) {
    const which = files.length > 1 ? ` (${at + 1} of ${files.length})` : "";
    write("tracks-status", `Adding ${file.name}${which}…`);
    try {
      await addTrack(file, (part) => { $("tracks-progress").value = (at + part) / files.length; });
    } catch ({ message }) {
      failed.push(`${file.name}: ${message}`);
    }
  }
  isAdding = false;
  $("choose-tracks").disabled = false;
  $("tracks-progress").hidden = true;
  const added = files.length - failed.length;
  write("tracks-status", [added && `${plural(added, "track")} added.`, ...failed].filter(Boolean).join(" "));
};
