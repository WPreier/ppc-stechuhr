// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/**
 * Service Worker: hält die Dateien der Oberfläche und die Sprachkataloge vor, damit die App
 * ohne Netz startet. Antworten mit Daten von Personen (alles andere unter /api/) werden nie
 * gespeichert. scripts/bump-version.sh setzt VERSION, web/web.test.mjs prüft FILES.
 */

const VERSION = "0.2.4";
const SHELL = `stechuhr-shell-${VERSION}`;
const TEXTS = "stechuhr-texts";
const FILES = [
  "/",
  "/api.js",
  "/app.css",
  "/app.js",
  "/i18n.js",
  "/icons/icon-192.png",
  "/icons/icon-512.png",
  "/icons/icon.svg",
  "/manifest.webmanifest",
  "/qr.js",
  "/time.js",
  "/ui.js",
  "/views/catalog.js",
  "/views/entry-fields.js",
  "/views/invite.js",
  "/views/login.js",
  "/views/members.js",
  "/views/settings.js",
  "/views/time.js",
];

self.addEventListener("install", (event) => {
  const requests = FILES.map((url) => new Request(url, { cache: "reload" }));
  event.waitUntil(caches.open(SHELL).then((cache) => cache.addAll(requests)));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const key of await caches.keys()) {
        if (key.startsWith("stechuhr-shell-") && key !== SHELL) await caches.delete(key);
      }
      await self.clients.claim();
    })(),
  );
});

self.addEventListener("message", (event) => {
  if (event.data === "activate") self.skipWaiting();
});

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  if (url.pathname === "/api/v1/languages" || url.pathname.startsWith("/api/v1/i18n/")) {
    event.respondWith(networkFirst(request));
  } else if (FILES.includes(url.pathname)) {
    event.respondWith(shellFirst(url.pathname, request));
  }
});

async function shellFirst(path, request) {
  const cache = await caches.open(SHELL);
  return (await cache.match(path)) ?? fetch(request);
}

async function networkFirst(request) {
  const cache = await caches.open(TEXTS);
  try {
    const response = await fetch(request);
    if (response.ok) await cache.put(request.url, response.clone());
    return response;
  } catch (e) {
    const cached = await cache.match(request.url);
    if (cached) return cached;
    throw e;
  }
}
