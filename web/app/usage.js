/* The page about the processor and the memory of the computer that the server runs on. */

const USAGE = ["ago", "app_busy", "all_busy", "app_memory", "all_memory"]; // in the order the server says them
const spans = [...$("spans").children];
let usageTimer = 0;
let usage = null; // the last answer of the server
let usageHours = 1; // how far back the page looks

/** Ask what was used, now and again when the next minute has been measured. */
async function openUsage() {
  clearTimeout(usageTimer);
  const told = await ask("/usage");
  if (pageNow() !== "usage") return;
  clearTimeout(usageTimer); // of another one that was quicker
  usage = told;
  drawUsage();
  if (told && !told.samples) return; // it never will
  const last = told?.samples.at(-1);
  usageTimer = setTimeout(openUsage, last ? clamp(61 - last[0], 3, 61) * 1000 : 3000);
}

/** Show the last answer, as far back as was chosen. */
function drawUsage() {
  for (const button of spans) button.ariaPressed = String(Number(button.dataset.hours) === usageHours);
  $("trends").hidden = !usage?.samples?.length;
  if (!usage) return write("usage-status", "The server does not answer. Trying again…");
  if (!usage.samples) {
    return write("usage-status", "This only works when the server is a Raspberry Pi or another computer with Linux.");
  }
  if (!usage.samples.length) return write("usage-status", "The app has just started. This begins in a minute.");
  write("usage-status", "");
  const { cores } = usage;
  write("usage-cores", cores === 1 ? "The average of each minute. 100% means that it was busy all the time."
    : `The average of each minute. 100% means that all ${cores} cores were busy, and one of them is `
      + `${Math.round(100 / cores)}%.`);
  write("usage-memory", `How much of the ${inMegabytes(usage.memory)} was in use. Measured once a minute.`);
  write("usage-helpers", usage.with_helpers
    ? "The app includes the programs that it starts, such as the one that plays the tracks."
    : "The app is without the programs that it starts, such as the one that plays the tracks.");
  for (const trend of $("trends").querySelectorAll(".trend")) drawTrend(trend);
}

/** Draw one line, and say what it is now and what it was at most. */
function drawTrend(trend) {
  const { of } = trend.dataset;
  const place = USAGE.indexOf(of);
  const seconds = usageHours * 3600;
  const samples = usage.samples.filter(([ago]) => ago <= seconds);
  const say = of.endsWith("busy") ? inPercent : inMegabytes;
  const part = (kind) => trend.querySelector(`.trend-${kind}`);
  const values = samples.map((sample) => sample[place]);
  const highest = Math.max(0, ...values);
  // There is no more memory than that, so it also shows how much is left.
  const top = of === "all_memory" ? usage.memory : roundUp(highest);
  part("now").textContent = values.length ? say(values.at(-1)) : "not known";
  part("highest").textContent = `Highest: ${say(highest)}`;
  part("top").textContent = say(top);
  part("from").textContent = usageHours === 1 ? "1 hour ago" : `${usageHours} hours ago`;
  const points = samples.map(([ago], i) =>
    `${Math.round(1000 - ago / seconds * 1000)} ${(100 - values[i] / top * 100).toFixed(1)}`);
  // The last one twice, or a single one would not show.
  trend.querySelector("path").setAttribute("d", points.length ? `M${[...points, points.at(-1)].join("L")}` : "");
}

const inPercent = (value) => `${value.toLocaleString([], { maximumFractionDigits: value < 10 ? 1 : 0 })}%`;
const inMegabytes = (value) => `${value.toLocaleString([], { maximumFractionDigits: value < 100 ? 1 : 0 })} MB`;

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
