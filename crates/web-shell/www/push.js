// The page's push worker, registered once for each relay key this browser subscribed with (crates/web-shell/src/push.rs):
// shows each push as crates/wake-web says it, quietly while a page is in front, by its letter alone and then, where that
// had no words, in its network's, ends the ring its network called off, and opens a pressed one's link in the page or in
// a new one.
// `ops/web/build.sh` fills in the two files' names.

importScripts("ducktape_wake_web.js");

const WASM = new URL("ducktape_wake_web_bg.wasm", self.location).href;
const KEPT = `ducktape-wake ${self.registration.scope}`;
const READS = "#reads=";

self.addEventListener("install", (event) => {
  self.skipWaiting();
  event.waitUntil(caches.open(KEPT).then((kept) => kept.add(WASM)));
});

self.addEventListener("activate", (event) => event.waitUntil(olderLetGo()));

async function olderLetGo() {
  const kept = await caches.open(KEPT);
  const older = (await kept.keys()).filter((request) => request.url !== WASM);
  await Promise.all(older.map((request) => kept.delete(request)));
}

let loading;

function reader() {
  loading ??= caches.match(WASM).then((kept) => wasm_bindgen({ module_or_path: kept || fetch(WASM) }));
  return loading;
}

self.addEventListener("push", (event) => {
  const carried = event.data ? event.data.json().wake : "";
  event.waitUntil(pushed(String(carried)));
});

async function read(how, carried) {
  try {
    await reader();
    return JSON.parse(await wasm_bindgen[how](carried, self.navigator.languages.join(",")));
  } catch (error) {
    loading = undefined;
    console.error("a push could not be read", error);
    return { kind: "unread", id: "unread", title: "Ducktape" };
  }
}

// A page opened by a link that only reads is nobody's: it shows no notice and opens none, so no push takes it for one of
// the person's. A client's url is the address its page was loaded at, wherever the page has gone since, and a page given
// another link is loaded again (crates/web-shell/src/page.rs, load_again_for_another_link).
async function ownPages() {
  const pages = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  return pages.filter((page) => !new URL(page.url).hash.startsWith(READS));
}

function standing(id) {
  return self.registration.getNotifications({ tag: id });
}

// The letter alone stands first: its network may not answer in the time the browser gives this worker. A notice is then
// noted as read here, and one whose letter had no words takes its network's in that place without a sound, or why those
// can't be shown, unless the person has dismissed it.
async function pushed(carried) {
  const alone = await read("opened", carried);
  await told(alone, false);
  if (!["notice", "unread"].includes(alone.kind) || !alone.chain) return;
  const worded = await read("woken", carried);
  if (alone.kind === "notice" || worded.id !== alone.id) return;
  const stands = (await standing(alone.id)).length > 0;
  if (stands) await told(worded, true);
}

// A browser takes its subscription back when pushes show nothing while no page is in front, so there an end stands in
// the place of what it ends.
async function told(said, again) {
  const pages = await ownPages();
  const front = pages.some((page) => page.visibilityState === "visible");
  if (said.kind !== "over") {
    await show(said, front || again);
    pages.forEach((page) => page.postMessage({ chain: said.chain, tag: said.tag }));
    return;
  }
  const ended = await standing(said.id);
  if (front) return ended.forEach((shown) => shown.close());
  await show({ ...said, title: ended.length > 0 ? ended[0].title : said.title }, true);
}

function show(said, quiet) {
  const title = said.network ? `${said.title} (${said.network})` : said.title;
  return self.registration.showNotification(title, {
    body: said.body,
    tag: said.id,
    renotify: !quiet,
    silent: quiet,
    requireInteraction: said.kind === "ring",
    data: said,
  });
}

// The page read a notice again whose words this worker could not read as it came (`Woken`).
self.addEventListener("message", (event) => event.waitUntil(readLater(event.data)));

async function readLater(said) {
  const shown = await standing(said.id);
  if (shown.length === 0) return;
  if (said.kind === "over") return shown.forEach((each) => each.close());
  await show(said, true);
}

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil(pressed(event.notification.data || {}));
});

async function pressed(said) {
  const pages = await ownPages();
  const page = pages.find((page) => new URL(page.url).pathname.startsWith("/app")) || pages[0];
  if (page) await page.focus().catch(() => {});
  const link = await leads(said);
  if (!page) {
    await self.clients.openWindow(`/app/${(link || "").replace(/^duck:\/\//, "")}`);
  } else if (link) {
    page.postMessage({ link });
  }
}

// A ring's network gives the link that answers it, and that of a notice whose words this worker could not read as it
// came. Where it gives none such a notice stands again, for the page to read once it reaches the network (`readLater`).
async function leads(said) {
  const asks = { ring: "answering", unread: "leads" }[said.kind];
  if (!asks) return said.link;
  try {
    await reader();
    return await wasm_bindgen[asks](said.id);
  } catch (error) {
    console.error("what was pressed did not open", error);
    if (said.kind === "unread") await show(said, true);
    return "";
  }
}
