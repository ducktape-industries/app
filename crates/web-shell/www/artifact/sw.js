// The artifact origin's service worker: answers every read under /a/<key>/ through the loader that holds that key, which
// asks its page, under the policy the desktop's duck: pages carry (crates/artifact-fence, with 'self' for duck:).

const POLICY = "default-src 'self' data: blob: 'unsafe-inline'; script-src 'self' data: blob: 'unsafe-inline' 'unsafe-eval' https://cdnjs.cloudflare.com; worker-src 'self' data: blob:; object-src 'none'";

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("fetch", (event) => {
  const url = new URL(event.request.url);
  const [, a, key, ...rest] = url.pathname.split("/");
  if (url.origin !== location.origin || a !== "a" || !key || rest.length === 0) return;
  event.respondWith(read(key, `duck://${rest.join("/")}`));
});

async function read(key, address) {
  const loaders = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  const answers = loaders
    .filter((loader) => new URL(loader.url).pathname === "/")
    .map((loader) => {
      const channel = new MessageChannel();
      loader.postMessage({ key, address }, [channel.port2]);
      return new Promise((answered) => {
        channel.port1.onmessage = (event) => answered(event.data);
      });
    });
  if (answers.length === 0) return new Response("No page holds this artifact.", { status: 503 });
  const { status, mime, body } = await Promise.race(answers);
  return new Response(body, {
    status,
    headers: { "Content-Type": mime, "Content-Security-Policy": POLICY, "Cache-Control": "no-store" },
  });
}
