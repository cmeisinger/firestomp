/* The Wi-Fi page, for a Raspberry Pi. */

let wifiTimer = 0;

/** Show which network the server's Raspberry Pi is on, and what else there is. */
async function openWifi() {
  clearTimeout(wifiTimer);
  const wifi = await ask("/wifi");
  if (pageNow() !== "wifi") return;
  $("networks").hidden = $("wifi-note").hidden = !wifi?.own;
  $("near").hidden = true;
  if (!wifi) {
    wifiTimer = setTimeout(openWifi, 3000);
    return write("wifi-status", "The server does not answer. Trying again…");
  }
  if (!wifi.own) {
    return write("wifi-status", "This only works on a Raspberry Pi that has its own Wi-Fi. The README says how.");
  }
  wifiTimer = setTimeout(openWifi, 3000); // the Pi needs some seconds for what it was asked
  if (wifi.busy) {
    if (!$("wifi-status").textContent) write("wifi-status", "The Pi is changing its Wi-Fi…");
    return;
  }
  if (wayBack) keepWayBack(null);
  const names = { home: wifi.home ?? "Home network", own: wifi.own };
  write("own-name", wifi.own);
  write("own-address", location.origin);
  for (const button of $("networks").children) {
    const { network } = button.dataset;
    write(`${network}-network`, names[network]);
    button.ariaPressed = network === wifi.now;
    button.onclick = () => { if (network !== wifi.now) askToChange(network, names); };
  }
  const now = wifi.now ? `The Pi is on ${names[wifi.now]}.` : "The Pi is not on a Wi-Fi network now.";
  write("wifi-status", wifi.no_home ? `${names.home} was not found. ${now}` : now);
  drawNear(wifi);
}

/** The networks that the Pi can hear, which it only looks for while on its own. */
function drawNear({ now, own, near, joined, address, failed }) {
  $("near").hidden = now !== "own";
  if (now !== "own") return;
  if (joined) {
    write("wifi-status", `The Pi has joined ${joined}.${address ? ` On that network, open http://${address}` : ""}`);
  }
  if (failed) write("wifi-status", `The Pi could not join ${failed}. Check the password, or go closer.`);
  $("leave-network").hidden = !joined;
  $("leave-network").onclick = () => askAboutWifi(`Leave ${joined}?`,
    `The Pi forgets its password. A phone on that network loses the app, and has to join ${own}.`,
    "Leave", () => tellWifi({ to: "leave" }, "The Pi is leaving it…", `The Pi left ${joined}. Join ${own} instead.`));
  write("leave-network", `Leave ${joined}`);
  const words = JSON.stringify([near, joined]);
  if ($("near-list").dataset.shown === words) return; // a finger may be on its way to one
  $("near-list").dataset.shown = words;
  $("near-list").replaceChildren(...near.map((network) => {
    const strength = network.signal >= 60 ? "Strong" : network.signal >= 35 ? "Fair" : "Weak";
    const lock = { open: "open", password: "needs a password", other: "needs more than a password" }[network.lock];
    const button = element("button", { className: "option-row", type: "button" },
      element("span", {}, network.name, " ",
        element("span", { className: "what" }, network.name === joined ? "Joined" : `${strength}, ${lock}`)));
    button.ariaPressed = network.name === joined;
    button.disabled = network.lock === "other" || network.name === joined;
    button.onclick = () => askToJoin(network, own);
    return button;
  }));
  if (!near.length) $("near-list").append(element("p", {}, "No network was found. Look again."));
}
$("look-near").onclick = () => tellWifi({ to: "look" }, "The Pi is looking for networks…");

/** Ask for the network's password, if it has one, and say what joining means. */
function askToJoin({ name, lock }, own) {
  $("join-title").textContent = `Join ${name}?`;
  $("join-password").value = "";
  $("join-password").hidden = $("join-password").disabled = $("show-password-row").hidden = lock === "open";
  $("show-password").checked = false;
  $("show-password").onchange();
  $("join-form").onsubmit = (event) => {
    event.preventDefault();
    const password = $("join-password").value;
    $("join").close();
    tellWifi({ to: "join", name, password }, `The Pi is joining ${name}. This can take a minute.`,
      `The Pi is joining ${name}. If this does not come back in a minute, join ${own} in this phone's Wi-Fi settings.`
        + " If the app then does not open, try http://10.73.71.1");
  };
  $("join").showModal();
}
$("join").onclose = () => { $("join-password").value = ""; }; // nobody else should find it there
$("show-password").onchange = () => { $("join-password").type = $("show-password").checked ? "text" : "password"; };
$("cancel-join").onclick = () => $("join").close();

/** Changing cuts this phone off, so say first how to get back. */
function askToChange(network, names) {
  const name = names[network];
  const change = `The Pi changes to ${name}. Join it in this phone's Wi-Fi settings.`;
  const back = network === "home" ? ` If the Pi does not find it, join ${names.own} again.`
    : " If the app then does not open, try http://10.73.71.1";
  askAboutWifi(`Switch to ${name}?`, `This phone loses the app. Join ${name} in its Wi-Fi settings, then open the app`
    + ` again at the same address.${network === "own"
      ? " It has no internet, so choose to stay on it if your phone asks."
      : " If the Pi does not find it, its own Wi-Fi comes back after about a minute."}`,
  "Switch", () => tellWifi({ to: network }, change + back, change + back));
}

/** Ask before the phone may lose the app. */
function askAboutWifi(title, text, yes, go) {
  $("change-wifi-title").textContent = title;
  $("change-wifi-text").textContent = text;
  $("confirm-wifi").textContent = yes;
  $("confirm-wifi").onclick = () => {
    $("change-wifi").close();
    go();
  };
  $("change-wifi").showModal();
}
$("stay-on-wifi").onclick = () => $("change-wifi").close();

/** Ask the server for something, and say what happens now until it has had time to. */
async function tellWifi(wish, words, back = null) {
  clearTimeout(wifiTimer);
  const headers = { "Content-Type": "application/json" };
  try {
    const answer = await fetch("/wifi", { method: "POST", headers, body: JSON.stringify(wish) });
    if (!answer.ok) say((await answer.json()).problem);
    else {
      write("wifi-status", words);
      keepWayBack(back);
    }
    scrollTo(0, 0); // where it says so
  } catch {
    say("The server did not answer. Try again.");
  } finally {
    wifiTimer = setTimeout(openWifi, 6000);
  }
}
