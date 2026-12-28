/* The page that asks for Line 6's files, in place of the app while the server has none. src/line6.rs takes them in. */

const $ = (id) => document.getElementById(id);
/** The files with names of their own. src/line6.rs has the same list, and refuses everything else. */
const SINGLE = ["HX_ModelCatalog.json", "HelixControls.json", "Helix.sym"];
const isNeeded = (name) =>
  SINGLE.includes(name) || /^[^/]+\.models$/.test(name) || /^icons_models\/[^/]+\.png$/.test(name);
const TRIES = 4; // for each file, as Wi-Fi can lose one
const LOOK = 1500; // how often to see whether the app is there, in milliseconds
const LOST = "The server did not answer. Try again.";

let chosen = []; // the files to copy, each with its name in HX Edit's folder
let isCopying = false;
/** The number of the copy begun here before, also before this page was loaded again. A new one takes its place. */
let last = recall();

/** Not every browser lets a page keep something. Then it has to wait until the server gives up on the other copy. */
function recall() {
  try { return JSON.parse(sessionStorage.getItem("copy")); } catch { return null; }
}

/** Also for when this page is loaded again. */
function remember(number) {
  last = number;
  try { sessionStorage.setItem("copy", JSON.stringify(number)); } catch { /* see above */ }
}

const wait = (time) => new Promise((done) => { setTimeout(done, time); });
const make = (tag, properties) => Object.assign(document.createElement(tag), properties);
/** An iPad says that it is a Mac, but no Mac can be touched. */
const isPhone = /iPhone|iPad|Android/.test(navigator.userAgent)
  || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);

/** Show what can be done here, or ask for the passcode first. */
async function show() {
  const response = await fetch("/line6").catch(() => null);
  if (response?.status === 401) {
    askPasscode();
    return;
  }
  const { problem } = response?.ok ? await response.json() : {};
  $("broken").hidden = !problem;
  $("broken").textContent = `There are files already, but they cannot be used. ${problem}`;
  $("on-a-phone").hidden = !isPhone;
  document.querySelector(".address").textContent = location.origin;
  $("copy").hidden = isPhone;
}

/** Go to the app as soon as it is there. Another device may have copied the files. */
async function waitForApp() {
  for (;;) {
    await wait(LOOK);
    const response = await fetch("/line6").catch(() => null);
    if (response?.status === 404) {
      location.reload();
      return;
    }
  }
}

/** Only needed if the server was told to ask for it. */
function askPasscode() {
  const input = make("input", { inputMode: "numeric", autocomplete: "off", maxLength: 20, ariaLabel: "Passcode" });
  const problem = make("p", { role: "status" });
  const form = make("form", { id: "sign-in", className: "sign-in" });
  form.append(
    make("h1", { textContent: "Passcode" }),
    make("p", { textContent: "It is in the file passcode.txt on the server." }),
    input,
    make("button", { textContent: "Continue" }),
    problem,
  );
  form.onsubmit = async (event) => {
    event.preventDefault();
    const response = await fetch("/passcode", { method: "POST", body: input.value }).catch(() => null);
    if (response?.ok) {
      form.remove();
      $("setup").hidden = false;
      show();
      return;
    }
    problem.textContent = response ? "That is not the passcode." : LOST;
    input.select();
  };
  $("setup").hidden = true;
  document.body.append(form);
}

/** What is needed of a folder that somebody chose. HX Edit's may also be somewhere inside of it. */
function findFiles(files) {
  const all = files.map((file) => ({ file, path: file.webkitRelativePath }));
  const [first] = all.filter(({ path }) => path.endsWith(`/${SINGLE[0]}`))
    .sort((a, b) => a.path.length - b.path.length);
  if (!first) throw new Error("HX Edit's files are not in that folder. Choose another one.");
  const top = first.path.slice(0, -SINGLE[0].length);
  // Its ranges are not those of a real pedal.
  if (all.some(({ path }) => path === `${top}PRACTICE-SET`)) {
    throw new Error("That is the practice set of Firewalker, not HX Edit. Choose another folder.");
  }
  return all.filter(({ path }) => path.startsWith(top))
    .map(({ file, path }) => ({ file, name: path.slice(top.length) }))
    .filter(({ name }) => isNeeded(name));
}

/** Let nobody press what cannot work now. */
function draw() {
  $("go").disabled = isCopying || !chosen.length || !$("agreed").checked;
  $("choose").disabled = $("agreed").disabled = $("pretend").disabled = isCopying;
  $("progress").hidden = !isCopying;
}

/** Send something, again if it gets lost. Gives the answer, and throws what is wrong as a sentence. */
async function send(path, body) {
  for (let left = TRIES; left > 0; left -= 1) {
    const response = await fetch(path, { method: "POST", body }).catch(() => null);
    if (response?.ok) return response;
    const { problem } = (await response?.json().catch(() => null)) ?? {};
    if (problem) throw new Error(problem);
    if (left > 1) await wait(LOOK);
  }
  throw new Error(LOST);
}

/** Copy all of them, one after the other. The server uses them only if every one has arrived. */
async function copy() {
  $("progress").value = 0;
  $("state").textContent = "Copying… Leave this page open.";
  const files = chosen.map(({ name, file }) => ({ name, size: file.size }));
  const wanted = { agreed: $("agreed").checked, instead_of: last, files };
  remember((await (await send("/line6", JSON.stringify(wanted))).json()).id);
  for (const [number, { file }] of chosen.entries()) {
    await send(`/line6/${last}/${number}`, file);
    $("progress").value = (number + 1) / chosen.length;
  }
  $("state").textContent = "Checking the files…";
  await send(`/line6/${last}/done`);
  $("state").textContent = "All files are copied. The app opens in a moment.";
}

$("choose").onclick = () => $("folder").click();
$("agreed").onchange = draw;
$("folder").onchange = () => {
  try {
    chosen = findFiles([...$("folder").files]);
    $("found").textContent = `Found ${chosen.length} files to copy.`;
  } catch (error) {
    chosen = [];
    $("found").textContent = error.message;
  }
  draw();
};
$("copy").onsubmit = async (event) => {
  event.preventDefault();
  isCopying = true;
  draw();
  try {
    await copy();
  } catch (error) {
    $("state").textContent = error.message;
    isCopying = false;
    draw();
  }
};
$("pretend").onclick = async () => {
  try {
    await send("/line6/pretend");
    $("pretending").textContent = "The app opens in a moment.";
  } catch (error) {
    $("pretending").textContent = error.message;
  }
};

show();
waitForApp();
