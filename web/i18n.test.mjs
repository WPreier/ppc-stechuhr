// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0
// Aufruf: node --test web/i18n.test.mjs

import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";

import { I18n, fill, negotiate } from "./i18n.js";

const read = async (path) => JSON.parse(await readFile(new URL(`../i18n/${path}`, import.meta.url)));
const registry = await read("languages.json");

/** Ersetzt den Server: liest dieselben Dateien, die er einbettet. */
async function fakeFetch(url) {
  if (url === "/api/v1/languages") return { ok: true, json: async () => registry };
  const code = url.replace("/api/v1/i18n/", "");
  return { ok: true, json: async () => ({ language: code, messages: await read(`messages/${code}.json`) }) };
}
const load = (options) => I18n.load({ fetch: fakeFetch, preferred: [], ...options });

test("Sprachwahl", () => {
  assert.equal(negotiate(registry, []), "de");
  assert.equal(negotiate(registry, ["de-AT", "en"]), "de");
  assert.equal(negotiate(registry, ["el-GR", "PL"]), "pl");
  assert.equal(negotiate(registry, ["el-GR"]), "en");
});

test("Platzhalter werden einmal ersetzt", () => {
  assert.equal(fill("{a} {b}", { a: "{b}" }), "{b} {b}");
});

test("Einstellung der Person hat Vorrang, Region bleibt für Zahlen", async () => {
  const i18n = await load({ locale: "de-AT", preferred: ["fr"] });
  assert.equal(i18n.language, "de");
  assert.equal(i18n.locale, "de-AT");
  assert.equal(i18n.t("ui.clock.in"), "Kommen");
  await i18n.choose("sv");
  assert.equal(i18n.t("ui.clock.in"), "Stämpla in");
  assert.equal(i18n.t("gibt.es.nicht"), "gibt.es.nicht");
});

test("Jede Sprache hat genau ihre Mehrzahlformen", async () => {
  for (const { code } of registry.languages) {
    assert.deepEqual(Intl.PluralRules.supportedLocalesOf(code), [code]);
    const messages = await read(`messages/${code}.json`);
    const known = new Intl.PluralRules(code).resolvedOptions().pluralCategories;
    const present = Object.keys(messages)
      .filter((k) => k.startsWith("ui.entries.count."))
      .map((k) => k.split(".").pop());
    // "many" steht in romanischen Sprachen nur für Millionen und fällt dort auf "other" zurück.
    const romance = ["ca", "es", "fr", "it", "pt"].includes(code);
    const wanted = known.filter((c) => !(romance && c === "many"));
    assert.deepEqual(present.sort(), wanted.sort(), code);
  }
  const pl = await load({ locale: "pl" });
  assert.deepEqual(
    [1, 3, 5].map((n) => pl.plural("ui.entries.count", n)),
    ["1 wpis", "3 wpisy", "5 wpisów"],
  );
});
