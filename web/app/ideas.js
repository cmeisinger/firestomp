/* Ideas: the page with what was recorded, and the Record button, which is there and on the Live page. */

let ideas = []; // what the server keeps
let forgotten = null; // the id of the one that is being deleted from S3 and from here
let recorder = null; // what it records now, once it has said so
let shownIdea = null; // the one that the player on the page was made for, with its slider
let listedIdeas = null; // what the list on screen was drawn from
let ideaTimer = 0;

const ideaNow = () => ideas.find((idea) => idea.id === player.id);

/** When an idea was played, to the second: several goes at the same riff can fit into a minute. */
const playedAt = ({ made }) => new Date(made * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "medium" });

/** What to call an idea: by when it was played, unless somebody gave it a name. */
const ideaName = (idea) => idea.name ?? playedAt(idea);

/** What else there is to say about it. */
const aboutIdea = (idea) => [idea.name && playedAt(idea), asOnPedal(idea.preset)].filter(Boolean).join(" · ");

/** Take in how the recording goes, and say when it is over. */
function takeRecorder(message) {
  const before = recorder;
  recorder = message;
  if (before?.is_on && !recorder.is_on) {
    if (recorder.problem) say(recorder.problem);
    else if (recorder.is_kept) say(pageNow() === "ideas" ? "Kept." : "Kept under Ideas.", true);
    else if (recorder.is_kept === false) say("Nothing was recorded.");
    else say("The recording stopped, as the server started again. Look under Ideas for what was kept.");
  }
  drawIdeas();
  if (pageNow() === "tuner" && Boolean(before?.is_on) !== recorder.is_on) tune(); // it waits for the end of it
}

/** Take in which ideas there are. */
function takeIdeas(message) {
  ({ ideas } = message);
  if (forgotten && !ideas.some(({ id }) => id === forgotten)) {
    forgotten = null;
    say("Deleted.", true);
  }
  drawTracks(); // the Live page names the one that is on
  drawIdeas();
}

/** Draw the buttons that record, and the page if it is open. */
function drawIdeas() {
  drawRecord();
  clearTimeout(ideaTimer);
  if (pageNow() !== "ideas") return;
  const idea = offline ? null : ideaNow();
  $("idea-list").hidden = Boolean(offline);
  write("ideas-note", ideasInWords());
  write("ideas-status", offline ? "" : recorder?.problem ?? "");
  $("idea-player").hidden = !idea;
  if (idea) drawIdeaPlayer(idea);
  else shownIdea = null;
  $("open-s3-ideas").hidden = Boolean(offline) || !copies.can_look;
  drawIdeaList();
}

/** It records for everybody, so each phone can stop it. */
function drawRecord() {
  for (const button of ["record", "record-here"]) {
    $(button).hidden = !recorder || !state || Boolean(offline);
    if ($(button).hidden) continue;
    $(button).classList.toggle("on", recorder.is_on);
    const isHeard = recorder.seconds !== null;
    write(`${button}-text`, recorder.is_on ? (isHeard ? `Stop ${clock(recorder.seconds)}` : "Starting…") : "Record");
  }
}

/** Begin or end a recording of what the preset that is on sounds like. */
function toggleRecording() {
  if (recorder.is_on) {
    send({ type: "stop_recording" });
    return;
  }
  const { label, name } = presets[state.preset];
  // With changes that are not saved, the preset alone would not sound like this later.
  send({ type: "record_idea", preset: `${label} ${name}${state.edited ? ", edited" : ""}` });
}
$("record").onclick = toggleRecording;
$("record-here").onclick = toggleRecording;

/** What there is to say about them. */
function ideasInWords() {
  if (offline) return "The server keeps your ideas and plays them through your pedal, so they do not work offline.";
  if (recorder?.is_on) return "Recording now. It shows up here once you stop it.";
  if (!tracks.may_play) {
    return "This server was started to look at the pedal, so it does not play ideas. You can still record and download"
      + " them.";
  }
  if (ideas.length) return copiesInWords();
  return "Nothing is recorded yet. Tap Record and play. The server keeps what you hear, and also the"
    + " guitar only, without any amp or effects.";
}

/** The idea that is on, and how far it is. */
function drawIdeaPlayer(idea) {
  if (shownIdea?.id !== idea.id) shownIdea = makeIdeaPlayer(idea);
  write("idea-name", ideaName(idea));
  shownIdea.place.show(trackPlace(idea));
  write("play-idea", player.playing ? "Pause" : "Play");
  write("idea-problem", player.problem ?? "");
  if (player.playing && !document.hidden) ideaTimer = setTimeout(drawIdeas, 250);
}

/** The slider for an idea. */
function makeIdeaPlayer(idea) {
  const { id } = idea;
  const place = placeSlider(idea);
  $("idea-place").replaceChildren(place.node);
  return { id, place };
}
$("play-idea").onclick = () => toggleTrack(player.id);
$("restart-idea").onclick = () => send({ type: "seek_track", id: player.id, at: 0 });

/** All of them, the newest first. */
function drawIdeaList() {
  const drawnFrom = JSON.stringify([ideas, tracks.may_play, player.id, player.playing, isNumbered(), copies]);
  if (drawnFrom === listedIdeas) return;
  listedIdeas = drawnFrom;
  const giveBack = keepFocus($("idea-list"));
  $("idea-list").replaceChildren(...[...ideas].reverse().sort((a, b) => b.made - a.made).map((idea) => {
    const isOn = idea.id === player.id;
    const now = player.playing ? "Playing" : "Paused";
    const about = [aboutIdea(idea), isOnS3(idea) && "on S3"].filter(Boolean).join(" · ");
    return element("div", { className: "track-row" },
      element("button", { type: "button", disabled: !tracks.may_play, onclick: () => toggleTrack(idea.id) },
        element("span", { textContent: ideaName(idea) }),
        element("span", {
          className: isOn ? "playing" : "what",
          textContent: (isOn ? now : clock(idea.seconds)) + (about && ` · ${about}`),
        })),
      element("button", {
        type: "button", textContent: "…", ariaLabel: `Rename, download or delete ${ideaName(idea)}`,
        onclick: () => openIdea(idea),
      }));
  }));
  giveBack();
}

/** Take the name that is typed in, if there is a new one, and close the question. Gives what the idea is called now. */
function nameIdea(idea) {
  $("idea").close();
  const now = $("idea-new-name").value.trim();
  if (now && now !== idea.name) send({ type: "rename_idea", id: idea.id, name: now });
  return now || ideaName(idea);
}

/** Have the phone keep one of the two sounds. It is too large to fetch it here first. */
function downloadIdea(idea, which, words) {
  // Some signs in a name cannot be in a file's.
  const name = `${nameIdea(idea)} ${words}`.replace(/[^\p{L}\p{N} '&()+-]/gu, "_");
  element("a", { href: `/ideas/${idea.id}/${which}`, download: `${name}.wav` }).click();
}

/** Offer what can be done with an idea. */
function openIdea(idea) {
  const { name } = idea;
  $("idea-title").textContent = ideaName(idea);
  $("idea-new-name").value = name ?? "";
  $("idea-new-name").placeholder = ideaName(idea);
  $("idea-form").onsubmit = (event) => {
    event.preventDefault();
    nameIdea(idea);
  };
  $("download-sound").onclick = () => downloadIdea(idea, "sound", "sound");
  $("download-guitar").onclick = () => downloadIdea(idea, "guitar", "guitar only");
  $("delete-idea").onclick = () => {
    $("idea").close();
    askWhatToDelete(idea);
  };
  $("idea").showModal();
}
$("close-idea").onclick = () => $("idea").close();
$("cancel-forget-idea").onclick = () => $("forget-idea").close();
