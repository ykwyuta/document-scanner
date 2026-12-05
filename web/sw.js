// オフライン用 Service Worker: 一度開けば機内モードでも利用可能にする。
// __BUILD_ID__ はビルド時に置換され、デプロイごとにキャッシュが更新される。
const CACHE = 'docscan-__BUILD_ID__';
const ASSETS = [
  './',
  './index.html',
  './style.css?v=__BUILD_ID__',
  './main.js?v=__BUILD_ID__',
  './pkg/docscan_web.js?v=__BUILD_ID__',
  './pkg/docscan_web_bg.wasm?v=__BUILD_ID__',
  './manifest.webmanifest',
  './icon.svg',
  './icon-maskable.svg',
  './icon-192.png',
  './icon-512.png',
  './icon-maskable-512.png',
  './apple-touch-icon.png',
  './favicon-32.png',
];

self.addEventListener('install', (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(ASSETS)).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.method !== 'GET' || new URL(req.url).origin !== location.origin) return;
  if (req.mode === 'navigate') {
    // HTML はネットワーク優先 (新しい版を取りに行き、オフラインならキャッシュ)
    e.respondWith(fetch(req).catch(() => caches.match('./index.html')));
    return;
  }
  e.respondWith(caches.match(req).then((hit) => hit || fetch(req)));
});
