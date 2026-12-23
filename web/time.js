// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Zeitrechnung in der Zeitzone der Person, ohne DOM. Tage sind Schlüssel `JJJJ-MM-TT`. */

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

/** Abstand der Zone zu UTC in Millisekunden. */
function offset(at, tz) {
  const p = parts(at, tz);
  return Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second) - Math.floor(at / 1000) * 1000;
}

/** Zeitpunkt → Wert für `<input type="datetime-local">` (Minuten, abgeschnitten). */
export function toInput(value, tz) {
  const p = parts(ms(value), tz);
  return `${p.year}-${p.month}-${p.day}T${p.hour}:${p.minute}`;
}

/**
 * Wert aus `datetime-local` → RFC 3339 in UTC. Bei der doppelten Stunde im Herbst gilt die
 * erste, in der fehlenden Stunde im Frühjahr wird um die Lücke nach vorn gerückt.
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

/** Montag der Woche. */
export function weekStart(key) {
  return addDays(key, -((new Date(`${key}T00:00:00Z`).getUTCDay() + 6) % 7));
}

/** Beginn eines Tages als Zeitpunkt in Millisekunden. */
export const dayStart = (key, tz) => Date.parse(fromInput(`${key}T00:00`, tz));

/** Dauer als `h:mm`, mit `seconds` als `h:mm:ss`. */
export function duration(value, seconds = false) {
  const total = Math.max(0, Math.floor(value / 1000));
  const two = (n) => String(n).padStart(2, "0");
  const text = `${Math.floor(total / 3600)}:${two(Math.floor(total / 60) % 60)}`;
  return seconds ? `${text}:${two(total % 60)}` : text;
}

const STATE_AFTER = { in: "in", break_end: "in", break_start: "break", out: "out" };
const STATE_BEFORE = { in: "out", break_end: "break", break_start: "in", out: "in" };

/**
 * Abschnitte `{state: "in"|"break", from, to}` aus Stempeln zwischen `from` und `to` (ms).
 * `initial` gilt nur, wenn es im Zeitraum keinen Stempel gibt; sonst folgt der Zustand am
 * Anfang aus dem ersten Stempel.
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

/** Summe der Abschnitte eines Zustands innerhalb von `from` bis `to`. */
export function sum(segments, state, from = -Infinity, to = Infinity) {
  return segments
    .filter((s) => s.state === state)
    .reduce((n, s) => n + Math.max(0, Math.min(s.to, to) - Math.max(s.from, from)), 0);
}

/**
 * Eingaben sind minutengenau, gespeicherte Zeiten nicht. Beginnt ein Eintrag in derselben Minute,
 * in der ein anderer endet, schließt er genau dort an, statt sich um Sekunden zu überschneiden.
 */
export function snapStart(start, entries, ignore) {
  const at = ms(start);
  const end = entries
    .filter((e) => e.id !== ignore && e.end_at && !e.voided_at)
    .map((e) => e.end_at)
    .find((e) => Math.floor(ms(e) / 60_000) * 60_000 === at);
  return end ?? start;
}
