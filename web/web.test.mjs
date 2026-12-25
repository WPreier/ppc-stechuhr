// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0
// Usage: node --test web/*.test.mjs

import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import { test } from "node:test";

import { qrMatrix } from "./qr.js";
import { addDays, dayStart, duration, fromInput, period, presence, snapStart, sum, toInput, weekStart } from "./time.js";

const VIENNA = "Europe/Vienna";
const web = new URL("./", import.meta.url);
const files = (await readdir(web, { recursive: true, withFileTypes: true }))
  .filter((f) => f.isFile())
  .map((f) => `${f.parentPath}/${f.name}`.replace(/\/+/g, "/").slice(web.pathname.length));

test("Input applies in the person's time zone, also when the clocks change", () => {
  assert.equal(fromInput("2026-12-23T08:00", VIENNA), "2026-12-23T07:00:00.000Z");
  assert.equal(fromInput("2026-07-01T08:00", VIENNA), "2026-07-01T06:00:00.000Z");
  assert.equal(fromInput("2026-10-25T02:30", VIENNA), "2026-10-25T00:30:00.000Z", "repeated hour: the first one");
  assert.equal(fromInput("2026-10-25T03:00", VIENNA), "2026-10-25T02:00:00.000Z");
  assert.equal(toInput(fromInput("2026-03-29T02:30", VIENNA), VIENNA), "2026-03-29T03:30", "missing hour");
  assert.equal(fromInput("2026-01-01T00:00", "America/New_York"), "2026-01-01T05:00:00.000Z");
  assert.equal(fromInput("", VIENNA), null);
  assert.equal(toInput("2026-12-23T23:30:59.999Z", VIENNA), "2026-12-24T00:30");
  assert.equal(dayStart("2026-10-26", VIENNA) - dayStart("2026-10-25", VIENNA), 25 * 3_600_000);
});

test("Weeks start on Monday", () => {
  assert.equal(weekStart("2026-12-23"), "2026-12-21");
  assert.equal(weekStart("2026-12-27"), "2026-12-21");
  assert.equal(weekStart("2027-01-01"), "2026-12-28");
  assert.equal(addDays("2026-12-28", 7), "2027-01-04");
});

test("Periods for reports", () => {
  assert.deepEqual(period("week", "2027-01-01"), ["2026-12-28", "2027-01-03"]);
  assert.deepEqual(period("last_week", "2027-01-01"), ["2026-12-21", "2026-12-27"]);
  assert.deepEqual(period("month", "2028-02-29"), ["2028-02-01", "2028-02-29"]);
  assert.deepEqual(period("last_month", "2027-01-31"), ["2026-12-01", "2026-12-31"]);
  assert.deepEqual(period("year", "2026-07-01"), ["2026-01-01", "2026-12-31"]);
});

test("Duration", () => {
  assert.equal(duration(0), "0:00");
  assert.equal(duration(3_661_999, true), "1:01:01");
  assert.equal(duration(26 * 3_600_000), "26:00");
  assert.equal(duration(-5), "0:00");
});

test("Presence from stamps", () => {
  const at = (h, m = 0) => Date.UTC(2026, 0, 1, h, m);
  const e = (kind, h, m) => ({ kind, server_time: new Date(at(h, m)).toISOString() });
  const day = [e("in", 8), e("break_start", 12), e("break_end", 12, 30), e("out", 16, 30)];
  const s = presence(day, at(0), at(24));
  assert.equal(sum(s, "in"), 8 * 3_600_000);
  assert.equal(sum(s, "break"), 1_800_000);
  assert.equal(sum(s, "in", at(8), at(9)), 3_600_000);
  assert.equal(sum(presence([e("out", 2)], at(0), at(24)), "in"), 2 * 3_600_000, "night shift: present before the start");
  assert.equal(sum(presence([e("in", 20)], at(0), at(22)), "in"), 2 * 3_600_000, "still running");
  assert.equal(sum(presence([], at(0), at(3), "in"), "in"), 3 * 3_600_000);
  assert.deepEqual(presence([], at(0), at(3)), []);
});

test("A start follows on from an end in the same minute", () => {
  const entries = [
    { id: "a", end_at: "2026-12-23T09:05:23.5Z", voided_at: null },
    { id: "b", end_at: "2026-12-23T10:00:30Z", voided_at: "2026-12-23T11:00:00Z" },
  ];
  assert.equal(snapStart("2026-12-23T09:05:00.000Z", entries), "2026-12-23T09:05:23.5Z");
  assert.equal(snapStart("2026-12-23T09:05:00.000Z", entries, "a"), "2026-12-23T09:05:00.000Z");
  assert.equal(snapStart("2026-12-23T09:06:00.000Z", entries), "2026-12-23T09:06:00.000Z");
  assert.equal(snapStart("2026-12-23T10:00:00.000Z", entries), "2026-12-23T10:00:00.000Z", "voided");
});

test("QR code has the right size and markers", () => {
  assert.equal(qrMatrix("a").length, 21);
  const big = qrMatrix("x".repeat(400));
  assert.equal(big.length, 15 * 4 + 17);
  assert.deepEqual(big[0].slice(0, 9), [true, true, true, true, true, true, true, false, big[0][8]]);
  assert.throws(() => qrMatrix("x".repeat(700)), RangeError);
});

test("Service worker keeps exactly the delivered files", async () => {
  const sw = await readFile(new URL("sw.js", web), "utf8");
  const listed = [...sw.match(/const FILES = \[(.*?)\];/s)[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  const wanted = files
    .filter((f) => f !== "sw.js" && !f.endsWith(".test.mjs"))
    .map((f) => (f === "index.html" ? "/" : `/${f}`));
  assert.deepEqual(listed, wanted.sort());
  const version = (await readFile(new URL("../VERSION", web), "utf8")).trim();
  assert.match(sw, new RegExp(`const VERSION = "${version}";`));
});

test("Every text used in the interface exists", async () => {
  const messages = JSON.parse(await readFile(new URL("../i18n/messages/de.json", web), "utf8"));
  let seen = 0;
  for (const f of files.filter((x) => x.endsWith(".js"))) {
    const source = await readFile(new URL(f, web), "utf8");
    for (const [, key] of source.matchAll(/"(ui\.[a-z_.]+)"/g)) {
      assert.ok(messages[key] ?? messages[`${key}.other`], `${key} in ${f}`);
      seen++;
    }
    // Composed keys such as `ui.role.${…}`: there must be texts with this beginning.
    for (const [, prefix] of source.matchAll(/`(ui\.[a-z_.]+\.)\$\{/g)) {
      assert.ok(Object.keys(messages).some((k) => k.startsWith(prefix)), `${prefix} in ${f}`);
    }
  }
  assert.ok(seen > 80, String(seen));
});

test("Page contains no inline scripts, inline styles or foreign sources (CSP)", async () => {
  for (const f of files.filter((x) => /\.(html|js|css)$/.test(x))) {
    const source = await readFile(new URL(f, web), "utf8");
    assert.doesNotMatch(source, /innerHTML|insertAdjacentHTML|\beval\(|new Function/, f);
    if (f.endsWith(".html")) assert.doesNotMatch(source, /<script>|<style|\sstyle=|\son\w+=|https?:/, f);
  }
});
