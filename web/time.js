// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Time arithmetic in the person's time zone, without DOM. Days are keys `YYYY-MM-DD`. */

const formats = new Map();

function parts(ms, tz) {
  let f = formats.get(tz);
  if (!f) {
    f = new Intl.DateTimeFormat("en-US", {
      timeZone: tz,
      hourCycle: "h23",
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
    formats.set(tz, f);
  }
  return Object.fromEntries(f.formatToParts(ms).map((p) => [p.type, p.value]));
}

const ms = (value) => (typeof value === "string" ? Date.parse(value) : +value);

/** Offset of the zone from UTC in milliseconds. */
function offset(at, tz) {
  const p = parts(at, tz);
  return Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second) - Math.floor(at / 1000) * 1000;
}

/** Point in time → value for `<input type="datetime-local">` (minutes, truncated). */
export function toInput(value, tz) {
  const p = parts(ms(value), tz);
  return `${p.year}-${p.month}-${p.day}T${p.hour}:${p.minute}`;
}

/**
 * Value from `datetime-local` → RFC 3339 in UTC. For the repeated hour in autumn the first
 * one applies; in the missing hour in spring the time moves forward by the gap.
 */
export function fromInput(local, tz) {
  const utc = Date.parse(`${local}Z`);
  if (Number.isNaN(utc)) return null;
  const before = offset(utc - 86_400_000, tz);
  const after = offset(utc + 86_400_000, tz);
  const hit = [utc - before, utc - after].find((t) => t + offset(t, tz) === utc);
  return new Date(hit ?? utc - before).toISOString();
}

export const dayKey = (value, tz) => toInput(value, tz).slice(0, 10);

export function addDays(key, days) {
  return new Date(Date.parse(`${key}T00:00:00Z`) + days * 86_400_000).toISOString().slice(0, 10);
}

/** Monday of the week. */
export function weekStart(key) {
  return addDays(key, -((new Date(`${key}T00:00:00Z`).getUTCDay() + 6) % 7));
}

/**
 * First and last day of `week`, `last_week`, `month`, `last_month` or `year`, seen from the day `today`.
 */
export function period(name, today) {
  const [year, month] = today.split("-").map(Number);
  const day = (y, m, d) => new Date(Date.UTC(y, m - 1, d)).toISOString().slice(0, 10);
  const monday = weekStart(today);
  return {
    week: [monday, addDays(monday, 6)],
    last_week: [addDays(monday, -7), addDays(monday, -1)],
    month: [day(year, month, 1), day(year, month + 1, 0)],
    last_month: [day(year, month - 1, 1), day(year, month, 0)],
    year: [day(year, 1, 1), day(year, 12, 31)],
  }[name];
}

/** Start of a day as a point in time in milliseconds. */
export const dayStart = (key, tz) => Date.parse(fromInput(`${key}T00:00`, tz));

/** Duration as `h:mm`, with `seconds` as `h:mm:ss`. */
export function duration(value, seconds = false) {
  const total = Math.max(0, Math.floor(value / 1000));
  const two = (n) => String(n).padStart(2, "0");
  const text = `${Math.floor(total / 3600)}:${two(Math.floor(total / 60) % 60)}`;
  return seconds ? `${text}:${two(total % 60)}` : text;
}

/** Difference as `+h:mm` or `−h:mm`; less than a minute is `0:00`. */
export function signed(value) {
  const text = duration(Math.abs(value));
  return text === "0:00" ? text : `${value < 0 ? "−" : "+"}${text}`;
}

const STATE_AFTER = { in: "in", break_end: "in", break_start: "break", out: "out" };
const STATE_BEFORE = { in: "out", break_end: "break", break_start: "in", out: "in" };

/**
 * Segments `{state: "in"|"break", from, to}` from stamps between `from` and `to` (ms).
 * `initial` only applies if there is no stamp in the period; otherwise the state at the
 * start follows from the first stamp.
 */
export function presence(events, from, to, initial = "out") {
  const segments = [];
  let state = events.length ? STATE_BEFORE[events[0].kind] : initial;
  let since = from;
  const close = (at) => {
    if (state !== "out" && at > since) segments.push({ state, from: since, to: at });
  };
  for (const e of events) {
    const at = Math.min(Math.max(ms(e.server_time), from), to);
    close(at);
    state = STATE_AFTER[e.kind];
    since = at;
  }
  close(to);
  return segments;
}

/** Any Monday, for the names of the weekdays. */
export const MONDAY = "2026-01-05";

/** Minutes after midnight as `HH:MM`. */
export const clockTime = (minutes) => [Math.floor(minutes / 60), minutes % 60].map((n) => String(n).padStart(2, "0")).join(":");

/** Sum of the segments of one state between `from` and `to`. */
export function sum(segments, state, from = -Infinity, to = Infinity) {
  return segments
    .filter((s) => s.state === state)
    .reduce((n, s) => n + Math.max(0, Math.min(s.to, to) - Math.max(s.from, from)), 0);
}

/**
 * Input has minute precision, stored times do not. If an entry starts in the same minute in which
 * another one ends, it follows on exactly there instead of overlapping by seconds.
 */
export function snapStart(start, entries, ignore) {
  const at = ms(start);
  const end = entries
    .filter((e) => e.id !== ignore && e.end_at && !e.voided_at)
    .map((e) => e.end_at)
    .find((e) => Math.floor(ms(e) / 60_000) * 60_000 === at);
  return end ?? start;
}
