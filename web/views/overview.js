// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Overview: who is present right now, what waits for someone, and the hours of a week by person and project. */

import { addDays, dayKey, duration } from "../time.js";
import { h, iconButton, toast } from "../ui.js";
import { tightest } from "./budgets.js";
import { dot } from "./catalog.js";
import { holidayName } from "./holidays.js";

const REFRESH = 60_000;
/** Projects that are named; the reports have all of them. */
const PROJECTS = 8;
const STATES = [
  ["working", "ui.clock.state.in"],
  ["break", "ui.clock.state.break"],
  ["away", "ui.absence.away"],
  ["out", "ui.overview.out"],
];

export async function overviewView(app, signal) {
  const { t, api, i18n } = app;
  const team = app.can("viewTeam");
  const time = (seconds) => duration(seconds * 1000);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });
  const percent = (part, whole) => i18n.number(Math.floor((part / whole) * 100) / 100, { style: "percent" });

  let week; // a day of the week shown; undefined: the current one
  let shown; // the last answer
  let latest = 0; // only the last request is drawn
  const day = h("p.hint");
  const counts = h("dl.counts.card");
  const todo = h("section.card", { "aria-label": t("ui.overview.todo"), hidden: true });
  const people = h("ul.rows");
  const projects = h("section.card", { "aria-label": t("ui.projects.title") });
  const label = h("strong");
  const next = iconButton("right", t("ui.week.next"), () => move(7));

  async function load() {
    const number = ++latest;
    const result = await api.get(app.path("/overview"), { week });
    const report = team && (await api.get(app.path("/reports/summary"), { from: result.from, to: result.to, group: "project" }));
    if (signal.aborted || number !== latest) return;
    shown = result;
    draw(result);
    if (report) drawProjects(report);
  }

  function move(days) {
    week = addDays(shown.from, days);
    if (week <= shown.today && shown.today <= addDays(week, 6)) week = undefined;
    load().catch(fail);
  }

  function draw({ today, holiday, people: list, from, to }) {
    const date = app.day(today, { weekday: "long", day: "numeric", month: "long" });
    day.textContent = holiday ? `${date} · ${holidayName(app, holiday)}` : date;
    counts.replaceChildren(
      ...STATES.map(([state, key]) =>
        h("div", {}, h("dt", {}, mark(state), t(key)), h("dd", {}, i18n.number(list.filter((p) => p.state === state).length))),
      ),
    );
    if (team) {
      const range = new Intl.DateTimeFormat(i18n.locale, { dateStyle: "medium", timeZone: "UTC" });
      label.textContent = range.formatRange(new Date(`${from}T00:00:00Z`), new Date(`${to}T00:00:00Z`));
      next.hidden = to >= today;
    }
    const order = (p) => STATES.findIndex(([state]) => state === p.state) + (p.state ? 0 : STATES.length + 1);
    people.replaceChildren(...list.toSorted((a, b) => order(a) - order(b)).map(row));
  }

  const mark = (state) => h(`span.mark.mark-${state}`, { "aria-hidden": "true" });

  /** A time of today, otherwise with its day. */
  function moment(value) {
    if (dayKey(value, app.zone) === shown.today) return app.time(value);
    return `${app.date(value, { weekday: "short", day: "numeric", month: "short" })}, ${app.time(value)}`;
  }

  function status(p) {
    if (!p.state) return [t("ui.members.disabled")];
    const parts = [t(STATES.find(([state]) => state === p.state)[1])];
    if (p.since && (p.state === "working" || p.state === "break")) parts[0] += ` ${t("ui.clock.since", { time: moment(p.since) })}`;
    else if (p.since) parts.push(t("ui.overview.left", { time: moment(p.since) }));
    if (p.absence) {
      const { kind, half_day, to } = p.absence;
      const name = kind ? t(`ui.absence.kind.${kind}`) : p.state !== "away" && t("ui.absence.away");
      const more = half_day ? t("ui.absence.half") : to > shown.today && t("ui.overview.until", { time: app.day(to, { day: "numeric", month: "short" }) });
      const text = [name, more].filter(Boolean).join(", ");
      if (text) parts.push(text);
    } else if (p.day_off && p.state === "out") parts.push(t("ui.overview.free"));
    return parts;
  }

  function row(p) {
    const { timer } = p;
    const worked = p.actual_seconds + p.running_seconds;
    return h(
      p.state ? "li.row" : "li.row.muted",
      {},
      h(
        "div.row-main",
        {},
        h("span.row-title", {}, p.name),
        h("span.row-meta", {}, h("span", {}, mark(p.state), status(p).join(" · "))),
        timer && h("span.row-meta", {}, h("span", {}, timer.color && dot(timer.color), [timer.project ?? t("ui.projects.none"), timer.description].filter(Boolean).join(" · "))),
      ),
      team &&
        h(
          "div.measure",
          {},
          h(
            "div.measure-line",
            {},
            h("strong", {}, p.target_seconds ? t("ui.budget.used", { used: time(worked), budget: time(p.target_seconds) }) : time(worked)),
            p.target_seconds > 0 && h("span", {}, percent(worked, p.target_seconds)),
          ),
          p.target_seconds > 0 && bar(worked / p.target_seconds),
        ),
    );
  }

  function bar(share) {
    const fill = h("span");
    fill.style.inlineSize = `${Math.min(share, 1) * 100}%`;
    return h("div.measure-bar", { "aria-hidden": "true" }, fill);
  }

  // ---------------------------------------------------------------- Projects

  function drawProjects({ total, groups }) {
    const list = groups.filter((g) => g.seconds > 0).toSorted((a, b) => b.seconds - a.seconds);
    const billable = (x) => x.billable_seconds > 0 && `${t("ui.entries.billable")} ${time(x.billable_seconds)} (${percent(x.billable_seconds, x.seconds)})`;
    projects.replaceChildren(
      h("h2", {}, t("ui.projects.title")),
      ...(list.length
        ? [
            h("p.report-total", {}, h("strong", {}, time(total.seconds)), h("span", {}, billable(total))),
            h(
              "ul.rows",
              {},
              list.slice(0, PROJECTS).map((g) =>
                h(
                  "li.row",
                  {},
                  h(
                    "div.row-main",
                    {},
                    h("span.row-title", {}, g.color && dot(g.color), g.name ?? t("ui.projects.none")),
                    g.parent && h("span.row-meta", {}, g.parent),
                  ),
                  h(
                    "div.measure",
                    {},
                    h("div.measure-line", {}, h("strong", {}, time(g.seconds)), h("span", {}, billable(g))),
                    bar(g.seconds / list[0].seconds),
                  ),
                ),
              ),
            ),
            h("p", {}, h("a", { href: "#/reports" }, t("ui.reports.title"))),
          ]
        : [h("p.empty", {}, t("ui.entries.empty"))]),
    );
  }

  // ---------------------------------------------------------------- What waits for someone

  /** Only what this person can do something about. */
  async function loadTodo() {
    const { from, to } = shown;
    const mine = (x) => app.can(x.user_id === app.me.id ? "decideOwn" : "decideTeam");
    const decides = app.can("decideTeam") || app.can("decideOwn");
    const count = async (allowed, path, query, pick) => (allowed ? pick(await api.get(app.path(path), query)).length : 0);
    const found = await Promise.all([
      count(decides, "/absences", { status: "requested" }, (r) => r.absences.filter(mine)),
      count(decides, "/timesheets", { status: "submitted" }, (r) => r.timesheets.filter(mine)),
      count(true, "/warnings", { from, to }, (r) => r.warnings),
      count(app.can("viewBudgets"), "/budgets", {}, (r) => r.budgets.filter((b) => (tightest(b)?.state ?? "ok") !== "ok")),
    ]);
    if (signal.aborted) return;
    const items = [
      ["#/absences", t("ui.absence.open")],
      ["#/approval", t("ui.approval.waiting")],
      ["#/warnings", `${t("ui.warnings.title")} (${t("ui.week.current")})`],
      ["#/budgets", `${t("ui.budget.title")}: ${t("ui.budget.state.warning")} / ${t("ui.budget.state.exhausted")}`],
    ].flatMap(([href, text], i) => (found[i] ? [h("li.row", {}, h("a.row-main", { href }, text), h("strong", {}, i18n.number(found[i])))] : []));
    todo.hidden = !items.length;
    todo.replaceChildren(h("h2", {}, t("ui.overview.todo")), h("ul.rows", {}, items));
  }

  await load();
  if (team) loadTodo().catch(fail);
  // Someone who leaves the page open sees who comes and goes. Without a connection the last state stays.
  const refresh = () => document.hidden || load().catch(() => {});
  const timer = setInterval(refresh, REFRESH);
  signal.addEventListener("abort", () => clearInterval(timer));
  document.addEventListener("visibilitychange", refresh, { signal });

  return h(
    "div.stack",
    {},
    h("div.head", {}, h("h1", {}, t("ui.overview.title")), day),
    counts,
    team && todo,
    h(
      "section.card",
      { "aria-label": t("ui.members.title") },
      team && h("div.week", {}, iconButton("left", t("ui.week.previous"), () => move(-7)), label, next),
      people,
      team && h("p.hint", {}, `${t("ui.overview.hint")} ${t("ui.account.actual")}: ${t(shown.source === "clock" ? "ui.clock.title" : "ui.entries.title")}`),
    ),
    team && projects,
  );
}
