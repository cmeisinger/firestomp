/* Says which of the server's own files were damaged, such as after a power cut. */

/** What each has, by the name of the file. The first three come back from S3, the next two are about it. */
const KEPT_IN = {
  "favorites.json": "your favorites",
  "notes.json": "your notes",
  "tracks.json": "the list of tracks",
  "remote-storage.json": "the choices for Remote storage",
  "s3-keys.json": "the S3 key",
  "passcode.txt": "the passcode",
};
const ABOUT_S3 = ["remote-storage.json", "s3-keys.json"];
let damaged = []; // the names of those that nobody has seen yet

/** Ask for them. The server looks only when it starts, so once for each connection is enough. */
async function askForDamage() {
  damaged = await ask("/damaged") ?? [];
  if (state) drawDamage();
}

/** Say on the Live page what is missing since then, and what to do about it. */
function drawDamage() {
  $("damaged").hidden = offline || !damaged.length;
  if ($("damaged").hidden) return;
  const isPasscode = damaged.includes("passcode.txt");
  const isAboutS3 = damaged.some((name) => ABOUT_S3.includes(name));
  const isList = damaged.some((name) => name !== "passcode.txt" && !ABOUT_S3.includes(name));
  const what = new Intl.ListFormat("en").format(damaged.map((name) => KEPT_IN[name]));
  const words = [`Firewalker could not read ${what}, maybe after a power cut. It started without them.`];
  if (isAboutS3) words.push("Nothing is copied to S3 until you fill in Remote storage again.");
  if (isList) words.push(`${isAboutS3 ? "Then" : "If you copy to S3,"} Restore from S3 brings back what is there.`);
  if (isPasscode) words.push("There is a new passcode.");
  write("damaged-text", words.join(" "));
  $("damaged-storage").hidden = !isAboutS3 && !isList;
  $("damaged-seen").hidden = state.read_only;
}

$("damaged-storage").onclick = () => openPage("remote");
$("damaged-seen").onclick = async () => {
  const answer = await fetch("/damaged", { method: "POST" }).catch(() => null);
  if (!answer?.ok) return say("The server did not take that. Try again.");
  damaged = [];
  drawDamage();
};
