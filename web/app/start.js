/* Where photos come from, and what begins once all of the app is there. */

/* ---------- Photo credits ---------- */

let photos = [];

/** Fetch what the photos' licenses ask to be shown. */
async function loadPhotos() {
  photos = await ask("/photos") ?? [];
  drawNames();
}
loadPhotos();

$("open-credits").onclick = () => {
  $("credit-list").replaceChildren(...photos.map(creditRow));
  $("credits").showModal();
  $("close-credits").focus({ preventScroll: true });
  $("credit-list").scrollTop = 0;
};

/** A photo, who made it, and where it is from. */
function creditRow(photo) {
  const { file, gear, shows, source, author, license, license_url: terms, changes } = photo;
  return element("div", { className: "model" },
    element("img", { className: "picture", alt: "", loading: "lazy", src: addressOf(file) }),
    element("div", {},
      element("div", { textContent: gear.join(", ") }),
      element("p", {}, ...shows ? [`Shows: ${shows}. `] : [],
        outside(source, photo.title), ` by ${author}. `, terms ? outside(terms, license) : license,
        changes ? `. Changed: ${changes}.` : ".")));
}
$("close-credits").onclick = () => $("credits").close();

/* ---------- Start ---------- */

for (const button of document.querySelectorAll("[data-panel]")) {
  button.onclick = () => send({ type: "press_panel", action: button.dataset.panel });
}

loadPlaceholder();
connect();
