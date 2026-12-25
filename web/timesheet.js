// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/**
 * Arithmetic of the weekly timesheet, without DOM. People enter hours, but entries have a start and
 * an end and must not overlap. This is where hours become times. All values are milliseconds.
 */

const MINUTE = 60_000;
const DAY = 24 * 60 * MINUTE;

const floor = (at) => Math.floor(at / MINUTE) * MINUTE;
const ceil = (at) => Math.ceil(at / MINUTE) * MINUTE;
const start = (entry) => Date.parse(entry.start_at);
const end = (entry) => (entry.end_at ? Date.parse(entry.end_at) : Infinity);
const byStart = (a, b) => start(a) - start(b);

/** Hours as `7:30`, `7,5`, `7.5` or `7`; empty means 0. `null` if it is something else or more than `max`. */
export function parseHours(text, max = DAY) {
  const value = text.trim();
  if (!value) return 0;
  const clock = value.match(/^(\d{0,4}):([0-5]\d)$/);
  let minutes;
  if (clock) minutes = Number(clock[1]) * 60 + Number(clock[2]);
  else if (/^(\d{1,4}([.,]\d{0,2})?|[.,]\d{1,2})$/.test(value)) minutes = Math.round(Number(value.replace(",", ".")) * 60);
  else return null;
  return minutes * MINUTE <= max ? minutes * MINUTE : null;
}

/** Sum of the entries; a running timer counts up to `now`. */
export const total = (entries, now) =>
  entries.reduce((n, e) => n + Math.max(0, Math.min(end(e), e.end_at ? Infinity : now) - start(e)), 0);

/** Free periods between `from` and `to`, in whole minutes. */
export function gaps(entries, from, to) {
  const free = [];
  let at = from;
  for (const e of [...entries].sort(byStart)) {
    free.push({ from: at, to: Math.min(floor(start(e)), to) });
    // Date.parse drops the microseconds, so an end with a fraction counts as the next minute.
    at = Math.max(at, ceil(/\.\d*[1-9]/.test(e.end_at) ? end(e) + 1 : end(e)));
  }
  free.push({ from: at, to });
  return free.filter((g) => g.to > g.from);
}

/**
 * Places `length` in the free periods: in one piece from `morning` on, otherwise spread over the gaps
 * after it and finally before it, as late as possible. `null` if there is not enough room.
 */
export function place(free, morning, length) {
  const late = free.filter((g) => g.to > morning).map((g) => ({ from: Math.max(g.from, morning), to: g.to }));
  const whole = late.find((g) => g.to - g.from >= length);
  if (whole) return [{ from: whole.from, to: whole.from + length }];
  const parts = [];
  let left = length;
  for (const g of late) {
    const n = Math.min(left, g.to - g.from);
    if (n > 0) parts.push({ from: g.from, to: g.from + n });
    left -= n;
  }
  for (const g of free.filter((x) => x.from < morning).reverse()) {
    const to = Math.min(g.to, morning);
    const n = Math.min(left, to - g.from);
    if (n <= 0) continue;
    if (parts[0]?.from === to) parts[0].from = to - n;
    else parts.unshift({ from: to - n, to });
    left -= n;
  }
  return left > 0 ? null : parts;
}

/**
 * Steps that bring the entries of one cell to `target`:
 *
 * - more: the last entry gets longer if there is room behind it, otherwise the difference is added as a new entry;
 * - less: the last entry gets shorter, entries that no longer have any time are voided.
 *
 * `cell` are the finished entries of the cell, `entries` all entries around the day, `day` is
 * `{from, morning, to}`. Returns `{resize: [{entry, end}], void: [entry], create: [{from, to}]}`,
 * or `null` if the day does not have enough room.
 */
export function plan(cell, entries, target, day, now) {
  const steps = { resize: [], void: [], create: [] };
  const list = [...cell].sort(byStart);
  let diff = target - total(list, now);
  // Microseconds of the start are lost here. Without them the entry would be a moment too short,
  // and reports count whole seconds.
  const moved = (entry) => end(entry) + diff + (/\.\d{3}\d*[1-9]/.test(entry.start_at) ? 1 : 0);
  while (diff < 0 && list.length) {
    const last = list.pop();
    const length = end(last) - start(last);
    if (length > -diff) {
      steps.resize.push({ entry: last, end: moved(last) });
      return steps;
    }
    steps.void.push(last);
    diff += length;
  }
  if (diff <= 0) return steps;

  const last = list.at(-1);
  if (last) {
    const next = Math.min(...entries.filter((e) => e !== last && start(e) >= end(last)).map(start));
    const limit = Math.min(next, floor(now), end(last) > day.to ? Infinity : day.to);
    if (moved(last) <= limit) {
      steps.resize.push({ entry: last, end: moved(last) });
      return steps;
    }
  }
  const parts = place(gaps(entries, day.from, Math.min(day.to, floor(now))), day.morning, diff);
  if (!parts) return null;
  steps.create = parts;
  return steps;
}
