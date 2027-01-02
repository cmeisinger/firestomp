/* Ideas on S3: the page with the copies there, and what the Ideas page knows about them. */

// What the server knows by itself: which ideas it has copied, and which it is bringing back.
let copies = { can_look: false, is_copying: false, whole: [], partly: [], coming: [], problem: null };
const LONGEST_WAIT = 5000; // for S3 to say whether it has a copy, in ms, which is as long as a message stays
let comingTimer = null; // asks again while ideas come back and the page with them is open
const comingBack = new Set(); // the ids of those that somebody here waits for
let forgetting = 0; // goes up with each question about deleting, as only the last one counts
let copiesTimer = null; // asks again while the Ideas page is open

const isOnS3 = ({ id }) => copies.whole.includes(id);
const isHere = ({ id }) => ideas.some((idea) => idea.id === id);

/** Find out which ideas were copied. This does not ask S3, so it is quick. */
async function lookForCopies() {
  copies = await ask("/remote/ideas/known") ?? copies;
}

/** Keep the marks on the Ideas page up to date for as long as it is open. */
async function openIdeas() {
  clearInterval(copiesTimer);
  copiesTimer = setInterval(markCopies, 10000);
  await markCopies();
}

/** Mark the ideas that are on S3 by now, until another page is opened. */
async function markCopies() {
  if (pageNow() !== "ideas") return clearInterval(copiesTimer);
  if (offline || document.hidden) return;
  await lookForCopies();
  drawIdeas();
}

/** Where the copies of the ideas are, in words. */
function copiesInWords() {
  const count = ideas.filter(isOnS3).length;
  if (count === ideas.length) return "All ideas here have a copy on S3.";
  if (copies.is_copying) {
    const isLeftOut = ideas.some(({ id }) => copies.not_copied?.includes(id));
    return "New ideas are copied to S3 within a few minutes. Those marked “on S3” are there already."
      + (isLeftOut ? " One that you deleted from S3 is not copied again." : "");
  }
  if (!count) return "Ideas are only on the server, with no other copy. Download the ones you want to keep.";
  return "Ideas marked “on S3” have a copy there. The others are only on the server. Download the ones you want to"
    + " keep.";
}

/** Ask for something about the ideas there. Gives what `take` makes of the answer, or a `problem` in words. */
async function askS3(address, take, options) {
  try {
    const answer = await fetch(address, { ...OWN_MARK, ...options });
    return await (answer.ok ? take(answer) : answer.json());
  } catch {
    return { problem: "The server did not answer. Try again." };
  }
}

/** Tell the server to do something with an idea there. Gives what went wrong, if anything did. */
async function tellS3(what, id) {
  const headers = { ...OWN_MARK.headers, "Content-Type": "application/json" };
  const wanted = { method: "POST", headers, body: JSON.stringify({ id }) };
  const { problem } = await askS3(`/remote/ideas/${what}`, () => ({}), wanted);
  return problem;
}

/** Look at what is there, each time the page is opened. */
function openS3Ideas() {
  comingBack.clear();
  $("s3-idea-list").replaceChildren();
  write("s3-ideas-status", "");
  if (offline) return write("s3-ideas-note", "The server gets your ideas from S3, so this does not work offline.");
  write("s3-ideas-note", "Looking on S3…");
  watchComing();
  return listS3Ideas();
}

/** Fetch the list of what is there. */
async function listS3Ideas() {
  const { ideas: found, problem } = await askS3("/remote/ideas", (answer) => answer.json());
  if (pageNow() !== "s3-ideas") return;
  if (problem) return write("s3-ideas-note", problem);
  drawS3Ideas(found);
}

/** Say how it goes for as long as ideas come back. */
async function watchComing() {
  clearInterval(comingTimer);
  comingTimer = setInterval(lookWhatComes, 2000);
  await lookWhatComes();
}

/** Say which ideas are still to come, and when the last one has. */
async function lookWhatComes() {
  if (pageNow() !== "s3-ideas") return clearInterval(comingTimer);
  await lookForCopies();
  const count = copies.coming.length;
  if (count) {
    for (const id of copies.coming) comingBack.add(id);
    write("s3-ideas-status", `Copying ${plural(count, "idea")} back to the server. This waits while something plays or`
      + " is recorded.");
    return;
  }
  clearInterval(comingTimer);
  const wanted = [...comingBack];
  comingBack.clear();
  if (wanted.length) await listS3Ideas();
  // The server forgets what was to come if it starts again.
  const isBack = wanted.every((id) => isHere({ id }));
  const problem = copies.problem ?? (isBack ? null : "Try again.");
  if (problem) write("s3-ideas-status", `An idea did not come back. ${problem}`);
  else if (!wanted.length) write("s3-ideas-status", "");
  else write("s3-ideas-status", "Done. Under Ideas, you can play or download what came back.");
}

/** Have an idea come back to the server. There it can be played and downloaded like any other. */
async function bringBack(idea) {
  $("s3-idea").close();
  const problem = await tellS3("restore", idea.id);
  if (problem) return say(problem);
  comingBack.add(idea.id);
  if (pageNow() === "s3-ideas") await watchComing();
}

/** What to call an idea there. */
const nameThere = ({ about }) => (about ? ideaName(about) : "Unknown idea");

/** What else there is to say about it. */
function aboutThere(idea) {
  const { about, bytes, has_sound: hasSound } = idea;
  return [
    about ? clock(about.seconds) : "its name is missing",
    about && aboutIdea(about),
    !hasSound && "without its sound",
    inMegabytes(bytes / 1e6),
    isHere(idea) ? "also on the server" : "only on S3",
  ].filter(Boolean).join(" · ");
}

/** Draw the list of what is there. */
function drawS3Ideas(ideasThere) {
  write("s3-ideas-note", ideasThere.length
    ? `${plural(ideasThere.length, "idea")} on S3. Tap one to copy it back to the server or to delete it.`
    : "There are no ideas on S3 yet. While Remote storage is on, the server copies new ones within a few minutes.");
  $("s3-idea-list").replaceChildren(...ideasThere.map((idea) => element(
    "button",
    { type: "button", ariaHasPopup: "dialog", onclick: () => openS3Idea(idea) },
    element("span", { textContent: nameThere(idea) }),
    element("span", { className: "what", textContent: aboutThere(idea) }),
  )));
}

/** Offer what can be done with an idea there. */
function openS3Idea(idea) {
  const { id, has_sound: hasSound } = idea;
  $("s3-idea-title").textContent = nameThere(idea);
  $("s3-idea-about").textContent = aboutThere(idea);
  $("s3-bring-back").hidden = !hasSound || isHere(idea); // nobody could play one without its sound
  $("s3-bring-back").onclick = () => bringBack(idea);
  $("delete-s3-idea").onclick = () => {
    $("s3-idea").close();
    $("forget-s3-title").textContent = `Delete ${nameThere(idea)} from S3?`;
    // By now somebody can have deleted it from the server.
    const wasHere = isHere(idea);
    $("forget-s3-text").textContent = wasHere
      ? "It stays on the server, and is not copied to S3 again."
      : "The server does not have it, so this may be the only copy. This cannot be undone.";
    $("confirm-forget-s3").onclick = async () => {
      $("forget-s3").close();
      if (isLate()) { // nobody knows what the server has by now
        say("The server is not answering right now, so nothing was deleted. Try again.");
        return;
      }
      if (wasHere && !isHere(idea)) { // no other copy is left, and the question said that there is one
        say("Somebody deleted this idea from the server meanwhile, so nothing was deleted. Look again.");
        openS3Ideas();
        return;
      }
      say("Deleting…", true);
      const problem = await tellS3("delete", id);
      if (problem) return say(problem);
      say("Deleted from S3.", true);
      if (pageNow() === "s3-ideas") openS3Ideas();
    };
    $("forget-s3").showModal();
  };
  $("s3-idea").showModal();
}
$("close-s3-idea").onclick = () => $("s3-idea").close();
$("cancel-forget-s3").onclick = () => $("forget-s3").close();

/** Ask S3 what there is of an idea. */
const lookFor = (id) => askS3(`/remote/ideas/${id}`, (answer) => answer.json(),
  { signal: AbortSignal.timeout(LONGEST_WAIT) });

/** What is lost with an idea that goes from the server, by what there is of it on S3. */
function forgetInWords({ is_there: isThere, is_whole: isWhole, problem }) {
  if (problem) {
    return "S3 did not say whether it has a copy. This deletes the idea from the server, and cannot be undone.";
  }
  if (isWhole) {
    return "Should the copy on S3 go, too? If it stays, you can copy the idea back from there. If both go, this cannot"
      + " be undone.";
  }
  if (isThere) return "Only a part of it is on S3. Without the one on the server, you cannot get all of it back.";
  return "Both the sound and the guitar are removed from the server. This cannot be undone.";
}

/** Ask before an idea goes from the server, and whether the copy on S3 should go, too. */
async function askWhatToDelete(idea) {
  const { id } = idea;
  forgetting += 1;
  const turn = forgetting;
  let there = {};
  if (!copies.can_look) await lookForCopies(); // it may only not be known yet
  if (copies.can_look) {
    // Its mark is not enough: another server or somebody at Amazon can have deleted the copy.
    say("Checking whether S3 has a copy…", true);
    there = await lookFor(id);
    if (turn === forgetting) $("message").hidden = true;
  }
  // Not over another question, or in place of a newer one.
  if (turn !== forgetting || pageNow() !== "ideas" || document.querySelector("dialog[open]")) return;
  const isThere = Boolean(there.is_there);
  $("forget-idea-title").textContent = `Delete ${ideaName(idea)}?`;
  $("forget-idea-text").textContent = forgetInWords(there);
  $("forget-idea-choices").className = isThere ? "stack" : "pair";
  $("confirm-forget-idea").textContent = isThere ? "Only from the server" : "Delete";
  $("forget-both").hidden = !isThere;
  $("confirm-forget-idea").onclick = async () => {
    $("forget-idea").close();
    if (there.is_whole) { // the question said that it can be copied back from there
      say("Checking whether S3 still has the copy…", true);
      const { is_whole: isWhole, problem } = await lookFor(id);
      if (problem) return say("S3 did not say whether it still has the copy, so nothing was deleted. Try again.");
      if (!isWhole) {
        return say("S3 no longer has all of this idea, so nothing was deleted. Tap Delete again to see what is left.");
      }
      $("message").hidden = true;
    }
    send({ type: "delete_idea", id });
  };
  $("forget-both").onclick = async () => {
    $("forget-idea").close();
    say("Deleting…", true);
    // There first. If that goes wrong, it can be tried again from here.
    const problem = await tellS3("delete", id);
    if (problem) return say(`${problem} The idea is still on the server.`);
    if (send({ type: "delete_idea", id })) forgotten = id;
  };
  $("forget-idea").showModal();
}
