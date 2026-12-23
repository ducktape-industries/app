// The page's service worker: answers each range a video element asks of `movie/<id>` with the bytes the page reads for it
// (crates/av/src/movie/web.rs), an error once that page goes; `{ claim: true }` takes a page that loaded past it, answered
// once it has or can't. Pushes come to a worker of their own (push.js).

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("message", (event) => {
  const port = event.ports[0];
  if (!event.data || !event.data.claim || !port) return;
  const claimed = self.clients.claim().catch(() => {});
  event.waitUntil(claimed.then(() => port.postMessage({})));
});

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
  const gone = { failed: "The page playing this movie went away." };
  const first = new Promise((resolve) => {
    heard.onmessage = (message) => resolve(message.data);
    heard.addEventListener("close", () => resolve(gone));
    event.request.signal.addEventListener("abort", () => resolve(gone));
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
      heard.addEventListener("close", () => stream.error(new Error(gone.failed)));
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
