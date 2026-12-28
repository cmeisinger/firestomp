/* The page about the computer that the server runs on: the processor and the memory, and all else if wanted. */

/** In the order the server says them. */
const USAGE = ["ago", "app_busy", "all_busy", "app_memory", "all_memory", "temperature"];
/** Two samples further apart, in seconds, have a time between them in which the app was not running. */
const GAP = 150;
const LOST_USAGE = "The server does not answer. Trying again…"; // what is there stays, and gets older
const LOOK_AGAIN = 5; // how often to ask for everything else, in seconds
const spans = [...$("spans").children];
let usageTimer = 0;
let usage = null; // the last answer of the server, and when it came
let isUsageLost = false; // whether the server did not answer after that
let resourcesTimer = 0;
let showsAll = recall("all-resources") === "yes";
let usageHours = 1; // how far back the page looks

/** Ask what was used, now and again when the next minute has been measured. */
async function openUsage() {
  clearTimeout(usageTimer);
  const told = await ask("/usage");
  if (pageNow() !== "usage") return;
  clearTimeout(usageTimer); // of another one that was quicker
  if (told) usage = { ...told, came: Date.now() };
  isUsageLost = !told;
  drawUsage();
  if (told && !told.samples) return; // it never will
  const last = told?.samples.at(-1);
  usageTimer = setTimeout(openUsage, last ? clamp(61 - last[0], 3, 61) * 1000 : 3000);
}

/** Show the last answer, as far back as was chosen. */
function drawUsage() {
  for (const button of spans) button.ariaPressed = String(Number(button.dataset.hours) === usageHours);
  const isLinux = Boolean(usage?.samples);
  const isEmpty = !usage?.samples?.length;
  $("trends").hidden = $("temperature").hidden = isEmpty;
  $("all-resources").hidden = !isLinux;
  $("all-resources").ariaChecked = String(showsAll);
  write("all-resources-state", showsAll ? "On" : "Off");
  $("resources").hidden = !isLinux || !showsAll;
  write("usage-status", isUsageLost ? LOST_USAGE
    : !isLinux ? "This only works when the server is a Raspberry Pi or another computer with Linux."
      : isEmpty ? "The app has just started. This begins in a minute." : "");
  if (isEmpty) return;
  const { cores } = usage;
  write("usage-cores", cores === 1 ? "The average of each minute. 100% means that it was busy all the time."
    : `The average of each minute. 100% means that all ${cores} cores were busy, and one of them is `
      + `${Math.round(100 / cores)}%.`);
  write("usage-memory", `How much of the ${inMegabytes(usage.memory)} was in use. Measured once a minute.`);
  write("usage-helpers", usage.with_helpers
    ? "The app includes the programs that it starts, such as the one that plays the tracks."
    : "The app is without the programs that it starts, such as the one that plays the tracks.");
  for (const trend of $("usage").querySelectorAll(".trend")) drawTrend(trend);
}

/** Draw one line, and say what it is now and what it was at most. It is gone if the computer does not tell. */
function drawTrend(trend) {
  const { of } = trend.dataset;
  const place = USAGE.indexOf(of);
  const seconds = usageHours * 3600;
  const since = (Date.now() - usage.came) / 1000; // since the answer
  const known = usage.samples.filter((sample) => sample[place] !== null)
    .map((sample) => [sample[0] + since, sample[place]]);
  trend.hidden = !known.length;
  if (!known.length) return;
  const samples = known.filter(([ago]) => ago <= seconds);
  const say = { busy: inPercent, memory: inMegabytes }[of.split("_")[1]] ?? inDegrees;
  const part = (kind) => trend.querySelector(`.trend-${kind}`);
  const highest = Math.max(0, ...samples.map(([, value]) => value));
  // There is no more memory than that, so it also shows how much is left.
  const top = of === "all_memory" ? Math.max(usage.memory, highest) : roundUp(highest);
  part("now").textContent = samples.length && samples.at(-1)[0] < GAP ? say(samples.at(-1)[1]) : "not known";
  part("highest").textContent = `Highest: ${say(highest)}`;
  part("top").textContent = say(top);
  part("from").textContent = usageHours === 1 ? "1 hour ago" : `${usageHours} hours ago`;
  const points = samples.map(([ago, value]) =>
    `${Math.round(1000 - ago / seconds * 1000)} ${(100 - value / top * 100).toFixed(1)}`);
  const isEnd = (i) => i === samples.length - 1 || samples[i][0] - samples[i + 1][0] > GAP;
  const isStart = (i) => i === 0 || isEnd(i - 1);
  // The last one of a piece twice, or a single one would not show.
  trend.querySelector("path").setAttribute("d", points.map((point, i) =>
    `${isStart(i) ? "M" : "L"}${point}${isEnd(i) ? `L${point}` : ""}`).join(""));
}

/** Ask for everything else, now and again while the page is open. */
async function openResources() {
  clearTimeout(resourcesTimer);
  const isWanted = () => showsAll && pageNow() === "usage";
  if (!isWanted()) return;
  const told = await ask("/resources");
  if (!isWanted()) return;
  clearTimeout(resourcesTimer);
  write("resources-status", told ? "" : LOST_USAGE);
  if (told) drawResources(told);
  resourcesTimer = setTimeout(openResources, LOOK_AGAIN * 1000);
}

/** Show what the computer tells, and leave out the rest. */
function drawResources({ cores, clock, lacks_power: lacksPower, memory, room, disk, network, up, app_up: appUp }) {
  const flow = (now, all) => `${inBytes(now)} a second, ${inBytes(all)} in all`;
  const facts = {
    cores: cores.map(inPercent).join(", "),
    clock: clock && `${clock.now.toLocaleString()} MHz`,
    limit: clock && `${clock.limit.toLocaleString()} of ${clock.highest.toLocaleString()} MHz`,
    power: lacksPower === null ? null : lacksPower ? "Too little" : "Enough",
    used: inMegabytes(memory.used),
    spare: inMegabytes(memory.spare),
    free: inMegabytes(memory.free),
    swap: memory.swap ? `${inMegabytes(memory.swap_used)} of ${inMegabytes(memory.swap)}` : null,
    taken: room && inBytes(room.used),
    left: room && inBytes(room.free),
    read: disk && flow(disk.in, disk.all_in),
    written: disk && flow(disk.out, disk.all_out),
    received: network && flow(network.in, network.all_in),
    sent: network && flow(network.out, network.all_out),
    up: up === null ? null : lengthInWords(up),
    app: lengthInWords(appUp),
  };
  for (const row of $("resources").querySelectorAll("[data-fact]")) {
    const words = facts[row.dataset.fact];
    row.hidden = !words;
    row.querySelector("dd").textContent = words ?? "";
  }
  for (const card of $("resources").querySelectorAll(".facts")) card.hidden = !card.querySelector("div:not([hidden])");
}

const inPercent = (value) => `${value.toLocaleString([], { maximumFractionDigits: value < 10 ? 1 : 0 })}%`;
const inMegabytes = (value) => `${value.toLocaleString([], { maximumFractionDigits: value < 100 ? 1 : 0 })} MB`;

const inDegrees = (value) => `${value.toLocaleString([], { maximumFractionDigits: 1 })} °C`;

/** As the memory, 1024 of one are the next. */
function inBytes(value) {
  const units = ["bytes", "kB", "MB", "GB", "TB"];
  const power = Math.min(units.length - 1, Math.floor(Math.log2(Math.max(value, 1)) / 10));
  const amount = value / 1024 ** power;
  return `${amount.toLocaleString([], { maximumFractionDigits: amount < 100 && power ? 1 : 0 })} ${units[power]}`;
}

/** The next of 1, 2, 5, 10, 20, 50 and so on, for the top of a drawing. */
function roundUp(value) {
  const power = 10 ** Math.floor(Math.log10(Math.max(value, 1)));
  return [1, 2, 5, 10].map((step) => step * power).find((step) => step >= value);
}

for (const button of spans) {
  button.onclick = () => {
    usageHours = Number(button.dataset.hours);
    drawUsage();
  };
}

$("all-resources").onclick = () => {
  showsAll = !showsAll;
  remember("all-resources", showsAll ? "yes" : "no");
  drawUsage();
  openResources();
};
