// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Weekly timesheet: hours per project and day in a table. Every cell is saved as soon as it is left. */

import { addDays, clockTime, dayKey, dayStart, duration, fromInput, weekStart } from "../time.js";
import { parseHours, plan, total } from "../timesheet.js";
import { dialog, field, formDialog, h, iconButton, toast } from "../ui.js";
import { lockNote, lockedMonths } from "./approval.js";
import { dot } from "./catalog.js";
import { entryDialog, reasonDialog, voidDialog } from "./entry-dialogs.js";
import { Catalog, entryFields } from "./entry-fields.js";

const rowKey = (x) => `${x.project_id ?? ""}/${x.task_id ?? ""}`;

export async function timesheetView(app, signal) {
  const { t, api, zone } = app;
  const today = () => dayKey(api.now(), zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });

  const catalog = await Catalog.load(app);
  /** New times start here unless something else is already entered. */
  const morning = clockTime(catalog.settings.day_start);
  const added = new Map(); // rows chosen by the person; they stay while the page is open
  let week = weekStart(today());
  let entries = []; // of the week and the day before and after it, without voided ones
  let locked = new Set(); // months that are submitted or approved
  let taskNames = new Map();
  let shownDay; // the day on which the table was drawn
  let refresh = () => {}; // shows the current entries in the existing table
  let queue = Promise.resolve(); // cells are saved one after the other so that new times do not collide

  const box = h("section", { "aria-label": t("ui.timesheet.title") });

  async function read() {
    const [{ entries: list }, { running }] = await Promise.all([
      api.get(app.path("/time-entries"), {
        from: new Date(dayStart(addDays(week, -1), zone)).toISOString(),
        to: new Date(dayStart(addDays(week, 8), zone)).toISOString(),
      }),
      api.get(app.path("/timer")),
    ]);
    // A timer that has been running for days blocks the time after its start.
    if (running && !list.some((e) => e.id === running.id)) list.unshift(running);
    return list;
  }

  async function load() {
    const shown = week;
    await queue;
    const [list, months] = await Promise.all([read(), lockedMonths(app, week, addDays(week, 6), app.me.id)]);
    const projects = new Set([...list, ...added.values()].filter((x) => x.task_id).map((x) => x.project_id));
    const tasks = await Promise.all([...projects].map((p) => catalog.tasks(p)));
    if (signal.aborted || shown !== week) return;
    entries = list;
    locked = months;
    taskNames = new Map(tasks.flat().map((x) => [x.id, x]));
    draw();
  }

  // ---------------------------------------------------------------- Table

  function draw() {
    shownDay = today();
    const days = Array.from({ length: 7 }, (_, i) => addDays(week, i));
    const inWeek = entries.filter((e) => days.includes(dayKey(e.start_at, zone)));
    const rows = new Map([...inWeek, ...added.values()].map((x) => [rowKey(x), { project_id: x.project_id, task_id: x.task_id }]));
    const projectName = (r) => catalog.projects.get(r.project_id)?.name ?? "";
    const taskName = (r) => taskNames.get(r.task_id)?.name ?? "";
    const sorted = [...rows.values()].sort(
      (a, b) =>
        projectName(a).localeCompare(projectName(b), app.i18n.locale) || taskName(a).localeCompare(taskName(b), app.i18n.locale),
    );
    const updates = [];
    const sumCell = (selector, pick, day) => {
      const el = h(selector, { "data-day": day });
      updates.push((now) => {
        const sum = total(pick(), now);
        el.textContent = sum ? duration(sum) : "–";
      });
      return el;
    };
    const ofDay = (day) => entries.filter((e) => dayKey(e.start_at, zone) === day);
    const short = (day) => app.day(day, { weekday: "short", day: "numeric" });
    const sumLabel = t("ui.reports.total");
    const dayClass = (day) => (day === shownDay ? ".today" : "");

    const table = h(
      "table",
      {},
      h(
        "thead",
        {},
        h(
          "tr",
          {},
          h("th", { scope: "col" }, t("ui.projects.project")),
          days.map((day) => h(`th${dayClass(day)}`, { scope: "col" }, short(day))),
          h("th", { scope: "col" }, sumLabel),
        ),
      ),
      h(
        "tbody",
        {},
        sorted.map((r) => {
          const project = catalog.projects.get(r.project_id);
          const task = taskNames.get(r.task_id);
          const name = [project?.name ?? t("ui.projects.none"), task?.name].filter(Boolean).join(" · ");
          const client = catalog.clients.get(project?.client_id)?.name;
          const mine = (day) => ofDay(day).filter((e) => rowKey(e) === rowKey(r));
          return h(
            "tr",
            { "data-row": rowKey(r) },
            h("th", { scope: "row" }, project && dot(project.color), name, client && h("span.hint", {}, ` ${client}`)),
            days.map((day) => {
              const cell = hoursCell(r, day, () => mine(day), {
                label: `${name}, ${app.day(day, { weekday: "long", day: "numeric", month: "long" })}`,
                archived: Boolean(project?.archived || task?.archived),
              });
              updates.push(cell.update);
              return h(`td${dayClass(day)}`, { "data-day": short(day) }, cell.elements);
            }),
            sumCell("td.sum", () => days.flatMap(mine), sumLabel),
          );
        }),
      ),
      h(
        "tfoot",
        {},
        h(
          "tr",
          {},
          h("th", { scope: "row" }, sumLabel),
          days.map((day) => sumCell(`td${dayClass(day)}`, () => ofDay(day), short(day))),
          sumCell("td.sum", () => days.flatMap(ofDay), sumLabel),
        ),
      ),
    );

    refresh = () => {
      const now = api.now();
      for (const update of updates) update(now);
    };
    refresh();

    const move = (step) => {
      week = step === 0 ? weekStart(today()) : addDays(week, step);
      load().catch(fail);
    };
    const range = new Intl.DateTimeFormat(app.i18n.locale, { dateStyle: "medium", timeZone: "UTC" });
    const utc = (day) => new Date(`${day}T00:00:00Z`);
    box.replaceChildren(
      h(
        "div.week",
        {},
        iconButton("left", t("ui.week.previous"), () => move(-7)),
        h("strong", { "aria-live": "polite" }, range.formatRange(utc(week), utc(days[6]))),
        iconButton("right", t("ui.week.next"), () => move(7)),
        week !== weekStart(shownDay) && h("button.quiet", { type: "button", onclick: () => move(0) }, t("ui.week.current")),
      ),
      locked.size ? lockNote(app, locked) : "",
      h(
        "div.card.timesheet",
        {},
        sorted.length ? table : h("p.empty", {}, t("ui.entries.empty")),
        h("button", { type: "button", onclick: addRow }, t("ui.timesheet.add_row")),
      ),
      h("p.hint", {}, t("ui.timesheet.hint", { time: app.time(fromInput(`${week}T${morning}`, zone)) })),
    );
  }

  /** Input field of one cell and, if there are entries, a button for their details. */
  function hoursCell(row, day, mine, { label, archived }) {
    let shown = "";
    const input = h("input", {
      type: "text",
      autocomplete: "off",
      maxlength: "6",
      "aria-label": label,
      onchange: () => change(),
      onfocus: () => input.select(),
      onkeydown: (e) => {
        if (e.key === "Escape") reset();
      },
    });
    const details = iconButton("edit", `${t("ui.common.edit")}: ${label}`, () => showEntries(mine(), label));

    function reset() {
      input.value = shown;
      input.removeAttribute("aria-invalid");
    }

    function update(now) {
      const list = mine();
      const typing = input.value !== shown;
      shown = list.length ? duration(total(list, now)) : "";
      if (!typing) reset();
      const closed = locked.has(day.slice(0, 7));
      details.hidden = list.length === 0 || closed;
      // The server accepts no times in the future; a running timer is ended on the time tracking page.
      input.disabled = closed || day > shownDay || list.some((e) => !e.end_at) || (archived && !list.length);
    }

    function change() {
      if (input.value.trim() === shown) return reset();
      const target = parseHours(input.value);
      if (target === null) {
        input.setAttribute("aria-invalid", "true");
        toast(t("ui.timesheet.invalid"), { error: true });
        return;
      }
      input.removeAttribute("aria-invalid");
      const typed = input.value;
      queue = queue.then(async () => {
        try {
          await save(row, day, mine(), target, label);
        } catch (e) {
          fail(e);
          // Possibly changed on another device: continue with the real state.
          if (e.status) entries = await read().catch(() => entries);
        }
        if (input.value === typed) input.value = shown; // otherwise something new has been typed already
        refresh();
      });
    }

    return { elements: h("div.cell", {}, input, details), update };
  }

  // ---------------------------------------------------------------- Saving

  async function save(row, day, cell, target, label) {
    const at = (time) => Date.parse(fromInput(`${day}T${time}`, zone));
    const bounds = { from: at("00:00"), morning: at(morning), to: dayStart(addDays(day, 1), zone) };
    const steps = plan(cell, entries, target, bounds, api.now());
    if (!steps) throw new Error(t("ui.timesheet.no_room"));
    const like = cell.at(-1); // more of the same work: keep its details
    const lacking = (e) => catalog.settings.require_description && !e?.description.trim();
    let description = "";
    if (steps.resize.some((r) => lacking(r.entry)) || (steps.create.length && lacking(like))) {
      description = await askDescription(label);
      if (description === null) return;
    }
    if (steps.void.length) {
      added.set(rowKey(row), row); // an emptied row stays until the page is left
      const voided = await confirmVoid(steps.void, label);
      if (!voided) return;
    }
    for (const { entry, end } of steps.resize) {
      store(
        await api.patch(app.path(`/time-entries/${entry.id}`), {
          end_at: new Date(end).toISOString(),
          ...(lacking(entry) && { description }),
        }),
      );
    }
    for (const { from, to } of steps.create) {
      store(
        await api.post(app.path("/time-entries"), {
          project_id: row.project_id,
          task_id: row.task_id,
          start_at: new Date(from).toISOString(),
          end_at: new Date(to).toISOString(),
          ...(like && {
            description: like.description,
            billable: like.billable,
            tag_ids: like.tag_ids.filter((id) => catalog.tags.get(id) && !catalog.tags.get(id).archived),
          }),
          ...(lacking(like) && { description }),
        }),
      );
    }
  }

  /** Asks for the description if the organisation demands one; `null` if the person cancels. */
  function askDescription(label) {
    return new Promise((resolve) => {
      const input = h("input", { type: "text", required: true, maxlength: "2000", autocomplete: "off" });
      let description = null;
      const el = formDialog(
        t,
        { title: label },
        async () => {
          if (!input.value.trim()) throw new Error(t("error.description_required"));
          description = input.value.trim();
        },
        field(t("ui.timer.description"), input),
      );
      el.addEventListener("close", () => resolve(description));
    });
  }

  /** Voids entries after asking for the reason; `false` if the person cancels. */
  function confirmVoid(list, label) {
    return new Promise((resolve) => {
      let done = false;
      const what = h("p", {}, h("strong", {}, label), ` · ${duration(total(list, api.now()))}`);
      const el = reasonDialog(app, what, async (reason) => {
        for (const e of list) {
          if (!entries.some((x) => x.id === e.id)) continue; // already voided at the first attempt
          store(await api.post(app.path(`/time-entries/${e.id}/void`), { reason }));
        }
        done = true;
      });
      el.addEventListener("close", () => resolve(done));
    });
  }

  /** Takes an answer of the server over into the list. */
  function store(entry) {
    entries = entries.filter((e) => e.id !== entry.id);
    if (!entry.voided_at) entries.push(entry);
    entries.sort((a, b) => a.start_at.localeCompare(b.start_at));
  }

  // ---------------------------------------------------------------- Dialogs

  /** One entry is opened directly, several are offered as a list. */
  function showEntries(list, label) {
    const edit = (entry) => entryDialog(app, catalog, { entry, entries, done: load });
    if (list.length === 1) return edit(list[0]);
    return dialog(label, (close) =>
      h(
        "div",
        {},
        h(
          "ul.rows",
          {},
          list.map((e) => {
            const title = e.description || t("ui.entries.no_description");
            const then = (action) => () => {
              close();
              action(e);
            };
            return h(
              "li.row",
              {},
              h("div.row-main", {}, h(e.description ? "span.row-title" : "span.row-title.none", {}, title)),
              h("span.row-times", {}, `${app.time(e.start_at)} – ${e.end_at ? app.time(e.end_at) : "…"}`),
              h("span.row-duration", {}, duration(total([e], api.now()))),
              h(
                "div.row-actions",
                {},
                iconButton("edit", `${t("ui.common.edit")}: ${title}`, then(edit)),
                iconButton("void", `${t("ui.entries.void")}: ${title}`, then((x) => voidDialog(app, x, load))),
              ),
            );
          }),
        ),
        h("div.form-buttons", {}, h("button", { type: "button", onclick: close }, t("ui.common.close"))),
      ),
    );
  }

  function addRow() {
    const fields = entryFields(app, catalog);
    formDialog(
      t,
      { title: t("ui.timesheet.add_row"), label: t("ui.timesheet.add_row") },
      async () => {
        const { project_id, task_id } = fields.read();
        const key = rowKey({ project_id, task_id });
        added.set(key, { project_id, task_id });
        await load();
        const cells = [...box.querySelectorAll("tr[data-row]")].find((r) => r.dataset.row === key)?.querySelectorAll("input");
        // After the dialog has closed, which gives the focus back to the button.
        setTimeout(() => [...(cells ?? [])].find((c) => !c.disabled && !c.value)?.focus());
      },
      ...fields.choice,
    );
  }

  // ---------------------------------------------------------------- Flow

  const typing = () => box.contains(document.activeElement) && document.activeElement.matches("input");
  const reload = () => {
    if (!document.hidden && !typing() && !document.querySelector("dialog")) load().catch(fail);
  };

  await load();
  const timer = setInterval(() => {
    if (today() !== shownDay) reload(); // midnight: another day can be filled in
    else if (entries.some((e) => !e.end_at)) refresh();
  }, 30_000);
  signal.addEventListener("abort", () => clearInterval(timer));
  // Back in the tab: something may have been changed on another device.
  document.addEventListener("visibilitychange", reload, { signal });

  return h("div.stack", {}, h("h1.visually-hidden", {}, t("ui.timesheet.title")), box);
}
