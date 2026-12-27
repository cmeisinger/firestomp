/* The Firmware page. */

let newest = null; // the newest firmware there is, once looked up

/** Whether a version comes after another one, by the numbers that both have. */
function isLater(one, other) {
  const [ours, theirs] = [one, other].map((version) => version.split(".").map(Number));
  const place = theirs.findIndex((number, index) => index < ours.length && number !== ours[index]);
  return place >= 0 && ours[place] > theirs[place];
}

/** Which version the pedal has, and how the newest one compares. */
function drawFirmware() {
  const { firmware } = state;
  let words = "The pedal did not say which version it has.";
  if (offline) words = "Connect to the pedal to see which version it has.";
  else if (firmware) words = `Your pedal has version ${firmware}.`;
  write("firmware-now", words);
  $("firmware-steps").hidden = !newest || !firmware || !isLater(newest.version, firmware);
  if (!newest) return;
  const { version, released } = newest;
  const day = released && new Date(`${released}T12:00`).toLocaleDateString([], { dateStyle: "medium" });
  const about = day ? `${version}, released ${day}` : version;
  if (!firmware) write("firmware-newest", `The newest is ${about}.`);
  else if (isLater(version, firmware)) write("firmware-newest", `There is a newer one: ${about}.`);
  else write("firmware-newest", `That is up to date. The newest is ${about}.`);
}

$("check-firmware").onclick = async () => {
  $("check-firmware").disabled = true;
  write("firmware-newest", "Looking on Line 6’s website…");
  const answer = await askForFile("/firmware");
  $("check-firmware").disabled = false;
  write("firmware-newest", "");
  if (answer) newest = JSON.parse(answer);
  drawFirmware();
};
