// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/**
 * Multilingual support for the web interface, without third-party libraries (docs/I18N.md).
 *
 *   const i18n = await I18n.load();
 *   i18n.t("ui.clock.since", { time: i18n.time(new Date()) });
 *   i18n.apply(document);              // fills all elements with data-i18n="key"
 *
 * Language selection: <ppc-time-language></ppc-time-language> and then `element.i18n = i18n`.
 * With the attribute `compact` it takes little room (for headers). Event `chosen` after a choice.
 */

const STORAGE_KEY = "ppc-time.language";

/** Chooses the first supported language from `wanted`, otherwise the fallback language. */
export function negotiate(registry, wanted) {
  const codes = new Set(registry.languages.map((l) => l.code));
  const tags = wanted.filter(Boolean);
  if (tags.length === 0) return registry.default;
  for (const tag of tags) {
    const code = tag.toLowerCase().split("-")[0];
    if (codes.has(code)) return code;
  }
  return registry.fallback;
}

/** Replaces {name} in one pass; unknown placeholders stay as they are. */
export function fill(template, args = {}) {
  return template.replace(/\{(\w+)\}/g, (all, name) => (Object.hasOwn(args, name) ? String(args[name]) : all));
}

function stored() {
  try {
    return globalThis.localStorage?.getItem(STORAGE_KEY) ?? null;
  } catch {
    return null; // storage blocked: then only the browser language
  }
}

export class I18n extends EventTarget {
  #fetch;
  #base;
  #messages = {};
  #fallback = {};

  constructor(registry, { base = "/api/v1", fetch = globalThis.fetch.bind(globalThis) } = {}) {
    super();
    this.registry = registry;
    this.language = registry.fallback;
    this.locale = registry.fallback;
    this.#base = base;
    this.#fetch = fetch;
  }

  /** `locale`: setting of the signed-in person (`GET /me`), takes precedence. */
  static async load({ locale, preferred = globalThis.navigator?.languages ?? [], ...options } = {}) {
    const base = options.base ?? "/api/v1";
    const get = options.fetch ?? globalThis.fetch.bind(globalThis);
    const i18n = new I18n(await getJson(get, `${base}/languages`), options);
    const wanted = [locale, stored(), ...preferred];
    await i18n.use(negotiate(i18n.registry, wanted), wanted);
    return i18n;
  }

  /** Loads a language. `wanted` supplies the region for dates and numbers (e.g. de-AT). */
  async use(code, wanted = globalThis.navigator?.languages ?? []) {
    const { fallback } = this.registry;
    const load = async (c) => (await getJson(this.#fetch, `${this.#base}/i18n/${encodeURIComponent(c)}`)).messages;
    const [messages, fallbackMessages] = await Promise.all([
      load(code),
      Object.keys(this.#fallback).length || code === fallback ? this.#fallback : load(fallback),
    ]);
    this.#messages = messages;
    this.#fallback = code === fallback ? messages : fallbackMessages;
    this.language = code;
    this.locale = wanted.find((w) => w?.toLowerCase().split("-")[0] === code) ?? code;
    this.dispatchEvent(new Event("change"));
  }

  /** Choice by the person: load and remember in the browser. */
  async choose(code) {
    await this.use(code);
    try {
      globalThis.localStorage?.setItem(STORAGE_KEY, code);
    } catch {
      // not stored, only applies to this page
    }
  }

  t(key, args) {
    return fill(this.#messages[key] ?? this.#fallback[key] ?? key, args);
  }

  /** Plural by the rules of the language (CLDR): `plural("ui.entries.count", 3)`. */
  plural(key, count, args) {
    const values = { count: this.number(count), ...args };
    const pick = (messages, language) =>
      messages[`${key}.${new Intl.PluralRules(language).select(count)}`] ?? messages[`${key}.other`];
    const text = pick(this.#messages, this.language) ?? pick(this.#fallback, this.registry.fallback);
    return text === undefined ? key : fill(text, values);
  }

  number(value, options) {
    return new Intl.NumberFormat(this.locale, options).format(value);
  }

  date(value, options = { dateStyle: "medium" }) {
    return new Intl.DateTimeFormat(this.locale, options).format(value);
  }

  time(value, options = { timeStyle: "short" }) {
    return new Intl.DateTimeFormat(this.locale, options).format(value);
  }

  /** Sets texts (never HTML) for data-i18n, data-i18n-label and data-i18n-placeholder. */
  apply(root) {
    const doc = root.ownerDocument ?? root;
    doc.documentElement.lang = this.language;
    for (const el of root.querySelectorAll("[data-i18n]")) el.textContent = this.t(el.dataset.i18n);
    for (const el of root.querySelectorAll("[data-i18n-label]")) {
      el.setAttribute("aria-label", this.t(el.dataset.i18nLabel));
    }
    for (const el of root.querySelectorAll("[data-i18n-placeholder]")) {
      el.setAttribute("placeholder", this.t(el.dataset.i18nPlaceholder));
    }
  }
}

async function getJson(get, url) {
  const response = await get(url, { headers: { accept: "application/json" } });
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return response.json();
}

if (globalThis.customElements && !customElements.get("ppc-time-language")) {
  /** Labelled selection list; every language is shown in its own name. */
  class LanguageSelect extends HTMLElement {
    #i18n;
    #update = () => this.#render();

    set i18n(value) {
      this.#i18n?.removeEventListener("change", this.#update);
      this.#i18n = value;
      if (this.isConnected) value.addEventListener("change", this.#update);
      this.#build();
    }

    connectedCallback() {
      this.#i18n?.addEventListener("change", this.#update);
    }

    disconnectedCallback() {
      this.#i18n?.removeEventListener("change", this.#update);
    }

    #build() {
      const label = document.createElement("label");
      const text = document.createElement("span");
      const select = document.createElement("select");
      for (const { code, name } of this.#i18n.registry.languages) {
        const option = new Option(name, code);
        option.lang = code;
        select.append(option);
      }
      select.addEventListener("change", async () => {
        try {
          await this.#i18n.choose(select.value);
        } catch {
          select.value = this.#i18n.language; // loading failed: the previous language stays
          return;
        }
        this.dispatchEvent(new Event("chosen"));
      });
      label.append(text, " ", select);
      if (this.hasAttribute("compact")) {
        // The list lies invisibly above the current language, which is only as wide as its name.
        text.className = "visually-hidden";
        label.append(this.#current("name"), this.#current("code"));
      }
      this.replaceChildren(label);
      this.#render();
    }

    #current(className) {
      const el = document.createElement("span");
      el.className = className;
      el.setAttribute("aria-hidden", "true");
      return el;
    }

    #render() {
      const { language, registry } = this.#i18n;
      this.querySelector("span").textContent = this.#i18n.t("ui.language");
      this.querySelector("select").value = language;
      if (!this.hasAttribute("compact")) return;
      this.querySelector(".name").textContent = registry.languages.find((l) => l.code === language)?.name ?? language;
      this.querySelector(".code").textContent = language.toUpperCase();
    }
  }
  customElements.define("ppc-time-language", LanguageSelect);
}
