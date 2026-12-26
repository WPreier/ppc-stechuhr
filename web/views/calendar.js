// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Calendar: time entries as blocks on the hours of the day. Drawing adds time, dragging moves it and changes its ends. */

import { DAY, draw, exact, gap, minuteOf, move, pointAt, resize, spans } from "../calendar.js";
import { addDays, clockTime, dayKey, dayStart, duration, fromInput, presence, weekStart } from "../time.js";
import { total } from "../timesheet.js";
import { dialog, h, iconButton, select, toast } from "../ui.js";
import { lockNote, lockedMonths, monthName } from "./approval.js";
import { entryDialog, voidDialog } from "./entry-dialogs.js";
import { Catalog } from "./entry-fields.js";

const VIEW_KEY = "ppc-time.calendar";
const VIEWS = ["day", "work_week", "week"];
/** A finger that stays this long drags; before that it scrolls. */
const HOLD = 400;
const pc = (minutes) => `${(minutes / DAY) * 100}%`;

export async function calendarView(app, signal) {
  const { t, api, zone } = app;
  const today = () => dayKey(api.now(), zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });

  const catalog = await Catalog.load(app);
  const { settings } = catalog;
  const members = app.can("viewTeam") ? (await api.get(app.path("/members"))).members : [];

  let person = app.me.id;
  let view = storedView();
  let day = today(); // the day shown or any day of the week shown
  let latest = 0; // only the last request is drawn
  let data = null; // what the server said about the week and the days around it
  let taskNames = new Map();
  let parts = []; // the entries cut at midnight
  let drag = null;
  let suppressClick = false; // the click that ends a drag
  let scrolled = false;

  const range = h("strong", { "aria-live": "polite" });
  const back = iconButton("left", "", () => step(-1));
  const forward = iconButton("right", "", () => step(1));
  const current = h("button.quiet", { type: "button", onclick: () => show(today()) });
  const sum = h("strong");
  const add = h("button", { type: "button", onclick: () => edit(null) }, t("ui.entries.add"));
  const locks = h("div", { hidden: true });
  const scroller = h("div.cal-scroll", { role: "region", tabindex: "0", "aria-label": t("ui.calendar.title") });

  const own = () => person === app.me.id;
  const editable = () => own() || app.can("correctTeam");
  const closed = (key) => data.locked.has(key.slice(0, 7));
  /** Entries past midnight at the end of a month belong to both months. */
  const changeable = (e) => editable() && ![e.start_at, e.end_at ? Date.parse(e.end_at) - 1 : api.now()].some((at) => closed(dayKey(at, zone)));
  /** The server accepts nothing in the future: minutes of a day that are over. */
  const limit = (key) => (key < today() ? DAY : key > today() ? 0 : Math.floor(minuteOf(api.now(), zone)));
  const taken = (key, except) => parts.filter((p) => p.day === key && p.item.id !== except?.id);

  // ---------------------------------------------------------------- Loading

  async function load() {
    const request = ++latest;
    const user = person;
    const mine = own();
    const week = weekStart(day);
    const [before, after] = [addDays(week, -1), addDays(week, 7)];
    const iso = (key) => new Date(dayStart(key, zone)).toISOString();
    const user_id = mine ? undefined : user;
    const years = [...new Set([week, addDays(week, 6)].map((d) => d.slice(0, 4)))];
    const [{ entries }, { running }, clock, { events }, { absences }, locked, ...holidays] = await Promise.all([
      // Also the day before, for what goes past midnight, and the one after it, which is in the way of moving.
      api.get(app.path("/time-entries"), { from: iso(before), to: iso(addDays(after, 1)), user_id }),
      mine ? api.get(app.path("/timer")) : {},
      mine ? api.get(app.path("/clock")) : {},
      api.get(app.path("/clock/events"), { from: iso(week), to: iso(after), user_id }),
      api.get(app.path("/absences"), { from: week, to: addDays(week, 6), user_id: user }),
      lockedMonths(app, before, after, user),
      ...years.map((year) => api.get(app.path("/holidays"), { year })),
    ]);
    // A timer that has been running for days blocks the time after its start.
    if (running && !entries.some((e) => e.id === running.id)) entries.unshift(running);
    const projects = new Set(entries.filter((e) => e.task_id).map((e) => e.project_id));
    const tasks = await Promise.all([...projects].map((p) => catalog.tasks(p)));
    if (signal.aborted || request !== latest) return;
    cancel(); // what is being dragged may no longer be there
    taskNames = new Map(tasks.flat().map((x) => [x.id, x.name]));
    data = {
      week,
      entries,
      clock,
      events,
      locked,
      absences: absences.filter((a) => ["approved", "requested"].includes(a.status)),
      holidays: holidays.flatMap((x) => x.holidays),
    };
    render();
  }

  function show(key) {
    day = key;
    load().catch(fail);
  }

  const step = (by) => show(addDays(day, view === "day" ? by : by * 7));

  // ---------------------------------------------------------------- Drawing

  function shownDays() {
    if (view === "day") return [day];
    const week = Array.from({ length: 7 }, (_, i) => addDays(data.week, i));
    if (view === "week") return week;
    // Nothing that was recorded may disappear, so days off with an entry stay.
    const work = week.filter((d, i) => settings.work_week[i] > 0 || d === today() || parts.some((p) => p.day === d));
    return work.length ? work : week;
  }

  function render() {
    const now = api.now();
    parts = spans(data.entries, zone, now);
    const days = shownDays();
    const utc = (key) => new Date(`${key}T00:00:00Z`);
    const starting = (key) => data.entries.filter((e) => dayKey(e.start_at, zone) === key);

    const single = view === "day";
    for (const [button, key] of [[back, single ? "ui.calendar.previous_day" : "ui.week.previous"], [forward, single ? "ui.calendar.next_day" : "ui.week.next"]]) {
      button.title = t(key);
      button.setAttribute("aria-label", t(key));
    }
    current.textContent = t(single ? "ui.clock.today" : "ui.week.current");
    current.hidden = single ? day === today() : data.week === weekStart(today());
    range.textContent = single
      ? app.day(day, { weekday: "short", day: "numeric", month: "long", year: "numeric" })
      : new Intl.DateTimeFormat(app.i18n.locale, { dateStyle: "medium", timeZone: "UTC" }).formatRange(utc(days[0]), utc(days.at(-1)));
    sum.textContent = duration(total(days.flatMap(starting), now));
    add.hidden = !editable();
    const months = new Set(days.map((d) => d.slice(0, 7)).filter((m) => data.locked.has(m)));
    locks.hidden = !months.size;
    locks.replaceChildren(months.size ? lockNote(app, months) : "");

    const weekFrom = dayStart(data.week, zone);
    // As on the time tracking page: without stamps in this week the own state counts if it started earlier.
    const before = data.clock.since && Date.parse(data.clock.since) < weekFrom ? data.clock.state : "out";
    const until = Math.min(now, dayStart(addDays(data.week, 7), zone));
    const stamps = until > weekFrom ? presence(data.events, weekFrom, until, before) : [];
    const presences = spans(
      stamps.map((s) => ({ state: s.state, start_at: new Date(s.from).toISOString(), end_at: new Date(s.to).toISOString() })),
      zone,
      now,
    );

    const grid = h(
      "div.cal-grid",
      {},
      h("div.cal-corner"),
      days.map((key) => head(key, starting(key), now)),
      h(
        "div.cal-hours",
        { "aria-hidden": "true" },
        Array.from({ length: 23 }, (_, i) => at(h("span", {}, app.time(fromInput(`${days[0]}T${clockTime((i + 1) * 60)}`, zone))), (i + 1) * 60)),
      ),
      days.map((key) => column(key, presences.filter((p) => p.day === key))),
    );
    grid.style.setProperty("--days", days.length);

    const focused = scroller.contains(document.activeElement) && document.activeElement.dataset.id;
    const { scrollTop, scrollLeft } = scroller;
    scroller.replaceChildren(grid);
    if (focused) scroller.querySelector(`[data-id="${focused}"]`)?.focus({ preventScroll: true });
    scroller.scrollTop = scrollTop;
    scroller.scrollLeft = scrollLeft;
    if (!scrolled) {
      // After the page has been put together; before that nothing has a height.
      scrolled = true;
      const first = Math.min(settings.day_start, ...parts.filter((p) => days.includes(p.day)).map((p) => p.from));
      requestAnimationFrame(() => (scroller.scrollTop = Math.max(0, (first - 30) / DAY) * (grid.querySelector(".cal-hours")?.offsetHeight ?? 0)));
    }
  }

  /** Puts an element at a time of day. */
  function at(el, from, to) {
    el.style.insetBlockStart = pc(from);
    if (to !== undefined) el.style.blockSize = pc(to - from);
    return el;
  }

  const restDay = (key) => settings.rest_days.includes(((new Date(`${key}T00:00:00Z`).getUTCDay() + 6) % 7) + 1);
  const dayClass = (key) => (key === today() ? ".today" : "");

  function head(key, entries, now) {
    const chips = [
      ...data.holidays.filter((x) => x.day === key).map((x) => (x.code ? t(`ui.holiday.day.${x.code}`) : x.name)),
      ...data.absences
        .filter((a) => a.from <= key && a.to >= key)
        .map((a) =>
          [
            t(a.kind ? `ui.absence.kind.${a.kind}` : "ui.absence.away"),
            a.half_day && t("ui.absence.half"),
            a.status === "requested" && t("ui.absence.status.requested"),
          ]
            .filter(Boolean)
            .join(" · "),
        ),
    ];
    const tracked = total(entries, now);
    return h(
      `div.cal-head${dayClass(key)}`,
      {},
      h("strong", {}, app.day(key, { weekday: "short", day: "numeric", month: "numeric" })),
      h("span", {}, tracked ? duration(tracked) : "–"),
      chips.map((text) => h("span.cal-chip", { title: text }, text)),
    );
  }

  function column(key, presences) {
    const open = editable() && !closed(key) && limit(key) > 0;
    const over = limit(key);
    return h(
      `div.cal-day${restDay(key) ? ".rest" : ""}${open ? ".open" : ""}`,
      { role: "group", "aria-label": app.day(key, { weekday: "long", day: "numeric", month: "long" }), "data-day": key },
      over < DAY && at(h("span.cal-future"), over, DAY),
      presences.map((p) => at(h(`span.cal-${p.item.state}`), p.from, p.to)),
      parts.filter((p) => p.day === key).map(block),
      key === today() && at(h("span.cal-now"), minuteOf(api.now(), zone)),
    );
  }

  const times = (e) => `${app.time(e.start_at)} – ${e.end_at ? app.time(e.end_at) : "…"}`;
  const work = (e) => [catalog.projects.get(e.project_id)?.name, taskNames.get(e.task_id)].filter(Boolean).join(" · ");
  const title = (e) => e.description || t("ui.entries.no_description");

  function block(part) {
    const e = part.item;
    const free = changeable(e);
    const text = [times(e), title(e), work(e)].filter(Boolean).join(", ");
    const size = part.to - part.from < 25 ? ".short" : part.to - part.from < 60 ? ".medium" : "";
    const el = h(
      `button.cal-entry${size}${free && part.whole ? ".movable" : ""}${e.end_at ? "" : ".running"}`,
      { type: "button", "data-id": e.id, title: text, "aria-label": text, onclick: () => suppressClick || open(e) },
      h("span.cal-title", {}, title(e)),
      h("span", {}, times(e)),
      work(e) && h("span", {}, work(e)),
      free && part.whole && [h("i.cal-grip"), e.end_at && h("i.cal-grip.end")],
    );
    const color = catalog.projects.get(e.project_id)?.color;
    if (color) el.style.setProperty("--project", color);
    return at(el, part.from, part.to);
  }

  // ---------------------------------------------------------------- Dialogs

  function open(entry) {
    if (changeable(entry)) return edit(entry);
    const tags = entry.tag_ids.map((id) => catalog.tags.get(id)?.name).filter(Boolean).join(", ");
    return dialog(title(entry), (close) =>
      h(
        "div.stack",
        {},
        h("p", {}, app.date(entry.start_at), " · ", times(entry), " · ", h("strong", {}, duration(total([entry], api.now())))),
        work(entry) && h("p", {}, work(entry)),
        tags && h("p", {}, tags),
        entry.billable && h("p", {}, t("ui.entries.billable")),
        h("div.form-buttons", {}, h("button", { type: "button", onclick: close }, t("ui.common.close"))),
      ),
    );
  }

  function edit(entry, wanted) {
    entryDialog(app, catalog, {
      entry,
      entries: data.entries,
      other: !own() && { id: person, name: members.find((m) => m.user_id === person)?.name },
      times: wanted,
      remove: entry && (() => voidDialog(app, entry, load)),
      done: load,
    });
  }

  /** Saves dragged times. Where a reason or a mandatory field is needed, the dialog asks for it. */
  async function save(entry, changes) {
    const wanted = [changes.start_at ?? entry.start_at, changes.end_at ?? entry.end_at];
    if (!own()) return edit(entry, wanted);
    try {
      const saved = await api.patch(app.path(`/time-entries/${entry.id}`), changes);
      const old = Object.fromEntries(Object.keys(changes).map((k) => [k, entry[k]]));
      const undo = () => api.patch(app.path(`/time-entries/${entry.id}`), old).then(() => toast(t("ui.common.saved")));
      toast(`${t("ui.common.saved")}: ${app.day(dayKey(saved.start_at, zone), { weekday: "short", day: "numeric", month: "numeric" })}, ${times(saved)}`, {
        action: { label: t("ui.calendar.undo"), run: () => undo().catch(fail).then(() => signal.aborted || load()).catch(fail) },
        seconds: 10,
      });
    } catch (e) {
      if (e.code === "missing_field") {
        toast(e.message, { error: true });
        return edit(entry, wanted);
      }
      fail(e);
    }
    return load(); // also after an error: possibly changed on another device
  }

  // ---------------------------------------------------------------- Dragging

  /** Day and minute under the pointer. */
  function locate(x, y) {
    const columns = [...scroller.querySelectorAll(".cal-day")];
    const boxes = columns.map((el) => el.getBoundingClientRect());
    const hit = boxes.findIndex((b) => x >= b.left && x < b.right);
    const i = hit >= 0 ? hit : x < boxes[0].left ? 0 : boxes.length - 1;
    const minute = ((y - boxes[i].top) / boxes[i].height) * DAY;
    return { column: columns[i], day: columns[i].dataset.day, minute: Math.min(Math.max(minute, 0), DAY) };
  }

  function press(event) {
    if (event.button !== 0 || !event.isPrimary || drag) return;
    const target = event.target.closest(".cal-entry, .cal-day");
    if (!target) return;
    const touch = event.pointerType === "touch";
    const { day: key, minute } = locate(event.clientX, event.clientY);
    const next = { touch, active: false, x: event.clientX, y: event.clientY, startX: event.clientX, startY: event.clientY, day: key };
    if (target.matches(".cal-entry")) {
      if (!target.matches(".movable")) return;
      const span = parts.find((p) => p.item.id === target.dataset.id && p.day === key);
      const entry = span?.item;
      if (!entry) return;
      const box = target.getBoundingClientRect();
      const edge = Math.min(touch ? 16 : 8, box.height / 4);
      const mode = event.clientY < box.top + edge ? "from" : event.clientY > box.bottom - edge && entry.end_at ? "to" : "move";
      if (mode === "move" && !entry.end_at) return; // a running timer has no length yet
      Object.assign(next, { mode, entry, span, block: target, offset: minute - (mode === "to" ? span.to : span.from) });
    } else {
      if (!target.matches(".open") || !gap(taken(key), minute, limit(key))) return;
      Object.assign(next, { mode: "draw", anchor: minute });
    }
    drag = next;
    const stop = new AbortController();
    drag.stop = stop;
    const options = { signal: AbortSignal.any([stop.signal, signal]) };
    addEventListener("pointermove", follow, options);
    addEventListener("pointerup", release, options);
    addEventListener("pointercancel", cancel, options);
    addEventListener("keydown", (e) => e.key === "Escape" && (e.preventDefault(), giveUp()), options);
    if (touch) {
      drag.timer = setTimeout(() => {
        navigator.vibrate?.(20);
        activate();
      }, HOLD);
    }
  }

  function activate() {
    drag.active = true;
    drag.ghost = h("div.cal-ghost", { "aria-hidden": "true" });
    drag.block?.classList.add("dragged");
    scroller.classList.add("dragging");
    update();
    const creep = () => {
      if (!drag?.active) return;
      // Near the upper or lower edge the hours scroll along.
      const box = scroller.getBoundingClientRect();
      const by = drag.y < box.top + 70 ? -8 : drag.y > box.bottom - 40 ? 8 : 0;
      if (by && drag.moved) {
        scroller.scrollTop += by;
        update();
      }
      requestAnimationFrame(creep);
    };
    requestAnimationFrame(creep);
  }

  function follow(event) {
    if (!event.isPrimary) return;
    drag.x = event.clientX;
    drag.y = event.clientY;
    const far = Math.hypot(drag.x - drag.startX, drag.y - drag.startY);
    if (drag.active) {
      drag.moved ||= far > 4;
      update();
    } else if (drag.touch ? far > 10 : far > 4) {
      if (drag.touch) return cancel(); // scrolls
      drag.moved = true;
      activate();
    }
  }

  /** Shows where the entry would be. */
  function update() {
    const { mode, entry, span, ghost } = drag;
    const step = settings.calendar_step;
    const under = locate(drag.x, drag.y);
    let place;
    if (mode === "draw") {
      const column = scroller.querySelector(`.cal-day[data-day="${drag.day}"]`);
      place = { day: drag.day, column, ...draw(taken(drag.day), drag.anchor, drag.moved ? under.minute : undefined, step, limit(drag.day)) };
    } else if (mode === "move") {
      const { day: key, column } = under;
      const raw = under.minute - drag.offset;
      const length = (Date.parse(entry.end_at) - Date.parse(entry.start_at)) / 60_000;
      // Only to another day, or not really moved: the time of day stays as it is.
      const same = Math.abs(raw - span.from) < step / 2;
      const others = taken(key, entry);
      place = { day: key, column, ...move(others, same ? span.from : raw, length, same ? 1 / 60_000 : step, limit(key)) };
      place.future = place.to > limit(key);
      place.closed = closed(key);
      place.clash ||= place.closed;
    } else {
      const column = scroller.querySelector(`.cal-day[data-day="${span.day}"]`);
      place = { day: span.day, column, ...resize(taken(span.day, entry), span, mode, under.minute - drag.offset, step, limit(span.day)) };
    }
    drag.place = place;
    at(ghost, place.from, place.to);
    ghost.classList.toggle("clash", Boolean(place.clash));
    const clockOf = (minute) => app.time(pointAt(place.day, minute, zone));
    ghost.textContent = `${clockOf(place.from)} – ${entry && !entry.end_at ? "…" : clockOf(place.to)}`;
    if (ghost.parentNode !== place.column) place.column.append(ghost);
  }

  function release() {
    const { active, moved, mode, entry, span, place } = drag;
    if (!active || !moved) return cancel(); // a click or a tap
    suppressClick = true;
    setTimeout(() => (suppressClick = false));
    const others = data.entries.filter((e) => e.id !== entry?.id);
    const start = exact(pointAt(place.day, place.from, zone), others, "end_at");
    const end = exact(pointAt(place.day, place.to, zone), others, "start_at");
    if (mode === "draw") {
      cancel();
      if (place.to - place.from >= 1) edit(null, [start, end]);
      return undefined;
    }
    if (place.clash) {
      cancel();
      const why = place.closed
        ? t("error.period_locked", { month: monthName(app, place.day.slice(0, 7)) })
        : t(place.future ? "error.time_in_future" : "error.entry_overlap");
      return toast(why, { error: true });
    }
    const still = (a, b) => Math.abs(a - b) < 1 / 120; // the ghost is back where it began
    if (place.day === span.day && still(place.from, span.from) && still(place.to, span.to)) return cancel();
    const changes = mode === "from" ? { start_at: start } : mode === "to" ? { end_at: end } : { start_at: start, end_at: end };
    // The ghost stays until the answer is there; nothing else can be dragged meanwhile.
    drag.stop.abort();
    drag.active = false;
    return save(entry, changes).catch(fail).finally(cancel);
  }

  function cancel() {
    if (!drag) return;
    clearTimeout(drag.timer);
    drag.stop.abort();
    drag.ghost?.remove();
    drag.block?.classList.remove("dragged");
    scroller.classList.remove("dragging");
    drag = null;
  }

  /** Escape: letting go of the button afterwards is not a click. */
  function giveUp() {
    suppressClick = drag.active;
    addEventListener("pointerup", () => setTimeout(() => (suppressClick = false)), { once: true, signal });
    cancel();
  }

  /** Click into free time: an hour, or less if there is not that much room. */
  function clickAt(event) {
    if (suppressClick || !event.target.closest(".cal-day.open") || event.target.closest(".cal-entry")) return;
    const { day: key, minute } = locate(event.clientX, event.clientY);
    const place = draw(taken(key), minute, undefined, settings.calendar_step, limit(key));
    if (!place || place.to - place.from < 1) return;
    edit(null, [exact(pointAt(key, place.from, zone), data.entries, "end_at"), exact(pointAt(key, place.to, zone), data.entries, "start_at")]);
  }

  scroller.addEventListener("pointerdown", press);
  scroller.addEventListener("click", clickAt);
  // Once a finger drags, it must not scroll any more; that can only be said here.
  scroller.addEventListener("touchmove", (e) => drag?.active && e.cancelable && e.preventDefault(), { passive: false });
  scroller.addEventListener("contextmenu", (e) => drag?.touch && e.preventDefault());

  // ---------------------------------------------------------------- Flow

  const idle = () => !document.hidden && !drag && !document.querySelector("dialog");
  await load();
  const timer = setInterval(() => idle() && render(), 30_000); // the time now and running timers
  signal.addEventListener("abort", () => clearInterval(timer));
  // Back in the tab: something may have been changed on another device.
  document.addEventListener("visibilitychange", () => idle() && load().catch(fail), { signal });

  return h(
    "div.stack",
    {},
    h("h1.visually-hidden", {}, t("ui.calendar.title")),
    h(
      "section",
      { "aria-label": t("ui.calendar.title") },
      h(
        "div.head",
        {},
        h("div.week", {}, back, range, forward, current),
        members.length > 1 &&
          select(members.map((m) => [m.user_id, m.name]), person, {
            "aria-label": t("ui.entries.person"),
            onchange: (e) => {
              person = e.target.value;
              load().catch(fail);
            },
          }),
        select([["day", t("ui.reports.day")], ["work_week", t("ui.calendar.work_week")], ["week", t("ui.reports.week")]], view, {
          "aria-label": t("ui.reports.view"),
          onchange: (e) => {
            view = e.target.value;
            storeView(view);
            load().catch(fail);
          },
        }),
        add,
      ),
      locks,
      h("div.card.calendar", {}, scroller),
      h("p.cal-sum", {}, `${t("ui.entries.total")} `, sum),
      h("p.hint", {}, t("ui.calendar.hint")),
    ),
  );
}

/** The last choice on this device; on a phone a week is too narrow to begin with. */
function storedView() {
  let stored = null;
  try {
    stored = localStorage.getItem(VIEW_KEY);
  } catch {
    // without storage the width decides
  }
  return VIEWS.includes(stored) ? stored : matchMedia("(max-width: 50rem)").matches ? "day" : "week";
}

function storeView(view) {
  try {
    localStorage.setItem(VIEW_KEY, view);
  } catch {
    // only valid until the page is left
  }
}
