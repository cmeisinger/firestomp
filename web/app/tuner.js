/* The Tuner page. */

const NOTES = ["C", "D♭", "D", "E♭", "E", "F", "G♭", "G", "A♭", "A", "B♭", "B"];
const IN_TUNE = 3; // hundredths of the way to the next note. Few people hear less.
const STILL_IN_TUNE = 5; // a string moves a little while it rings, and that should not flicker
const LINGER = 1000; // how long a note stays after the string is quiet
const NO_NOTE = "Play one string.";
const TRY_AGAIN = 3000; // such as after the pedal was switched on
const NO_NEWS = 5000; // the server says something many times a second, so by then it is gone

let hearing = null; // the connection that says what the server hears, while the page is open
let rightNote = null; // the note that is in tune now, with its octave
let quietTimer = 0;
let againTimer = 0;
let newsTimer = 0;

/** The note that is nearest to so many waves per second, and how far off it is, in hundredths. */
function nearestNote(hz) {
  const exact = 69 + 12 * Math.log2(hz / 440);
  const nearest = Math.round(exact);
  return { name: NOTES[nearest % 12], octave: Math.floor(nearest / 12) - 1, off: (exact - nearest) * 100 };
}

/** Show a note, or none, and say something about it. */
function drawPitch(note, words) {
  clearTimeout(quietTimer);
  quietTimer = 0;
  $("tuner-note").replaceChildren(...note ? [note.name, element("sub", { textContent: note.octave })] : ["–"]);
  $("tuner-scale").classList.toggle("quiet", !note);
  $("tuner-scale").style.setProperty("--off", note ? clamp(note.off / 50, -1, 1) : 0);
  if (!note) rightNote = null;
  $("tuner").classList.toggle("right", Boolean(rightNote));
  write("tuner-words", words);
}

const MUTE_NOTES = {
  off: "This page is not muting the pedal. Damp the strings before you mute, or it can crackle.",
  on: "Your sound comes back when you leave this page.",
  silent: "The pedal is silent already, so there is nothing to mute. Its own tuner may be open.",
  failed: "The pedal did not go silent, so you are still heard. Its own tuner may be set to let the sound through.",
};

/** Show whether the pedal is muted. Without a connection it is not. */
function drawMute(mute) {
  const isOn = mute === "on";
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
};

/** Take in what the server hears. */
function takePitch({ hz, problem, mute = "off" }) {
  drawMute(mute);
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
  drawMute("off");
}

/** Have the server listen to the string while the page is in sight, and stop it otherwise. */
function tune() {
  clearTimeout(againTimer);
  if (!started || pageNow() !== "tuner" || offline || document.hidden) {
    stopHearing();
    drawPitch(null, offline ? "The tuner needs your pedal, so it does not work offline." : NO_NOTE);
    return;
  }
  if (hearing) return;
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  hearing = new WebSocket(`${scheme}://${location.host}/tuner`);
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
  // Whoever muted it the last time wants that again.
  hearing.onopen = () => { if (recall("mute-tuner") === "yes" && !state?.read_only) askMute(true); };
  hearing.onmessage = ({ data }) => {
    waitForNews();
    const heard = JSON.parse(data);
    isTold = Boolean(heard.problem);
    takePitch(heard);
  };
  hearing.onclose = isGone;
}
