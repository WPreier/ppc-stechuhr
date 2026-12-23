// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Zugriff auf die REST-API (docs/API.md). Das Sitzungs-Cookie ist HttpOnly und hier nicht sichtbar. */

const BASE = "/api/v1";
// Das CSRF-Token ist ohne das Cookie wertlos; im localStorage teilen es sich alle Tabs.
const CSRF_KEY = "stechuhr.csrf";

export class ApiError extends Error {
  constructor(status, code, title) {
    super(title);
    this.status = status;
    this.code = code;
  }
}

export class Api extends EventTarget {
  /** Spracheinstellung für Fehlertexte, von der Oberfläche gesetzt. */
  language = "de";
  #csrf = null;
  #skew = 0;
  #offlineText;

  /** `offlineText`: liefert den Text, wenn der Server nicht erreichbar ist. */
  constructor(offlineText) {
    super();
    this.#offlineText = offlineText;
  }

  get csrf() {
    try {
      return localStorage.getItem(CSRF_KEY);
    } catch {
      return this.#csrf;
    }
  }

  set csrf(value) {
    this.#csrf = value;
    try {
      if (value) localStorage.setItem(CSRF_KEY, value);
      else localStorage.removeItem(CSRF_KEY);
    } catch {
      // Speicher gesperrt: gilt nur bis zum Neuladen
    }
  }

  /** Aktuelle Zeit nach der Uhr des Servers; die Uhr des Geräts kann falsch gehen. */
  now() {
    return Date.now() + this.#skew;
  }

  get(path, query = {}) {
    const q = new URLSearchParams(Object.entries(query).filter(([, v]) => v !== undefined && v !== null));
    return this.#send("GET", q.size ? `${path}?${q}` : path);
  }

  post(path, body = {}) {
    return this.#send("POST", path, body);
  }

  patch(path, body) {
    return this.#send("PATCH", path, body);
  }

  async #send(method, path, body) {
    const headers = { accept: "application/json", "accept-language": this.language };
    if (body) headers["content-type"] = "application/json";
    const csrf = this.csrf;
    if (method !== "GET" && csrf) headers["x-csrf-token"] = csrf;
    let response;
    try {
      response = await fetch(BASE + path, {
        method,
        headers,
        body: body && JSON.stringify(body),
        credentials: "same-origin",
        cache: "no-store",
      });
    } catch {
      throw new ApiError(0, "offline", this.#offlineText());
    }
    const date = Date.parse(response.headers.get("date"));
    // Der Date-Header hat nur Sekunden; kleine Abweichungen sind keine.
    if (date) this.#skew = Math.abs(date - Date.now()) > 2000 ? date - Date.now() : 0;
    if (response.status === 204) return null;
    const data = await response.json().catch(() => null);
    if (response.ok && data) return data;
    // Antwortet nicht stechuhrd, sondern ein Proxy davor, gibt es keinen Problemtext.
    const error = new ApiError(response.status, data?.code ?? "unavailable", data?.title ?? this.#offlineText());
    if (csrf && (error.code === "csrf" || (error.status === 401 && path !== "/auth/login"))) {
      this.csrf = null;
      this.dispatchEvent(new CustomEvent("signed-out", { detail: error }));
    }
    throw error;
  }
}
