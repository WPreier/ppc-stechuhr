// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0
//
// Entwicklungsserver für web/: ersetzt SeDat und Seda auf dem eigenen Rechner. Liefert die Dateien
// mit denselben Sicherheits-Headern wie im Betrieb und leitet /api/ an stechuhrd weiter.
//
//   node scripts/web-dev.mjs [--port 8080] [--api http://127.0.0.1:8720] [--sw]
//
// Nur auf Loopback. Ohne --sw gibt es keinen Service Worker, damit Änderungen sofort wirken.

import { readFile } from "node:fs/promises";
import { createServer, request } from "node:http";
import { extname, normalize } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: {
    port: { type: "string", default: "8080" },
    api: { type: "string", default: "http://127.0.0.1:8720" },
    sw: { type: "boolean", default: false },
  },
});
const root = new URL("../web/", import.meta.url);
const api = new URL(values.api);

const TYPES = {
  ".css": "text/css; charset=utf-8",
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".webmanifest": "application/manifest+json",
};
// Wie docs/SECURITY.md, Abschnitt 6.
const HEADERS = {
  "cache-control": "no-cache",
  "content-security-policy":
    "default-src 'self'; script-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
  "cross-origin-opener-policy": "same-origin",
  "permissions-policy": "geolocation=(self), camera=(), microphone=()",
  "referrer-policy": "no-referrer",
  "x-content-type-options": "nosniff",
};

createServer(async (req, res) => {
  const path = decodeURIComponent(new URL(req.url, "http://localhost").pathname);
  if (path.startsWith("/api/")) {
    const { hostname, port } = api;
    const upstream = request({ hostname, port, path: req.url, method: req.method, headers: req.headers }, (r) => {
      res.writeHead(r.statusCode, r.headers);
      r.pipe(res);
    });
    upstream.on("error", () => res.headersSent || res.writeHead(502).end());
    req.pipe(upstream);
    return;
  }
  const file = path === "/" ? "index.html" : normalize(path).slice(1);
  const type = TYPES[extname(file)];
  if (!type || file.startsWith("..") || (file === "sw.js" && !values.sw)) {
    res.writeHead(404).end();
    return;
  }
  try {
    const body = await readFile(new URL(file, root));
    res.writeHead(200, { ...HEADERS, "content-type": type }).end(body);
  } catch {
    res.writeHead(404).end();
  }
}).listen(Number(values.port), "127.0.0.1", () => console.log(`http://localhost:${values.port}`));
