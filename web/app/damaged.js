/* Says which of the server's own files were damaged, such as after a power cut. */

/** What each has, by the name of the file. */
const KEPT_IN = {
  "favorites.json": "your favorites",
  "notes.json": "your notes",
  "blocks.json": "your kept blocks",
  "setlists.json": "your set lists",
  "tracks.json": "the list of tracks",
  "ideas.json": "the list of ideas",
  "remote-storage.json": "the choices for Remote storage",
  "s3-keys.json": "the S3 key",
  "passcode.txt": "the passcode",
};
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
  const has = (name) => damaged.includes(name);
  const isKey = has("s3-keys.json");
  const isAboutS3 = isKey || has("remote-storage.json");
  const isList = ["favorites.json", "notes.json", "blocks.json", "setlists.json", "tracks.json"].some(has);
  const what = new Intl.ListFormat("en").format(damaged.map((name) => KEPT_IN[name]));
  const words = [`Firewalker could not read ${what} when it started. A power cut can cause that.`];
  if (has("remote-storage.json")) {
    words.push("Nothing is copied to S3 until you set up Remote storage again,"
      + ` with ${isKey ? "the key and " : ""}the same bucket and folder.`);
  } else if (isKey) words.push("Nothing is copied to S3 until you type in the key again under Remote storage.");
  if (isList) {
    words.push(isAboutS3 ? "After that, Restore from S3 on the same page brings back what was copied."
      : "If you copy to S3, tap Remote storage, then Restore from S3. Otherwise add what is missing again.");
  }
  if (has("ideas.json")) words.push("Your ideas are still there, but without their names and presets.");
  if (has("passcode.txt")) words.push("There is a new passcode, which every phone has to enter once.");
  write("damaged-text", words.join(" "));
  $("damaged-storage").hidden = !isAboutS3 && !isList;
  $("damaged-seen").classList.toggle("go", $("damaged-storage").hidden);
  $("damaged-seen").hidden = state.read_only;
}

$("damaged-storage").onclick = () => openPage("remote");
$("damaged-seen").onclick = async () => {
  const answer = await fetch("/damaged", { method: "POST" }).catch(() => null);
  if (!answer?.ok) return say("The server did not take that. Try again.");
  damaged = [];
  drawDamage();
};
