// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Start page: clock, timer and the time entries of a week. */

import { addDays, dayKey, dayStart, duration, fromInput, presence, snapStart, sum, toInput, weekStart } from "../time.js";
import { busy, check, field, formDialog, h, iconButton, select, toast } from "../ui.js";
import { dot } from "./catalog.js";
import { Catalog, entryFields } from "./entry-fields.js";

const LOCATION_KEY = "ppc-time.location";

export async function timeView(app, signal) {
  const { t, api } = app;
  const zone = app.zone;
  const today = () => dayKey(api.now(), zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });

  const catalog = await Catalog.load(app);
  const members = app.can("viewTeam") ? (await api.get(app.path("/members"))).members : [];

  let clock; // state of the clock
  let running = null; // running timer
  let todayEvents = [];
  let todayEntries = [];
  let week = weekStart(today());
  let person = app.me.id;
  let includeVoided = false;
  let ticks = []; // displays that are updated every second
  let shownDay = today();

  const clockCard = h("section.card.clock", { "aria-label": t("ui.clock.title") });
  const timerCard = h("section.card.timer", { "aria-label": t("ui.timer.title") });
  const weekBox = h("section", { "aria-label": t("ui.entries.title") });

  // ---------------------------------------------------------------- Clock

  async function loadToday() {
    const from = new Date(dayStart(today(), zone)).toISOString();
    const [state, timer, events, entries] = await Promise.all([
      api.get(app.path("/clock")),
      api.get(app.path("/timer")),
      api.get(app.path("/clock/events"), { from }),
      api.get(app.path("/time-entries"), { from }),
    ]);
    if (signal.aborted) return;
    shownDay = today();
    clock = state;
    running = timer.running;
    todayEvents = events.events;
    todayEntries = entries.entries;
    drawClock();
    drawTimer();
  }

  function drawClock() {
    const { state } = clock;
    const start = dayStart(shownDay, zone);
    const end = dayStart(addDays(shownDay, 1), zone);
    const now = h("time.clock-now");
    const worked = h("strong");
    const paused = h("strong");
    const strip = h("div.strip", { "aria-hidden": "true" });

    const place = (el, from, to) => {
      const at = (x) => ((Math.min(Math.max(x, start), end) - start) / (end - start)) * 100;
      el.style.insetInlineStart = `${at(from)}%`;
      if (to !== undefined) el.style.inlineSize = `${at(to) - at(from)}%`;
      return el;
    };
    const drawStrip = (at) => {
      const segments = presence(todayEvents, start, Math.min(at, end), state);
      worked.textContent = duration(sum(segments, "in"));
      paused.textContent = duration(sum(segments, "break"));
      const blocks = todayEntries.map((e) => {
        const el = place(h("span.strip-entry"), Date.parse(e.start_at), e.end_at ? Date.parse(e.end_at) : at);
        const color = catalog.projects.get(e.project_id)?.color;
        if (color) el.style.backgroundColor = color;
        return el;
      });
      strip.replaceChildren(
        ...[0, 6, 12, 18].map((hour) => {
          const time = Date.parse(fromInput(`${shownDay}T${String(hour).padStart(2, "0")}:00`, zone));
          return place(h("span.strip-hour", {}, app.time(time)), time);
        }),
        ...segments.map((s) => place(h(`span.strip-${s.state}`), s.from, s.to)),
        ...blocks,
        place(h("span.strip-now"), at),
      );
    };

    const location = check(t("ui.clock.location"), wantsLocation(), (e) => rememberLocation(e.target.checked));
    const stamp = (kind, primary) =>
      h(
        primary ? "button.primary.big" : "button.big",
        {
          type: "button",
          "data-kind": kind,
          onclick: (e) =>
            busy(e.currentTarget, async () => {
              const place = clock.location_stamping && location.input.checked && (kind === "in" || kind === "out");
              await api.post(app.path("/clock"), {
                kind,
                client_time: new Date().toISOString(),
                ...(place && (await position())),
              });
              await Promise.all([loadToday(), loadWeek()]);
              clockCard.querySelector("button")?.focus();
            }).catch(async (x) => {
              fail(x);
              // Clocked elsewhere, for example on the phone: show the real state.
              if (x.code === "invalid_transition") await loadToday().catch(fail);
            }),
        },
        t(`ui.clock.${kind}`),
      );
    const buttons = {
      out: [stamp("in", true)],
      in: [stamp("out", true), stamp("break_start")],
      break: [stamp("break_end", true), stamp("out")],
    }[state];

    let minute = null;
    ticks = ticks.filter((x) => x.owner !== "clock");
    ticks.push({
      owner: "clock",
      run: (at) => {
        const current = Math.floor(at / 60_000);
        if (current === minute) return;
        minute = current;
        now.textContent = app.time(at);
        drawStrip(at);
      },
    });

    // Stamps from long ago with the date, otherwise "since 08:00" looks like today.
    const since = clock.since && (dayKey(clock.since, zone) === shownDay ? app.time(clock.since) : app.date(clock.since, { dateStyle: "short", timeStyle: "short" }));
    clockCard.replaceChildren(
      h(
        "div.clock-head",
        {},
        now,
        h(
          `div.state.state-${state}`,
          { role: "status" },
          h("strong", {}, t(`ui.clock.state.${state}`)),
          since && state !== "out" && h("span", {}, t("ui.clock.since", { time: since })),
        ),
        h("div.clock-buttons", {}, buttons),
      ),
      clock.location_stamping ? location.el : "",
      strip,
      h(
        "p.clock-sums",
        {},
        h("span", {}, `${t("ui.clock.today")}:`),
        h("span", {}, `${t("ui.clock.worked")} `, worked),
        h("span", {}, `${t("ui.clock.pause")} `, paused),
      ),
    );
    tick();
  }

  /** Location only if the person wants it; without permission or reception the stamp has no location. */
  function position() {
    return new Promise((resolve) => {
      const without = () => {
        toast(t("ui.clock.no_location"));
        resolve({});
      };
      if (!navigator.geolocation) return without();
      navigator.geolocation.getCurrentPosition(
        ({ coords }) =>
          resolve({
            location: {
              lat: coords.latitude,
              lon: coords.longitude,
              accuracy_m: Math.min(coords.accuracy, 100_000),
            },
          }),
        without,
        { timeout: 8000, maximumAge: 60_000, enableHighAccuracy: true },
      );
    });
  }

  // ---------------------------------------------------------------- Timer

  const timerFields = entryFields(app, catalog, {
    follow: true,
    // While the timer is running, every change takes effect on it immediately.
    changed: async (name) => {
      if (!running) return;
      const values = timerFields.read();
      const patch = { [name]: values[name] };
      if (name === "project_id") patch.billable = values.billable;
      try {
        const updated = await api.patch(app.path(`/time-entries/${running.id}`), patch);
        // If it was stopped in the meantime, the newer state applies.
        if (running?.id === updated.id && !updated.end_at) running = updated;
        await Promise.all([loadWeek(), refreshStrip()]);
      } catch (e) {
        fail(e);
        await loadToday().catch(fail);
      }
    },
  });
  const timerElapsed = h("output.timer-elapsed", { "aria-live": "off" });
  const timerButton = h("button.big", {
    type: "button",
    onclick: () =>
      busy(timerButton, async () => {
        if (running) await api.post(app.path("/timer/stop"));
        else await api.post(app.path("/timer/start"), timerFields.read());
        await Promise.all([loadToday(), loadWeek()]);
      }).catch(async (e) => {
        fail(e);
        if (["timer_running", "no_timer"].includes(e.code)) await loadToday().catch(fail);
      }),
  });
  timerFields.description.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !running) timerButton.click();
  });
  timerCard.append(h("div.timer-fields", {}, timerFields.elements), h("div.timer-run", {}, timerElapsed, timerButton));
  let timerShown; // id of the timer shown; input before the start is kept when reloading

  function drawTimer() {
    const id = running?.id ?? null;
    if (id !== timerShown) timerFields.set(running ?? {});
    timerShown = id;
    timerButton.textContent = t(running ? "ui.timer.stop" : "ui.timer.start");
    timerButton.classList.toggle("stop", Boolean(running));
    timerButton.classList.toggle("primary", !running);
    timerCard.classList.toggle("running", Boolean(running));
    ticks = ticks.filter((x) => x.owner !== "timer");
    ticks.push({
      owner: "timer",
      run: (at) => (timerElapsed.textContent = duration(running ? at - Date.parse(running.start_at) : 0, true)),
    });
    tick();
  }

  async function refreshStrip() {
    const from = new Date(dayStart(today(), zone)).toISOString();
    todayEntries = (await api.get(app.path("/time-entries"), { from })).entries;
    if (!signal.aborted) drawClock();
  }

  async function resume(entry) {
    if (running) await api.post(app.path("/timer/stop"));
    const project = catalog.projects.get(entry.project_id);
    const usable = project && !project.archived;
    const tasks = usable ? await catalog.tasks(project.id) : [];
    const task = tasks.find((x) => x.id === entry.task_id && !x.archived);
    try {
      await api.post(app.path("/timer/start"), {
        description: entry.description,
        project_id: usable ? project.id : null,
        task_id: task?.id ?? null,
        billable: entry.billable,
        tag_ids: entry.tag_ids.filter((id) => catalog.tags.get(id) && !catalog.tags.get(id).archived),
      });
    } finally {
      await Promise.all([loadToday(), loadWeek()]); // the old timer is stopped in any case
    }
  }

  // ---------------------------------------------------------------- Week

  async function loadWeek() {
    const shown = `${week}/${person}/${includeVoided}`;
    const query = {
      from: new Date(dayStart(week, zone)).toISOString(),
      to: new Date(dayStart(addDays(week, 7), zone)).toISOString(),
      user_id: person === app.me.id ? undefined : person,
    };
    const [{ entries }, { events }] = await Promise.all([
      api.get(app.path("/time-entries"), { ...query, include_voided: includeVoided || undefined }),
      api.get(app.path("/clock/events"), query),
    ]);
    const projects = new Set(entries.filter((e) => e.task_id).map((e) => e.project_id));
    const lists = await Promise.all([...projects].map((p) => catalog.tasks(p)));
    if (signal.aborted || shown !== `${week}/${person}/${includeVoided}`) return;
    drawWeek(entries, events, new Map(lists.flat().map((x) => [x.id, x.name])));
  }

  function drawWeek(entries, events, tasks) {
    const own = person === app.me.id;
    const editable = own || app.can("correctTeam");
    const from = dayStart(week, zone);
    const to = dayStart(addDays(week, 7), zone);
    const at = api.now();
    // Without stamps in this week the person's own state only counts if it started earlier.
    const before = own && clock?.since && Date.parse(clock.since) < from ? clock.state : "out";
    const segments = at > from ? presence(events, from, Math.min(at, to), before) : [];
    const length = (e, now) => (e.voided_at ? 0 : (e.end_at ? Date.parse(e.end_at) : now) - Date.parse(e.start_at));
    const total = (list, now) => duration(list.reduce((n, e) => n + length(e, now), 0));

    ticks = ticks.filter((x) => x.owner !== "week");
    /** Duration that keeps running as long as one of the entries is open. */
    const live = (el, text, open) => {
      el.textContent = text(api.now());
      if (open) ticks.push({ owner: "week", run: (now) => (el.textContent = text(now)) });
      return el;
    };
    const open = (list) => list.some((e) => !e.end_at && !e.voided_at);

    const days = Array.from({ length: 7 }, (_, i) => addDays(week, 6 - i)).map((key) => {
      const list = entries.filter((e) => dayKey(e.start_at, zone) === key).reverse();
      const worked = sum(segments, "in", dayStart(key, zone), dayStart(addDays(key, 1), zone));
      if (!list.length && worked < 60_000) return "";
      return h(
        "section.card.day",
        {},
        h(
          "header",
          {},
          h("h3", {}, app.day(key, { weekday: "long", day: "numeric", month: "long" })),
          worked >= 60_000 && h("span", {}, `${t("ui.clock.worked")} `, h("strong", {}, duration(worked))),
          h("span", {}, `${t("ui.entries.total")} `, live(h("strong"), (now) => total(list, now), open(list))),
        ),
        list.length ? h("ul.rows", {}, list.map((e) => row(e))) : "",
      );
    });

    function row(e) {
      const project = catalog.projects.get(e.project_id);
      const label = e.description || t("ui.entries.no_description");
      const tags = e.tag_ids.map((id) => catalog.tags.get(id)?.name).filter(Boolean);
      return h(
        e.voided_at ? "li.row.voided" : "li.row",
        {},
        h(
          "div.row-main",
          {},
          h(e.description ? "span.row-title" : "span.row-title.none", {}, label),
          h(
            "span.row-meta",
            {},
            project && h("span.project", {}, dot(project.color), [project.name, tasks.get(e.task_id)].filter(Boolean).join(" · ")),
            tags.map((name) => h("span.tag", {}, name)),
            e.billable && h("span.tag", {}, t("ui.entries.billable")),
            e.voided_at && h("span", {}, `${t("ui.entries.voided")}: ${e.void_reason}`),
          ),
        ),
        h("span.row-times", {}, `${app.time(e.start_at)} – ${e.end_at ? app.time(e.end_at) : "…"}`),
        live(h("span.row-duration"), (now) => duration(length({ ...e, voided_at: null }, now)), !e.end_at && !e.voided_at),
        h(
          "div.row-actions",
          {},
          own &&
            e.end_at &&
            !e.voided_at &&
            iconButton("play", `${t("ui.entries.resume")}: ${label}`, (ev) => busy(ev.currentTarget, () => resume(e)).catch(fail)),
          editable && !e.voided_at && iconButton("edit", `${t("ui.common.edit")}: ${label}`, () => editEntry(e, entries)),
          editable && !e.voided_at && iconButton("void", `${t("ui.entries.void")}: ${label}`, () => voidEntry(e)),
        ),
      );
    }

    const move = (days) => {
      week = days === 0 ? weekStart(today()) : addDays(week, days);
      loadWeek().catch(fail);
    };
    const range = new Intl.DateTimeFormat(app.i18n.locale, { dateStyle: "medium", timeZone: "UTC" });
    const current = week === weekStart(today());
    weekBox.replaceChildren(
      h(
        "div.head",
        {},
        h("h2", {}, t("ui.entries.title")),
        members.length > 1 &&
          select(members.map((m) => [m.user_id, m.name]), person, {
            "aria-label": t("ui.entries.person"),
            onchange: (e) => {
              person = e.target.value;
              loadWeek().catch(fail);
            },
          }),
        own && h("button", { type: "button", onclick: () => editEntry(null, entries) }, t("ui.entries.add")),
      ),
      h(
        "div.week",
        {},
        iconButton("left", t("ui.week.previous"), () => move(-7)),
        h("strong", { "aria-live": "polite" }, range.formatRange(new Date(`${week}T00:00:00Z`), new Date(`${addDays(week, 6)}T00:00:00Z`))),
        iconButton("right", t("ui.week.next"), () => move(7)),
        !current && h("button.quiet", { type: "button", onclick: () => move(0) }, t("ui.week.current")),
        h(
          "span.week-total",
          {},
          `${app.i18n.plural("ui.entries.count", entries.filter((e) => !e.voided_at).length)} · ${t("ui.entries.total")} `,
          live(h("strong"), (now) => total(entries, now), open(entries)),
        ),
      ),
      ...days,
      days.every((d) => d === "") ? h("p.empty.card", {}, t("ui.entries.empty")) : "",
      check(t("ui.entries.show_voided"), includeVoided, (e) => {
        includeVoided = e.target.checked;
        loadWeek().catch(fail);
      }).el,
    );
  }

  /** Change an entry or, without `entry`, add the person's own time later. */
  function editEntry(entry, entries) {
    const foreign = person !== app.me.id;
    const fields = entryFields(app, catalog, { follow: !entry });
    if (entry) fields.set(entry);
    const input = (value, required) =>
      h("input", { type: "datetime-local", required, value, max: toInput(api.now() + 60_000, zone) });
    const now = api.now();
    const last = entries.findLast((e) => e.end_at && !e.voided_at && dayKey(e.end_at, zone) === today());
    const initial = entry
      ? [toInput(entry.start_at, zone), entry.end_at ? toInput(entry.end_at, zone) : ""]
      : [toInput(last?.end_at ?? now - 3_600_000, zone), toInput(now, zone)];
    const start = input(initial[0], true);
    const end = input(initial[1], !entry || Boolean(entry.end_at));
    const reason = reasonField();

    formDialog(
      t,
      { title: t(entry ? "ui.entries.edit" : "ui.entries.add") },
      async () => {
        const values = fields.read();
        const startAt = snapStart(fromInput(start.value, zone), entries, entry?.id);
        const endAt = end.value ? fromInput(end.value, zone) : null;
        if (!entry) {
          await api.post(app.path("/time-entries"), { ...values, start_at: startAt, end_at: endAt });
        } else {
          // Send only what changed: untouched times keep their seconds this way.
          const patch = Object.fromEntries(
            Object.entries(values).filter(([k, v]) => String(v ?? "") !== String(entry[k] ?? "")),
          );
          if (start.value !== initial[0]) patch.start_at = startAt;
          if (end.value !== initial[1] && endAt) patch.end_at = endAt;
          if (foreign) patch.reason = reason.input.value;
          if (Object.keys(patch).length > (foreign ? 1 : 0)) {
            await api.patch(app.path(`/time-entries/${entry.id}`), patch);
          }
        }
        timerShown = undefined; // the running timer may be the same entry
        await Promise.all([loadToday(), loadWeek()]);
      },
      ...fields.elements,
      h("div.pair", {}, field(t("ui.entries.start"), start), field(t("ui.entries.end"), end)),
      foreign && reason.el,
    );
  }

  function voidEntry(entry) {
    const reason = reasonField();
    formDialog(
      t,
      { title: t("ui.entries.void"), label: t("ui.entries.void"), danger: true },
      async () => {
        await api.post(app.path(`/time-entries/${entry.id}/void`), { reason: reason.input.value });
        await Promise.all([loadToday(), loadWeek()]);
      },
      h("p", {}, h("strong", {}, entry.description || t("ui.entries.no_description")), " · ", app.date(entry.start_at)),
      h("p", {}, t("ui.entries.void_hint")),
      reason.el,
    );
  }

  function reasonField() {
    const input = h("input", { type: "text", required: true, minlength: "3", maxlength: "500" });
    return { input, el: field(t("ui.entries.reason"), input) };
  }

  // ---------------------------------------------------------------- Flow

  function tick() {
    const at = api.now();
    for (const x of ticks) x.run(at);
  }

  async function refresh() {
    await loadToday();
    await loadWeek(); // needs the state of the clock
  }

  await refresh();
  const timer = setInterval(() => {
    tick();
    if (dayKey(api.now(), zone) !== shownDay && !document.hidden) {
      shownDay = today(); // midnight: new day, one attempt at most
      refresh().catch(fail);
    }
  }, 1000);
  signal.addEventListener("abort", () => clearInterval(timer));
  // Back in the tab: stamps and timer may have been changed on another device.
  document.addEventListener("visibilitychange", () => document.hidden || refresh().catch(fail), { signal });

  return h("div.stack", {}, h("h1.visually-hidden", {}, t("ui.nav.time")), clockCard, timerCard, weekBox);
}

function wantsLocation() {
  try {
    return localStorage.getItem(LOCATION_KEY) === "yes";
  } catch {
    return false;
  }
}

function rememberLocation(on) {
  try {
    localStorage.setItem(LOCATION_KEY, on ? "yes" : "no");
  } catch {
    // only valid until the page is reloaded
  }
}
