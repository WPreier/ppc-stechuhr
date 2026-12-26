// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/**
 * Service worker: keeps the interface files and the language catalogues so that the app starts
 * without a network. Responses with personal data (everything else below /api/) are never
 * stored. scripts/bump-version.sh sets VERSION, web/web.test.mjs checks FILES.
 */

const VERSION = "0.2.25";
const SHELL = `ppc-time-shell-${VERSION}`;
const TEXTS = "ppc-time-texts";
const FILES = [
  "/",
  "/api.js",
  "/app.css",
  "/app.js",
  "/calendar.js",
  "/i18n.js",
  "/icons/icon-192.png",
  "/icons/icon-512.png",
  "/icons/icon.svg",
  "/manifest.webmanifest",
  "/money.js",
  "/qr.js",
  "/time.js",
  "/timesheet.js",
  "/ui.js",
  "/views/absences.js",
  "/views/accounts.js",
  "/views/approval.js",
  "/views/budgets.js",
  "/views/calendar.js",
  "/views/catalog.js",
  "/views/entry-dialogs.js",
  "/views/entry-fields.js",
  "/views/holidays.js",
  "/views/invite.js",
  "/views/login.js",
  "/views/members.js",
  "/views/organization.js",
  "/views/overview.js",
  "/views/rates.js",
  "/views/record.js",
  "/views/reports.js",
  "/views/reset.js",
  "/views/rules.js",
  "/views/settings.js",
  "/views/time.js",
  "/views/timesheet.js",
  "/views/warnings.js",
];

self.addEventListener("install", (event) => {
  const requests = FILES.map((url) => new Request(url, { cache: "reload" }));
  event.waitUntil(caches.open(SHELL).then((cache) => cache.addAll(requests)));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const key of await caches.keys()) {
        if (key.startsWith("ppc-time-shell-") && key !== SHELL) await caches.delete(key);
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
