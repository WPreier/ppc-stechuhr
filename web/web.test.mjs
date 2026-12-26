// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0
// Usage: node --test web/*.test.mjs

import assert from "node:assert/strict";
import { readFile, readdir } from "node:fs/promises";
import { test } from "node:test";

import { draw, exact, gap, minuteOf, move, pointAt, resize, snap, spans } from "./calendar.js";
import { money, moneyInput, parseMoney, ratesOf } from "./money.js";
import { qrMatrix } from "./qr.js";
import { addDays, dayStart, duration, fromInput, period, presence, signed, snapStart, sum, toInput, weekStart } from "./time.js";
import { gaps, parseHours, place, plan, total } from "./timesheet.js";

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
  assert.deepEqual([5_400_000, -5_459_999, -59_999, 0].map(signed), ["+1:30", "−1:30", "0:00", "0:00"]);
});

test("Amounts", () => {
  const i18n = { number: (value, options) => new Intl.NumberFormat("de-AT", options).format(value) };
  assert.deepEqual([" 85 ", "85,5", "85.50", "0", "999999,99"].map((x) => parseMoney(x)), [8500, 8550, 8550, 0, 99_999_999]);
  assert.deepEqual(["", "-1", "1.234", "1.234,50", "85 €", "1e3", "1000000", ","].map((x) => parseMoney(x)), Array(8).fill(null));
  assert.deepEqual([parseMoney("1500000", 9), parseMoney("1000000000", 9)], [150_000_000, null]);
  assert.equal(moneyInput(123_450, i18n), "1234,50");
  assert.equal(parseMoney(moneyInput(123_450, i18n)), 123_450);
  assert.match(money(-8505, "EUR", i18n), /85,05/);
});

test("The rate that applies and the next one", () => {
  const rate = (valid_from, cents, kind = "hourly", subject_id = "a") => ({ kind, subject_id, valid_from, cents });
  const rates = [rate("2027-06-01", 3), rate("2027-01-01", 2), rate("2026-12-25", null), rate("2026-01-01", 1), rate("2026-12-25", 9, "cost")];
  const { all, current, next } = ratesOf(rates, "hourly", "a", "2026-12-25");
  assert.deepEqual([all.length, current.cents, next.cents], [4, null, 2]);
  assert.deepEqual(ratesOf(rates, "hourly", null, "2026-12-25"), { all: [], current: undefined, next: undefined });
  assert.equal(ratesOf(rates, "hourly", "a", "2025-12-31").current, undefined);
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

const HOUR = 3_600_000;
const clock = (time) => Date.parse(`2026-12-22T${time}Z`);
const entry = (from, to, id = from) => ({ id, start_at: `2026-12-22T${from}Z`, end_at: to && `2026-12-22T${to}Z` });
const span = ({ from, to }) => [from, to].map((x) => new Date(x).toISOString().slice(11, 16)).join("-");
const DAY = { from: clock("00:00"), morning: clock("08:00"), to: clock("00:00") + 24 * HOUR };
const NEXT_DAY = DAY.to + 9 * HOUR;

test("Timesheet reads hours in several notations", () => {
  for (const text of ["7:30", "7,5", "7.5", " 07:30 "]) assert.equal(parseHours(text), 7.5 * HOUR, text);
  assert.equal(parseHours("8"), 8 * HOUR);
  assert.equal(parseHours(":45"), 0.75 * HOUR);
  assert.equal(parseHours(",25"), 0.25 * HOUR);
  assert.equal(parseHours(""), 0);
  assert.equal(parseHours("24"), 24 * HOUR);
  assert.equal(parseHours("120:30", 9999 * HOUR), 120.5 * HOUR);
  for (const text of ["24:01", "25", "7:5", "7:60", "x", "-1", "1e1", ":", ",", "7,5h", "100"]) assert.equal(parseHours(text), null, text);
});

test("Timesheet puts new hours into free time", () => {
  const at = (list, hours, to = DAY.to) => place(gaps(list, DAY.from, to), DAY.morning, hours * HOUR)?.map(span);
  assert.deepEqual(at([], 8), ["08:00-16:00"]);
  assert.deepEqual(at([entry("08:00", "10:00")], 3), ["10:00-13:00"]);
  assert.deepEqual(at([entry("10:00", "11:00")], 3), ["11:00-14:00"], "in one piece if possible");
  assert.deepEqual(at([entry("10:00", "11:00")], 7, clock("17:00")), ["08:00-10:00", "11:00-16:00"], "today: nothing in the future");
  assert.deepEqual(at([], 8, clock("15:00")), ["07:00-15:00"], "before the morning only what is missing");
  assert.deepEqual(at([entry("12:00", null)], 6), ["06:00-12:00"], "a running timer blocks everything after it");
  assert.deepEqual(at([entry("08:00:10.000000", "09:59:30.000001")], 1), ["10:00-11:00"], "whole minutes");
  assert.equal(at([entry("06:00", "20:00")], 11), undefined);
  assert.deepEqual(at([], 24), ["00:00-00:00"]);
});

test("Timesheet changes a cell to the hours entered", () => {
  const steps = (cell, others, hours, now = NEXT_DAY) => {
    const p = plan(cell, [...cell, ...others], hours * HOUR, DAY, now);
    return p && [p.resize.map((r) => `${r.entry.id}>${new Date(r.end).toISOString().slice(11, 23)}`), p.void.map((e) => e.id), p.create.map(span)];
  };
  const a = entry("08:00", "10:00", "a");
  const b = entry("10:00", "13:00", "b");
  const c = entry("14:00", "15:00", "c");
  assert.deepEqual(steps([], [], 2), [[], [], ["08:00-10:00"]]);
  assert.deepEqual(steps([a], [], 2), [[], [], []]);
  assert.deepEqual(steps([a], [], 4), [["a>12:00:00.000"], [], []]);
  assert.deepEqual(steps([a], [b], 4), [[], [], ["13:00-15:00"]], "no room behind it: the recorded times stay");
  assert.deepEqual(steps([a], [], 4, clock("11:00")), [[], [], ["07:00-08:00", "10:00-11:00"]], "not into the future");
  assert.deepEqual(steps([a], [b], 0.5), [["a>08:30:00.000"], [], []]);
  assert.deepEqual(steps([c, a], [b], 1.5), [["a>09:30:00.000"], ["c"], []], "from the end");
  assert.deepEqual(steps([a, c], [b], 2), [[], ["c"], []]);
  assert.deepEqual(steps([a, c], [], 0), [[], ["c", "a"], []]);
  assert.equal(steps([], [], 1, DAY.from - HOUR), null, "future");
  const precise = entry("08:00:00.123456", "09:00:00.123456", "p");
  assert.deepEqual(steps([precise], [], 2), [["p>10:00:00.124"], [], []], "not a second short in reports");
  assert.equal(total([a, entry("12:00", null)], clock("12:30")), 2.5 * HOUR);
});

test("Calendar cuts entries at midnight, on the wall clock", () => {
  const cut = (from, to, now) => spans([{ start_at: from, end_at: to }], VIENNA, now).map((p) => [p.day, p.from, p.to, p.whole]);
  assert.deepEqual(cut("2026-12-22T07:00:00Z", "2026-12-22T08:30:30Z"), [["2026-12-22", 480, 570.5, true]]);
  assert.deepEqual(cut("2026-12-22T21:00:00Z", "2026-12-22T23:00:00Z"), [["2026-12-22", 1320, 1440, true]], "until midnight");
  assert.deepEqual(cut("2026-12-22T21:00:00Z", "2026-12-23T01:00:00Z"), [["2026-12-22", 1320, 1440, false], ["2026-12-23", 0, 120, false]]);
  assert.deepEqual(cut("2026-12-22T07:00:00Z", null, Date.parse("2026-12-22T07:15:00Z")), [["2026-12-22", 480, 495, true]], "running");
  assert.deepEqual(cut("2026-12-22T07:00:00Z", null, Date.parse("2026-12-22T06:59:59Z")), [["2026-12-22", 480, 480, true]]);
  assert.deepEqual(cut("2026-10-25T00:50:00Z", "2026-10-25T01:10:00Z"), [["2026-10-25", 170, 170, true]], "repeated hour");
  for (const minute of [0, 480.5, 1439]) assert.equal(minuteOf(pointAt("2026-10-25", minute, VIENNA), VIENNA), minute);
  assert.equal(pointAt("2026-12-22", 1440, VIENNA), dayStart("2026-12-23", VIENNA));
});

test("Calendar offers the grid and the edges of other entries", () => {
  const taken = [{ from: 480, to: 607.5 }, { from: 720, to: 780 }];
  assert.deepEqual([snap(610, 15), snap(610, 15, [607.5]), snap(614, 15, [607.5])], [615, 607.5, 615]);
  assert.deepEqual(gap(taken, 650), { from: 607.5, to: 720 });
  assert.deepEqual([gap(taken, 500), gap([], 900, 800), gap([], 700, 800)], [null, null, { from: 0, to: 800 }]);
  assert.deepEqual(draw(taken, 640, undefined, 15), { from: 630, to: 690 });
  assert.deepEqual(draw(taken, 610, undefined, 15), { from: 607.5, to: 667.5 }, "follows on");
  assert.deepEqual(draw(taken, 640, 900, 15), { from: 630, to: 720 }, "stops at the next one");
  assert.deepEqual(draw(taken, 700, 640, 15), { from: 645, to: 705 }, "upwards");
  assert.equal(draw(taken, 500, 640, 15), null);
  assert.deepEqual(move(taken, 611, 60, 15), { from: 607.5, to: 667.5, clash: false });
  assert.deepEqual(move(taken, 658, 60, 15), { from: 660, to: 720, clash: false });
  assert.equal(move(taken, 690, 60, 15).clash, true);
  assert.deepEqual(move([], 1430, 60, 15), { from: 1380, to: 1440, clash: false });
  assert.deepEqual(move([], 700, 60, 15, 720), { from: 660, to: 720, clash: false }, "not into the future");
  assert.deepEqual(move([], 700, 60, 15, 0), { from: 705, to: 765, clash: true }, "tomorrow");
  const span = { from: 630, to: 690 };
  assert.deepEqual(resize(taken, span, "to", 800, 15), { from: 630, to: 720 });
  assert.deepEqual(resize(taken, span, "from", 100, 15), { from: 607.5, to: 690 });
  assert.deepEqual(resize(taken, span, "to", 500, 15), { from: 630, to: 631 });
  assert.deepEqual(resize(taken, span, "to", 713, 15, 700), { from: 630, to: 700 });
});

test("Calendar joins entries without losing microseconds", () => {
  const list = [{ start_at: "2026-12-22T08:00:00Z", end_at: "2026-12-22T09:00:00.123456Z" }, { start_at: "2026-12-22T10:00:00Z", end_at: null }];
  assert.equal(exact(Date.parse("2026-12-22T09:00:00.123Z"), list, "end_at"), "2026-12-22T09:00:00.123456Z");
  assert.equal(exact(Date.parse("2026-12-22T09:01:00Z"), list, "end_at"), "2026-12-22T09:01:00.000Z");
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
