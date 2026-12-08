// The page's service worker: shows each Web Push pushd sends (crates/pushd/src/web_push.rs), quietly over the page's
// own banner of it while a page is in front, hands a clicked one's link to the page or opens it, and answers each range
// a video element asks of `movie/<id>` with the bytes the page reads for it (crates/av/src/movie/web.rs).

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("push", (event) => {
  const pushed = event.data ? event.data.json() : {};
  event.waitUntil(shown(pushed));
});

async function shown(pushed) {
  const pages = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const quiet = Boolean(pushed.quiet) || pages.some((page) => page.visibilityState === "visible");
  await self.registration.showNotification(pushed.title || "Ducktape", {
    body: pushed.body,
    tag: pushed.tag,
    renotify: !quiet,
    silent: quiet,
    requireInteraction: pushed.kind === "call",
    data: { group: pushed.group, link: pushed.link },
  });
}

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil(opened(event.notification.data || {}));
});

async function opened({ link }) {
  const pages = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const page = pages.find((page) => new URL(page.url).pathname.startsWith("/app")) || pages[0];
  if (page) {
    await page.focus().catch(() => {});
    if (link) page.postMessage({ link });
    return;
  }
  const path = link ? link.replace(/^duck:\/\//, "") : "";
  await self.clients.openWindow(`/app/${path}`);
}

const MOVIES = new URL("movie/", self.location);

self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  const movie = url.origin === MOVIES.origin && url.pathname.startsWith(MOVIES.pathname);
  const id = movie ? url.pathname.slice(MOVIES.pathname.length) : "";
  if (!/^\d+$/.test(id)) return;
  event.respondWith(played(event, Number(id)));
});

async function played(event, movie) {
  const page = event.clientId ? await self.clients.get(event.clientId) : undefined;
  if (!page) return new Response("No page plays this movie.", { status: 404 });
  const range = /^bytes=(\d+)-(\d*)$/.exec(event.request.headers.get("range") || "");
  const start = range ? Number(range[1]) : 0;
  const end = range && range[2] !== "" ? Number(range[2]) : -1;
  const channel = new MessageChannel();
  const heard = channel.port1;
  const first = new Promise((resolve) => {
    heard.onmessage = (message) => resolve(message.data);
  });
  page.postMessage({ movie, start, end }, [channel.port2]);
  const head = await first;
  if (head.failed !== undefined) return new Response(head.failed, { status: 502 });
  if (head.start >= head.length) {
    return new Response(null, { status: 416, headers: { "Content-Range": `bytes */${head.length}` } });
  }
  const body = new ReadableStream({
    start(stream) {
      heard.onmessage = ({ data }) => {
        if (data.piece) stream.enqueue(new Uint8Array(data.piece));
        else if (data.failed !== undefined) stream.error(new Error(data.failed));
        else if (data.done) stream.close();
      };
    },
    cancel() {
      heard.postMessage({ cancel: true });
      heard.close();
    },
  });
  const headers = {
    "Content-Type": head.mime,
    "Content-Length": String(head.end - head.start + 1),
    "Accept-Ranges": "bytes",
  };
  if (!range) return new Response(body, { status: 200, headers });
  headers["Content-Range"] = `bytes ${head.start}-${head.end}/${head.length}`;
  return new Response(body, { status: 206, headers });
}
