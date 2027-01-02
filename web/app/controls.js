/* The knobs, switches and menus of a block. */

/* Each of these makes a control that calls `change` with a new value. Its `show`
   takes the value the pedal has now. */

/** The control that suits a parameter. */
function control(param, locked, change) {
  if (!param.options.length) return slider(param, locked, change);
  return param.options.length > 4 ? menu(param, locked, change) : choices(param, locked, change);
}

/** For sorting names, with 7 before 57. */
const alphabetically = (a, b) => a.localeCompare(b, undefined, { numeric: true });

/** What to choose from in a menu, by name. Its value is its place in the list the pedal has. */
const byName = (names) => names.map((textContent, value) => ({ value, textContent }))
  .sort((a, b) => alphabetically(a.textContent, b.textContent));

/** Controls whose options are names. The options of others, such as note lengths, are steps from low to high. */
const HAS_NAMES = /^(Mic|Pattern|Fdbk Type)$|(Shape|Scale)$/;

/** For a long list of options. */
function menu(param, locked, change) {
  const options = HAS_NAMES.test(param.name)
    ? byName(param.options)
    : param.options.map((textContent, value) => ({ value, textContent }));
  const select = element("select", { ariaLabel: param.name, disabled: locked },
    ...options.map((option) => element("option", option)));
  select.onchange = () => change(Number(select.value));
  return {
    node: element("div", { className: "param" }, element("span", { textContent: param.name }), select),
    show(value) { select.value = value; },
  };
}

/** For a few options, all in sight. */
function choices(param, locked, change) {
  const buttons = param.options.map((option, value) =>
    element("button", { type: "button", textContent: option, disabled: locked, onclick: () => change(value) }));
  const row = element("div", { className: "choices", role: "group", ariaLabel: param.name }, ...buttons);
  return {
    node: element("div", { className: "param" }, element("span", { textContent: param.name }), row),
    show(value) {
      buttons.forEach((button, i) => { button.ariaPressed = String(i === value); });
    },
  };
}

/** A value of a control as the pedal would write it. */
function inWords({ step, unit, words }, value) {
  if (words) return words(value);
  return `${value.toFixed(Number.isInteger(step) ? 0 : 1)}${unit === "%" ? "%" : unit && ` ${unit}`}`;
}

/** Moves relative to where the finger lands, so a touch never makes the sound jump. Besides its own bar,
    `grab` lets something else be dragged for it, and `follow` tells where it is, from 0 to 1. A `patient` one
    only sends a value on which the finger rests. */
function slider(param, locked, change) {
  const { min, max, step, unit } = param;
  // Hearing is logarithmic, so frequencies are too.
  const log = unit === "Hz" && min > 0;
  const toPlace = (v) => (log ? Math.log(v / min) / Math.log(max / min) : (v - min) / (max - min));
  const toValue = (p) => (log ? min * (max / min) ** p : min + p * (max - min));
  const snap = (v) => Number(clamp(Math.round(v / step) * step, min, max).toFixed(4));

  const output = element("output");
  const track = element("div", {
    className: locked ? "slider locked" : "slider", tabIndex: 0,
    role: "slider", ariaLabel: param.name, ariaDisabled: String(locked),
  }, element("div", { className: "bar" }, element("div", { className: "fill" })));
  track.ariaValueMin = String(min);
  track.ariaValueMax = String(max);

  let value = param.value;
  let drag = null;
  let busyUntil = 0;
  let settleTimer = 0;
  let latest = param.value; // what the pedal last said
  let text = param.text; // how it wrote that, if it did
  let tell = () => {}; // whoever follows it

  function paint(v) {
    value = v;
    label();
    track.style.setProperty("--at", toPlace(v));
    track.ariaValueNow = String(v);
    tell(toPlace(v));
  }
  function label() {
    track.ariaValueText = text ?? inWords(param, value);
    put(output, track.ariaValueText);
  }

  let sentAt = 0;
  let sendTimer = 0;
  /** Send where it is now. */
  function transmit() {
    clearTimeout(sendTimer);
    sendTimer = 0;
    sentAt = Date.now();
    change(value);
  }
  /** Go to a value, and send it soon. */
  function move(v) {
    if (v === value) return;
    paint(v);
    hold();
    if (param.patient) {
      clearTimeout(sendTimer);
      sendTimer = setTimeout(transmit, SETTLE);
    } else if (!sendTimer) sendTimer = setTimeout(transmit, Math.max(0, SEND_EVERY - (Date.now() - sentAt)));
  }
  /** Leave news alone for a moment, then show what the pedal made of it. */
  function hold() {
    busyUntil = Date.now() + SETTLE;
    clearTimeout(settleTimer);
    settleTimer = setTimeout(() => { if (!drag) paint(latest); }, SETTLE + 20);
  }

  /** Take up the drag from here. */
  function turn(node, x) {
    Object.assign(drag, { x, isTurning: true, since: Date.now() });
    node.classList.add("moving");
  }
  /** The finger was scrolling after all, so all is as it was before. */
  function takeBack({ value: before, sentAt: sentBefore }) {
    clearTimeout(sendTimer);
    sendTimer = 0;
    paint(before);
    if (sentAt !== sentBefore) transmit();
  }

  /** Let `node` be dragged. `reach` says how far it is from one end to the other. */
  function grab(node, reach) {
    node.addEventListener("pointerdown", (event) => {
      if (drag || event.button !== 0 || locked || state?.read_only) return;
      const { pointerId: pointer, clientX: startX, clientY: startY } = event;
      drag = { pointer, startX, startY, from: toPlace(value), value, sentAt };
      node.setPointerCapture(event.pointerId);
      if (event.pointerType === "mouse") turn(node, event.clientX); // it does not scroll this way
    });
    node.addEventListener("pointermove", (event) => {
      if (event.pointerId !== drag?.pointer) return;
      if (!drag.isTurning) {
        const [across, down] = [event.clientX - drag.startX, event.clientY - drag.startY].map(Math.abs);
        if (across < TURNS_FROM || across <= down) return;
        turn(node, event.clientX);
      }
      const place = drag.from + (event.clientX - drag.x) / reach();
      move(snap(toValue(clamp(place, 0, 1))));
    });
    for (const end of ["pointerup", "pointercancel"]) {
      node.addEventListener(end, (event) => {
        if (event.pointerId !== drag?.pointer) return;
        const last = drag;
        drag = null;
        node.classList.remove("moving");
        if (end === "pointercancel" && value !== last.value && Date.now() - last.since < MEANT) takeBack(last);
        else if (sendTimer) transmit();
        hold();
      });
    }
  }
  // A knob on the board is small, so a finger goes further than its edge.
  grab(track, () => Math.max(track.clientWidth, KNOB_TURN));
  track.addEventListener("keydown", (event) => {
    if (locked || state?.read_only) return;
    const steps = {
      ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 10, PageDown: -10,
    }[event.key];
    if (event.key === "Home") move(min);
    else if (event.key === "End") move(max);
    else if (steps) move(snap(value + steps * step));
    else return;
    event.preventDefault();
  });

  paint(value);
  return {
    node: element("div", { className: "param" },
      element("div", { className: "param-head" }, element("span", { textContent: param.name }), output),
      track),
    grab,
    follow(listener) {
      tell = listener;
      tell(toPlace(value));
    },
    show(v, written) {
      latest = v;
      text = written;
      label(); // even mid-drag: only the pedal's side knows how to word it
      if (!drag && Date.now() >= busyUntil) paint(v);
    },
  };
}

const MIC_REACH = 165 / 400; // from the middle of the speaker to its rim, in widths of the picture

/** The speaker of a cab with its mic, which can be dragged for the knob that places it. Nothing for older cabs,
    which do not say where the mic is. */
function speaker(block, controls) {
  const place = block.category === "cab" ? controls[block.params.findIndex((p) => p.name === "Position")] : null;
  if (!place) return [];
  const node = element("div", { className: "speaker" }, $("speaker").content.cloneNode(true));
  node.classList.toggle("locked", state.read_only);
  place.grab(node.querySelector(".mic"), () => node.clientWidth * MIC_REACH);
  place.follow((at) => node.style.setProperty("--at", at));
  return [node];
}

const tempo = slider(
  { name: "Tempo", value: 120, min: 40, max: 240, step: 1, unit: "BPM", options: [] },
  false,
  (bpm) => edit({ type: "set_tempo", bpm }),
);
$("tempo").append(tempo.node);
