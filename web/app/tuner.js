/* The Tuner page. */

const NOTES = ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"];
const IN_TUNE = 3; // hundredths of the way to the next note. Few people hear less.
const STILL_IN_TUNE = 5; // a string moves a little while it rings, and that should not flicker
const LINGER = 1000; // how long a note stays after the string is quiet
const NO_NOTE = "Play one string.";
const TRY_AGAIN = 3000; // such as after the pedal was switched on
const SURE = 1000; // whoever tapped Tuner by mistake in a song has left by then, before it is silent
const MUTED_BY = 4000; // if it is not silent so long after the page was opened, it does not get so by itself
const NO_NEWS = 5000; // the server says something many times a second, so by then it is gone

const NEAR = 10; // so close to a note, the small boxes that show it more exactly light up too
const FAR = 30; // from here on it is red
const FINE = 6; // as far as the small boxes go
const WIDEST = 128; // the stripes of the first ring, in pixels. Those of the others are a half and a quarter as wide
const BEHIND = 120; // the strobe shows what was so many ms ago, as news does not come evenly
const SHARP = 1.5; // so many stripes a second are still seen sharply. Faster ones blur, as they do for the eye
const BLURRED = 3; // and from here on they would flicker, so there is only a trace of them
const TRACE = 0.1;
const NEWS_GAP = 500; // without news for so long, the strobe rests

let hearing = null; // the connection that says what the server hears, while the page is open
let rightNote = null; // the note that is in tune now, with its octave
let quietTimer = 0;
let againTimer = 0;
let muteDue = 0; // until then, the pedal is about to go silent
let openSince = null; // when the page was opened, while it is in sight
let newsTimer = 0;
let rings = []; // what the strobe is about to show, oldest first
let ringsLate = 0; // how much later than the sound itself the news of it comes at best, by this phone's clock
let stripesFrame = 0;

/** The note that is nearest to so many waves per second, and how far off it is, in hundredths. */
function nearestNote(hz) {
  const exact = 69 + 12 * Math.log2(hz / 440);
  const nearest = Math.round(exact);
  return { name: NOTES[nearest % 12], octave: Math.floor(nearest / 12) - 1, off: (exact - nearest) * 100 };
}

/** Take in how far the string is ahead of its note, for each ring of the strobe. */
function takeRings(news) {
  if (!news) rings = [];
  if (!news || $("tuner").dataset.view !== "strobe") return;
  const last = rings.at(-1);
  if (news.note === last?.note && news.ms === last.ms) return; // such as when only the muting has changed
  // With another note, or another connection, it begins anew.
  if (last && (news.note !== last.note || news.ms < last.ms)) rings = [];
  const late = performance.now() - news.ms;
  // A little is added each time, so that it finds its way back after some of the sound was lost.
  ringsLate = rings.length ? Math.min(late, ringsLate + 0.5) : late;
  rings.push(news);
  stripesFrame ||= requestAnimationFrame(drawRings);
}

/** Show the stripes as they were a moment ago, for as long as there is news. */
function drawRings(now) {
  const at = now - ringsLate - BEHIND;
  while (rings.length > 2 && rings[1].ms <= at) rings.shift();
  const [before, after] = rings;
  if (after) {
    const seconds = (after.ms - before.ms) / 1000;
    const part = clamp((at - before.ms) / 1000 / seconds, 0, 1);
    for (const [i, ring] of [...$("stripes").children].entries()) {
      const gained = before.gained[i] + (after.gained[i] - before.gained[i]) * part;
      const speed = Math.abs(after.gained[i] - before.gained[i]) / seconds;
      ring.style.setProperty("--at", gained - Math.floor(gained));
      ring.style.setProperty("--sharp", clamp((BLURRED - speed) / (BLURRED - SHARP), TRACE, 1));
      ring.style.setProperty("--bright", after.bright[i]);
    }
  }
  const isOver = !rings.length || at > rings.at(-1).ms + NEWS_GAP;
  if (isOver) {
    rings = [];
    for (const ring of $("stripes").children) ring.removeAttribute("style");
  }
  stripesFrame = isOver ? 0 : requestAnimationFrame(drawRings);
}

/** How far off the note is, for each of the views. */
function drawOff(off) {
  const tuner = $("tuner");
  tuner.style.setProperty("--off", clamp(off / 50, -1, 1));
  tuner.style.setProperty("--fine", clamp(off / FINE, -1, 1));
  const distance = Math.abs(off);
  tuner.dataset.distance = distance < NEAR ? "near" : distance < FAR ? "off" : "far";
}

/** Show a note, or none, and say something about it. */
function drawPitch(note, words) {
  clearTimeout(quietTimer);
  quietTimer = 0;
  $("tuner-note").replaceChildren(...note
    ? [note.name[0], element("span", { textContent: note.name.slice(1) }), element("sub", { textContent: note.octave })]
    : ["–"]);
  if (!note) rightNote = null;
  drawOff(note ? note.off : 0);
  const is = { unheard: !note, right: Boolean(rightNote), low: note?.off < 0, high: note?.off > 0 };
  for (const [name, isSo] of Object.entries(is)) $("tuner").classList.toggle(name, Boolean(isSo));
  write("tuner-words", words);
}

/** Show the tuner in one of its views. The phone remembers which. */
function chooseTunerView(wanted) {
  const buttons = [...$("tuner-views").children];
  const view = buttons.some((button) => button.dataset.view === wanted) ? wanted : "needle";
  $("tuner").dataset.view = view;
  for (const button of buttons) button.ariaPressed = String(button.dataset.view === view);
}
$("tuner-views").onclick = ({ target }) => {
  const { view } = target.dataset;
  if (!view) return;
  remember("tuner-view", view);
  chooseTunerView(view);
};
chooseTunerView(recall("tuner-view"));

const MUTE_NOTES = {
  soon: "The pedal goes silent in a moment, as you wanted the last time.",
  off: "This page is not muting the pedal. Damp the strings before you mute, or it can crackle.",
  on: "Your sound comes back when you leave this page.",
  silent: "The pedal is silent already, so there is nothing to mute. Its own tuner may be open.",
  failed: "The pedal did not go silent, so you are still heard. Its own tuner may be set to let the sound through.",
};

/** Show whether the pedal is muted. Without a connection it is not. */
function drawMute(heard) {
  if (heard !== "off") muteDue = 0;
  const mute = performance.now() < muteDue ? "soon" : heard; // or it looks as if what was chosen is forgotten
  const isOn = mute === "on" || mute === "soon";
  $("mute").ariaChecked = String(isOn);
  $("mute").disabled = !hearing || Boolean(state?.read_only);
  write("mute-state", isOn ? "On" : "Off");
  write("mute-note", offline ? "" : MUTE_NOTES[mute]);
}

/** Ask for the pedal to be muted, or heard again. */
const askMute = (mute) => { if (hearing?.readyState === WebSocket.OPEN) hearing.send(JSON.stringify({ mute })); };
$("mute").onclick = () => {
  const isWanted = $("mute").ariaChecked !== "true";
  remember("mute-tuner", isWanted ? "yes" : "no");
  askMute(isWanted);
  if (!muteDue) return; // the server says how it is at once
  muteDue = 0;
  drawMute("off");
};

/** Take in what the server hears. */
function takePitch({ hz, strobe, problem, mute = "off" }) {
  drawMute(mute);
  takeRings(strobe);
  if (problem) drawPitch(null, problem);
  else if (hz === null) quietTimer ||= setTimeout(() => drawPitch(null, NO_NOTE), LINGER);
  else {
    const note = nearestNote(hz);
    const whole = note.name + note.octave;
    rightNote = Math.abs(note.off) <= (rightNote === whole ? STILL_IN_TUNE : IN_TUNE) ? whole : null;
    drawPitch(note, `${note.name}: ${rightNote ? "in tune" : note.off < 0 ? "too low" : "too high"}`);
  }
}

/** Forget the connection, whatever it still says. */
function stopHearing() {
  clearTimeout(newsTimer);
  if (hearing) hearing.onopen = hearing.onclose = hearing.onmessage = null;
  hearing?.close();
  hearing = null;
  muteDue = 0;
  drawMute("off");
}

$("stop-and-tune").onclick = () => {
  if (send({ type: "stop_recording" })) {
    $("stop-and-tune").disabled = true;
    write("stop-and-tune", "Stopping…");
  }
};

/** The button can be tapped, or tapped again if the connection was lost before the recording ended. */
function offerToStop() {
  $("stop-and-tune").disabled = false;
  write("stop-and-tune", "Stop and tune");
}

/** Whoever muted it the last time wants that again. */
const wantsMute = () => recall("mute-tuner") === "yes" && !state?.read_only;

/** Have the server listen to the string while the page is in sight, and stop it otherwise. */
function tune() {
  clearTimeout(againTimer);
  const isOpen = started && pageNow() === "tuner" && !offline && !document.hidden;
  openSince = isOpen ? openSince ?? performance.now() : null;
  // Listening would end the recording, and one tap beside Ideas is too little for that. The server refuses it too, as
  // a phone that just woke up does not know yet what is recorded. But whoever is tuning goes on: with the pedal muted,
  // it must not get loud because of a tap on another phone.
  const isRecording = Boolean(recorder?.is_on) && !(isOpen && hearing);
  $("stop-and-tune").hidden = !isOpen || !isRecording;
  if (!isRecording) offerToStop();
  if (isOpen && isRecording) {
    stopHearing();
    drawPitch(null, "An idea is being recorded. Stop it to tune.");
    return;
  }
  if (!isOpen) {
    stopHearing();
    drawPitch(null, offline ? "The tuner needs your pedal, so it does not work offline." : NO_NOTE);
    return;
  }
  if (hearing) return;
  const rest = openSince + SURE - performance.now();
  muteDue = wantsMute() ? openSince + MUTED_BY : 0;
  if ((wantsMute() || player.playing) && rest > 0) {
    drawPitch(null, "Starting…");
    drawMute("off");
    againTimer = setTimeout(tune, rest);
    return;
  }
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  hearing = new WebSocket(`${scheme}://${location.host}/tuner?unless_recording=true`);
  drawMute("off");
  let isTold = false;
  const isGone = () => {
    stopHearing();
    if (!isTold) drawPitch(null, "The server does not answer.");
    againTimer = setTimeout(tune, TRY_AGAIN);
  };
  const waitForNews = () => {
    clearTimeout(newsTimer);
    newsTimer = setTimeout(isGone, NO_NEWS);
  };
  waitForNews();
  hearing.onopen = () => { if (wantsMute()) askMute(true); };
  hearing.onmessage = ({ data }) => {
    waitForNews();
    const heard = JSON.parse(data);
    isTold = Boolean(heard.problem);
    takePitch(heard);
  };
  hearing.onclose = isGone;
}
