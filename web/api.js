// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Access to the REST API (docs/API.md). The session cookie is HttpOnly and not visible here. */

const BASE = "/api/v1";
// The CSRF token is worthless without the cookie; in localStorage all tabs share it.
const CSRF_KEY = "ppc-time.csrf";

export class ApiError extends Error {
  constructor(status, code, title) {
    super(title);
    this.status = status;
    this.code = code;
  }
}

export class Api extends EventTarget {
  /** Language setting for error texts, set by the interface. */
  language = "de";
  #csrf = null;
  #skew = 0;
  #offlineText;

  /** `offlineText`: returns the text shown when the server cannot be reached. */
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
      // storage blocked: only valid until the page is reloaded
    }
  }

  /** Current time by the server's clock; the clock of the device may be wrong. */
  now() {
    return Date.now() + this.#skew;
  }

  get(path, query = {}, options) {
    const q = new URLSearchParams(Object.entries(query).filter(([, v]) => v !== undefined && v !== null));
    return this.#send("GET", q.size ? `${path}?${q}` : path, undefined, options);
  }

  /** Fetches a file; `name` is the file name suggested by the server. */
  async download(path, query) {
    const response = await this.get(path, query, { file: true });
    const name = response.headers.get("content-disposition")?.match(/filename="([^"]+)"/)?.[1];
    return { blob: await response.blob(), name };
  }

  post(path, body = {}) {
    return this.#send("POST", path, body);
  }

  patch(path, body) {
    return this.#send("PATCH", path, body);
  }

  async #send(method, path, body, { file = false } = {}) {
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
    // The Date header only has seconds; small deviations do not count.
    if (date) this.#skew = Math.abs(date - Date.now()) > 2000 ? date - Date.now() : 0;
    if (response.status === 204) return null;
    if (file && response.ok) return response;
    const data = await response.json().catch(() => null);
    if (response.ok && data) return data;
    // If a proxy in front answers instead of ppc-timed, there is no problem text.
    const error = new ApiError(response.status, data?.code ?? "unavailable", data?.title ?? this.#offlineText());
    if (csrf && (error.code === "csrf" || (error.status === 401 && path !== "/auth/login"))) {
      this.csrf = null;
      this.dispatchEvent(new CustomEvent("signed-out", { detail: error }));
    }
    throw error;
  }
}
