/* The Remote storage page, for copies in S3. */

let remoteTimer = null; // looks again while the page is open

/** How copying goes, in words. */
function remoteInWords(remote) {
  if (!remote.can_copy) return "This server has a pretend pedal, so it has nothing to copy.";
  if (remote.restoring) return "Restoring.";
  if (!remote.enabled) return "Off.";
  if (remote.copying && !remote.waiting) return "Looking for new files…";
  if (remote.copying) return `Copying. ${plural(remote.waiting, "file")} to go.`;
  if (remote.problem) return `${remote.problem} It tries again every few minutes.`;
  if (remote.waiting) {
    return `Copying waits while something plays or is recorded. ${plural(remote.waiting, "file")} to go.`;
  }
  if (!remote.copied) return "On. There is nothing to copy yet.";
  const when = new Date(remote.last * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
  return `Up to date. ${plural(remote.copied, "file")} copied, the last on ${when}.`;
}

/** How bringing things back goes, or went. */
function restoredInWords({ restoring, waiting, restored, restore_problem: problem }) {
  if (restoring) return waiting ? `${plural(waiting, "file")} to go.` : "Looking for what is missing…";
  if (problem) return `${problem} What had arrived by then is here.`;
  if (restored === 0) return "Nothing was missing here.";
  return restored ? `Brought back ${plural(restored, "file")}. The backups are under Settings > Backups.` : "";
}

/** Which key the server gets in with. It never tells the secret. */
function keysInWords({ has_keys: hasKeys, key_id: id }) {
  if (id) return `Access key ID: ${id}.`;
  if (hasKeys) return "The server found a key on its own computer. One typed here goes first.";
  return "The server has no key yet.";
}

/** Show how it goes. What is typed into the form stays as it is. */
function drawRemote(remote) {
  write("remote-status", remoteInWords(remote));
  write("remote-restored", restoredInWords(remote));
  const { left_out: secret, unread } = remote;
  $("remote-left-out").hidden = !secret.length && !unread.length;
  write("remote-left-out", [
    secret.length && `Not copied, as there seems to be a password or a key in ${
      plural(secret.length, "file")}: ${secret.join(", ")}.`,
    unread.length && `Not copied, as the server cannot read ${
      plural(unread.length, "file")}: ${unread.join(", ")}.`,
    "All other files are copied as usual.",
  ].filter(Boolean).join(" "));
  $("copy-now").disabled = !remote.can_copy || !remote.enabled || remote.copying || remote.restoring;
  $("restore-remote").disabled = !remote.can_copy || !remote.bucket || !remote.has_keys || remote.restoring;
  const where = remote.endpoint ? `Files go to ${remote.endpoint}.` : "";
  write("remote-keys-now", `${keysInWords(remote)} ${where}`.trim());
  $("remove-keys").hidden = !remote.key_id;
  isRemoteStopped = remote.stopped;
  drawStopped();
  for (const part of ["key-id", "key-secret", "save-keys"]) $(part).disabled = !remote.can_copy;
}

/** Fill in the form, and keep looking how it goes. */
async function openRemote() {
  const remote = await ask("/remote");
  if (pageNow() !== "remote") return;
  if (!remote) return write("remote-status", "The server did not answer. Open this page again.");
  $("remote-enabled").value = remote.enabled ? "yes" : "no";
  $("restore-setup").hidden = !remote.has_setup;
  $("remote-bucket").value = remote.bucket && `arn:aws:s3:::${remote.bucket}`; // the server keeps only the name
  for (const part of ["region", "folder"]) $(`remote-${part}`).value = remote[part];
  drawRemote(remote);
  clearInterval(remoteTimer);
  remoteTimer = setInterval(lookAgain, 2000);
}

/** Say how it goes by now, until another page is opened. */
async function lookAgain() {
  if (pageNow() !== "remote") return clearInterval(remoteTimer);
  const remote = await ask("/remote");
  if (remote) drawRemote(remote);
}

/** Tell the server something about it, and show what it makes of that. Says whether it was taken. */
async function tellRemote(address, body) {
  try {
    const answer = await fetch(address, { method: "POST", headers: { "Content-Type": "application/json" }, body });
    const remote = await answer.json();
    // Not by whether it has a problem: that can also be from the last time it copied.
    if (answer.ok) drawRemote(remote);
    else say(remote.problem);
    return answer.ok;
  } catch {
    say("The server did not answer. Try again.");
    return false;
  }
}

$("copy-now").onclick = () => tellRemote("/remote/copy");
$("restore-remote").onclick = () => tellRemote("/remote/restore");
$("remote-form").onsubmit = async (event) => {
  event.preventDefault();
  const [bucket, region, folder] = ["bucket", "region", "folder"].map((part) => $(`remote-${part}`).value);
  const wanted = { enabled: $("remote-enabled").value === "yes", bucket, region, folder };
  $("save-remote").disabled = true;
  const [now, kept] = wanted.enabled ? await Promise.all([ask("/remote"), ask("/most-backups")]) : [];
  $("save-remote").disabled = false;
  if (wanted.enabled && !(now && kept)) return say("The server did not answer. Try again.");
  const isSamePlace = now?.enabled && now.bucket === bucket.replace("arn:aws:s3:::", "") && now.folder === folder;
  if (!kept?.most || isSamePlace) return saveRemote(wanted);
  // Copies from earlier can be there, and nobody can bring them back.
  $("fewer-copies-text").textContent = `Under Backups you chose to keep at most ${kept.most}. If this server`
    + " has more copies in this folder on S3, the oldest are deleted there soon after you save. This cannot be undone.";
  $("confirm-copies").onclick = () => {
    $("fewer-copies").close();
    saveRemote(wanted);
  };
  $("fewer-copies").showModal();
};
$("cancel-copies").onclick = () => $("fewer-copies").close();

/** Tell the server where to copy to, and whether. */
async function saveRemote(wanted) {
  $("save-remote").disabled = true;
  if (await tellRemote("/remote", JSON.stringify(wanted))) say("Saved.", true);
  $("save-remote").disabled = false;
}

$("keys-form").onsubmit = async (event) => {
  event.preventDefault();
  $("save-keys").disabled = true;
  const [id, secret] = ["key-id", "key-secret"].map((part) => $(part).value);
  const isSaved = await tellRemote("/remote/keys", JSON.stringify({ id, secret }));
  $("save-keys").disabled = false;
  if (!isSaved) return;
  $("keys-form").reset(); // it has no business staying on the phone
  say("Saved.", true);
};
$("remove-keys").onclick = () => $("forget").showModal();
$("cancel-forget").onclick = () => $("forget").close();
$("confirm-forget").onclick = () => {
  $("forget").close();
  tellRemote("/remote/keys", JSON.stringify({ id: "", secret: "" }));
};
