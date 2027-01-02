/* Ideas on S3: the page with the copies there, and what the Ideas page knows about them. */

let copies = { can_look: false, whole: [], partly: [] }; // what the server has copied, by its own record
let copiesTimer = null; // asks again while the Ideas page is open
let ideasThere = null; // what was found on S3 the last time, once it was

const isOnS3 = ({ id }) => copies.whole.includes(id);

/** Find out which ideas were copied. This does not ask S3, so it is quick. */
async function lookForCopies() {
  copies = await ask("/remote/ideas/known") ?? copies;
}

/** Keep the marks on the Ideas page up to date for as long as it is open. */
async function openIdeas() {
  clearInterval(copiesTimer);
  const look = async () => {
    if (pageNow() !== "ideas") return clearInterval(copiesTimer);
    if (offline || document.hidden) return;
    await lookForCopies();
    drawIdeas();
  };
  copiesTimer = setInterval(look, 10000);
  await look();
}

/** Where the copies of the ideas are, in words. */
function copiesInWords() {
  const count = ideas.filter(isOnS3).length;
  if (!count) return "Ideas are only on the server, with no other copy. Download the ones you want to keep.";
  if (count === ideas.length) return "All ideas here have a copy on S3.";
  return "Ideas marked “on S3” have a copy there. The others are only on the server so far.";
}

/** Ask for something about the ideas there. Gives the answer if it worked. Otherwise it says why not, in words. */
async function askS3(address, options) {
  const silent = { problem: "The server did not answer. Try again." };
  try {
    const answer = await fetch(address, { ...OWN_MARK, ...options });
    return answer.ok ? { answer } : await answer.json().catch(() => silent);
  } catch {
    return silent;
  }
}

/** Look at what is there, each time the page is opened. */
async function openS3Ideas() {
  ideasThere = null;
  $("s3-idea-list").replaceChildren();
  if (offline) return write("s3-ideas-note", "The server gets your ideas from S3, so this does not work offline.");
  write("s3-ideas-note", "Looking on S3…");
  const { answer, problem } = await askS3("/remote/ideas");
  const found = await answer?.json().catch(() => null);
  if (pageNow() !== "s3-ideas") return;
  if (!found) return write("s3-ideas-note", problem ?? "The server did not answer. Try again.");
  ideasThere = found.ideas;
  drawS3Ideas();
}

/** What to call an idea there. */
const nameThere = ({ about }) => (about ? ideaName(about) : "Unknown idea");

/** What else there is to say about it. */
function aboutThere({ about, bytes, has_sound: hasSound, is_here: isHere }) {
  return [
    about ? clock(about.seconds) : "its name is missing",
    about && aboutIdea(about),
    !hasSound && "without its sound",
    inMegabytes(bytes / 1e6),
    isHere ? "also on the server" : "only on S3",
  ].filter(Boolean).join(" · ");
}

/** Draw the list of what is there. */
function drawS3Ideas() {
  write("s3-ideas-note", ideasThere.length
    ? `${plural(ideasThere.length, "idea")} on S3. Tap one to download or delete it. To hear it, download it first.`
    : "There are no ideas on S3 yet. While Remote storage is on, the server copies new ones within a few minutes.");
  const giveBack = keepFocus($("s3-idea-list"));
  $("s3-idea-list").replaceChildren(...ideasThere.map((idea) => element(
    "button",
    { type: "button", ariaHasPopup: "dialog", onclick: () => openS3Idea(idea) },
    element("span", { textContent: nameThere(idea) }),
    element("span", { className: "what", textContent: aboutThere(idea) }),
  )));
  giveBack();
}

/** Have the phone keep one of the two sounds from there. Whether that works is found out first, as the browser would
 *  otherwise keep a file with the refusal in it. */
async function downloadFromS3(idea, which, words) {
  $("s3-idea").close();
  say("Asking S3 for it…");
  const address = `/remote/ideas/${idea.id}/${which}`;
  const stop = new AbortController();
  const { answer, problem } = await askS3(address, { signal: stop.signal });
  if (!answer) return say(problem);
  stop.abort(); // the browser fetches it again, and shows how far it is
  say("The download has begun.", true);
  saveSound(address, `${nameThere(idea)} ${words}`);
}

/** Offer what can be done with an idea there. */
function openS3Idea(idea) {
  const { id, has_sound: hasSound, has_guitar: hasGuitar, is_here: isHere } = idea;
  $("s3-idea-title").textContent = nameThere(idea);
  $("s3-idea-about").textContent = aboutThere(idea);
  $("s3-sound").hidden = !hasSound;
  $("s3-guitar").hidden = !hasGuitar;
  $("s3-sound").onclick = () => downloadFromS3(idea, "sound", "sound");
  $("s3-guitar").onclick = () => downloadFromS3(idea, "guitar", "guitar only");
  $("delete-s3-idea").onclick = () => {
    $("s3-idea").close();
    $("forget-s3-title").textContent = `Delete ${nameThere(idea)} from S3?`;
    $("forget-s3-text").textContent = isHere
      ? "It stays on the server, and is not copied to S3 again."
      : "The server does not have it any more, so this may be the only copy. This cannot be undone.";
    $("confirm-forget-s3").onclick = async () => {
      $("forget-s3").close();
      const problem = await deleteFromS3(id);
      if (problem) return say(problem);
      say("Deleted from S3.", true);
      ideasThere = ideasThere?.filter((other) => other.id !== id);
      if (ideasThere && pageNow() === "s3-ideas") drawS3Ideas();
    };
    $("forget-s3").showModal();
  };
  $("s3-idea").showModal();
}
$("close-s3-idea").onclick = () => $("s3-idea").close();
$("cancel-forget-s3").onclick = () => $("forget-s3").close();

/** Delete an idea there. Gives what went wrong, if anything did. */
async function deleteFromS3(id) {
  const headers = { ...OWN_MARK.headers, "Content-Type": "application/json" };
  const { problem } = await askS3("/remote/ideas/delete", { method: "POST", headers, body: JSON.stringify({ id }) });
  return problem;
}

/** Ask before an idea goes from the server, and whether the copy on S3 should go, too. */
async function askWhatToDelete(idea) {
  const { id } = idea;
  await lookForCopies(); // it may have been copied a moment ago
  const isThere = [...copies.whole, ...copies.partly].includes(id);
  $("forget-idea-title").textContent = `Delete ${ideaName(idea)}?`;
  $("forget-idea-text").textContent = isThere
    ? "Should the copy on S3 go, too? What you delete cannot be brought back."
    : "Both the sound and the guitar are removed from the server. This cannot be undone.";
  $("confirm-forget-idea").textContent = isThere ? "Only from the server" : "Delete";
  $("forget-both").hidden = !isThere;
  $("confirm-forget-idea").onclick = () => {
    $("forget-idea").close();
    send({ type: "delete_idea", id });
  };
  $("forget-both").onclick = async () => {
    $("forget-idea").close();
    // There first. If that goes wrong, it can be tried again from here.
    const problem = await deleteFromS3(id);
    if (problem) return say(`${problem} The idea is still on the server.`);
    send({ type: "delete_idea", id });
  };
  $("forget-idea").showModal();
}
