// Keeps the phone page working without a connection: once a guest has
// opened it, a reload (or reopening the tab) still shows the page, their
// saved song list and their requests waiting to send.
const CACHE = "abyssal-phone-v1";
const ASSETS = ["/p/phone.js", "/p/phone.css", "/p/icon.svg"];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(ASSETS)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin) return;
  const isPage = url.pathname.startsWith("/r/");
  const isAsset = ASSETS.includes(url.pathname);
  if (!isPage && !isAsset) return;
  // Network first (so updates arrive), the saved copy when offline. Every
  // room's page is the same file, so one saved copy serves them all.
  const key = isPage ? "/r/" : url.pathname;
  e.respondWith(
    fetch(e.request)
      .then((res) => {
        if (res.ok) {
          const copy = res.clone();
          caches.open(CACHE).then((c) => c.put(key, copy));
        }
        return res;
      })
      .catch(() => caches.match(key).then((r) => r || Response.error()))
  );
});
