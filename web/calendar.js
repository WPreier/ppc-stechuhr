// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/**
 * Arithmetic of the calendar, without DOM. A day is a column of 1440 minutes on the wall clock;
 * minutes may have fractions because stored times have seconds.
 */

import { addDays, clockTime, dayKey, fromInput, toInput } from "./time.js";

export const DAY = 1440;
const MINUTE = 60_000;
/** Differences below this are rounding, not time (in minutes, about 6 ms). */
const EPSILON = 1e-4;

/** Point in time → minutes after midnight. */
export function minuteOf(at, tz) {
  const [hour, minute] = toInput(at, tz).slice(11).split(":").map(Number);
  return hour * 60 + minute + (at % MINUTE) / MINUTE;
}

/** Minutes after midnight of a day → point in time in milliseconds. */
export function pointAt(day, minute, tz) {
  if (minute >= DAY) return pointAt(addDays(day, 1), minute - DAY, tz);
  const whole = Math.floor(minute);
  return Date.parse(fromInput(`${day}T${clockTime(whole)}`, tz)) + Math.round((minute - whole) * MINUTE);
}

/**
 * Cuts items with `start_at` and `end_at` at midnight: `{item, day, from, to, whole}` per day, where `whole`
 * says that the item lies within this day. Without an end it lasts until `now`.
 */
export function spans(items, tz, now) {
  return items.flatMap((item) => {
    const start = Date.parse(item.start_at);
    const end = Math.max(start, item.end_at ? Date.parse(item.end_at) : now);
    const first = dayKey(start, tz);
    const last = dayKey(Math.max(start, end - 1), tz);
    const parts = [];
    for (let day = first; day <= last; day = addDays(day, 1)) {
      const from = day === first ? minuteOf(start, tz) : 0;
      const to = dayKey(end, tz) === day ? minuteOf(end, tz) : DAY;
      // When the clocks go back, an entry can end at an earlier time of day than it starts.
      parts.push({ item, day, from, to: Math.max(from, to), whole: first === last });
    }
    return parts;
  });
}

/** Nearest step of the grid or, if it is not farther away, one of the `marks`, for example where another entry ends. */
export function snap(minute, step, marks = []) {
  return [...marks, Math.round(minute / step) * step].reduce((a, b) => (Math.abs(b - minute) < Math.abs(a - minute) ? b : a));
}

/** Free time around a minute of a day until `limit`; `null` if it is taken. */
export function gap(taken, minute, limit = DAY) {
  if (minute >= limit || taken.some((s) => s.from <= minute && s.to > minute)) return null;
  return {
    from: Math.max(0, ...taken.filter((s) => s.to <= minute).map((s) => s.to)),
    to: Math.min(limit, ...taken.filter((s) => s.from > minute).map((s) => s.from)),
  };
}

/**
 * New time drawn from `anchor` to `minute`, within the free time around the anchor; `null` if there is none.
 * Without `minute` (a click) it is an hour from the step before the anchor on.
 */
export function draw(taken, anchor, minute, step, limit = DAY) {
  const free = gap(taken, anchor, limit);
  if (!free) return null;
  const inside = (x) => Math.min(Math.max(x, free.from), free.to);
  const begin = inside(Math.floor(anchor / step) * step);
  if (minute === undefined) return { from: begin, to: inside(begin + 60) };
  const other = inside(snap(minute, step, [free.from, free.to]));
  return other > begin ? { from: begin, to: other } : { from: other, to: inside(begin + step) };
}

/**
 * Entry of `length` minutes whose start is dragged to `minute`. `clash` says that it does not fit there: another
 * entry is in the way or it would end after `limit`.
 */
export function move(taken, minute, length, step, limit = DAY) {
  const wanted = snap(minute, step, taken.flatMap((s) => [s.to, s.from - length]));
  // Where it cannot fit anyway, for example tomorrow, it stays under the pointer.
  const from = Math.max(0, Math.min(wanted, (limit < length ? DAY : limit) - length));
  const to = from + length;
  return { from, to, clash: to > limit + EPSILON || taken.some((s) => s.from < to - EPSILON && s.to > from + EPSILON) };
}

/** Entry whose `edge` (`from` or `to`) is dragged to `minute`; it stops at its neighbours and keeps at least a minute. */
export function resize(taken, span, edge, minute, step, limit = DAY) {
  if (edge === "from") {
    const least = Math.max(0, ...taken.filter((s) => s.to <= span.from + EPSILON).map((s) => s.to));
    return { from: Math.max(least, Math.min(snap(minute, step, [least]), span.to - 1)), to: span.to };
  }
  const most = Math.min(limit, ...taken.filter((s) => s.from >= span.to - EPSILON).map((s) => s.from));
  return { from: span.from, to: Math.min(most, Math.max(snap(minute, step, [most]), span.from + 1)) };
}

/**
 * Point in time for the server. Where it meets another entry (`edge` `end_at` or `start_at`), it becomes exactly that
 * one: stored times have microseconds, which are lost in milliseconds and would make the two overlap.
 */
export function exact(at, entries, edge) {
  return entries.map((e) => e[edge]).find((x) => x && Math.abs(Date.parse(x) - at) <= 10) ?? new Date(at).toISOString();
}
