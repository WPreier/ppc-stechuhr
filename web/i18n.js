// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/**
 * Mehrsprachigkeit für die Web-Oberfläche, ohne Fremdbibliotheken (docs/I18N.md).
 *
 *   const i18n = await I18n.load();
 *   i18n.t("ui.clock.since", { time: i18n.time(new Date()) });
 *   i18n.apply(document);              // füllt alle Elemente mit data-i18n="schlüssel"
 *
 * Sprachauswahl: <stechuhr-language></stechuhr-language> und dann `element.i18n = i18n`.
 */

const STORAGE_KEY = "stechuhr.language";

/** Wählt die erste unterstützte Sprache aus `wanted`, sonst die Ersatzsprache. */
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

/** Ersetzt {name} in einem Durchgang; unbekannte Platzhalter bleiben stehen. */
export function fill(template, args = {}) {
  return template.replace(/\{(\w+)\}/g, (all, name) => (Object.hasOwn(args, name) ? String(args[name]) : all));
}

function stored() {
  try {
    return globalThis.localStorage?.getItem(STORAGE_KEY) ?? null;
  } catch {
    return null; // Speicher gesperrt: dann nur Browser-Sprache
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

  /** `locale`: Einstellung der angemeldeten Person (`GET /me`), hat Vorrang. */
  static async load({ locale, preferred = globalThis.navigator?.languages ?? [], ...options } = {}) {
    const base = options.base ?? "/api/v1";
    const get = options.fetch ?? globalThis.fetch.bind(globalThis);
    const i18n = new I18n(await getJson(get, `${base}/languages`), options);
    const wanted = [locale, stored(), ...preferred];
    await i18n.use(negotiate(i18n.registry, wanted), wanted);
    return i18n;
  }

  /** Lädt eine Sprache. `wanted` liefert die Region für Datum und Zahl (z. B. de-AT). */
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

  /** Auswahl durch die Person: laden und im Browser merken. */
  async choose(code) {
    await this.use(code);
    try {
      globalThis.localStorage?.setItem(STORAGE_KEY, code);
    } catch {
      // nicht gespeichert, gilt nur für diese Seite
    }
  }

  t(key, args) {
    return fill(this.#messages[key] ?? this.#fallback[key] ?? key, args);
  }

  /** Mehrzahl nach den Regeln der Sprache (CLDR): `plural("ui.entries.count", 3)`. */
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

  /** Setzt Texte (nie HTML) für data-i18n, data-i18n-label und data-i18n-placeholder. */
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

if (globalThis.customElements && !customElements.get("stechuhr-language")) {
  /** Beschriftete Auswahlliste; jede Sprache steht in ihrem eigenen Namen. */
  class LanguageSelect extends HTMLElement {
    #i18n;
    #update = () => this.#render();

    set i18n(value) {
      this.#i18n?.removeEventListener("change", this.#update);
      this.#i18n = value;
      value.addEventListener("change", this.#update);
      this.#build();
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
          select.value = this.#i18n.language; // Laden fehlgeschlagen: bisherige Sprache bleibt
        }
      });
      label.append(text, " ", select);
      this.replaceChildren(label);
      this.#render();
    }

    #render() {
      this.querySelector("span").textContent = this.#i18n.t("ui.language");
      this.querySelector("select").value = this.#i18n.language;
    }
  }
  customElements.define("stechuhr-language", LanguageSelect);
}
