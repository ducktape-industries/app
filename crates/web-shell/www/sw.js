// The page's service worker: shows each Web Push pushd sends (crates/pushd/src/web_push.rs), quietly over the page's
// own banner of it while a page is in front, and hands a clicked one's link to the page or opens it.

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
