// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Reports: totals by person, client, project, task, week or day, single entries, export as PDF and CSV. */

import { addDays, dayKey, duration, period } from "../time.js";
import { busy, field, h, select, toast } from "../ui.js";
import { dot } from "./catalog.js";
import { Catalog } from "./entry-fields.js";

const PERIODS = [
  ["week", "ui.week.current"],
  ["last_week", "ui.week.previous"],
  ["month", "ui.reports.month"],
  ["last_month", "ui.reports.last_month"],
  ["year", "ui.reports.year"],
  ["custom", "ui.reports.custom"],
];
const GROUPS = [
  ["person", "ui.entries.person"],
  ["client", "ui.clients.client"],
  ["project", "ui.projects.project"],
  ["task", "ui.tasks.task"],
  ["week", "ui.reports.week"],
  ["day", "ui.reports.day"],
];
const NONE = { client: "ui.clients.none", project: "ui.projects.none", task: "ui.tasks.none" };

export async function reportsView(app, signal) {
  const { t, api } = app;
  const team = app.can("viewTeam");
  const [catalog, members] = await Promise.all([
    Catalog.load(app),
    team ? api.get(app.path("/members")).then((r) => r.members) : [],
  ]);
  const named = (list) => list.map(([value, key]) => [value, t(key)]);
  const time = (secs) => duration(secs * 1000, true);
  const onchange = () => load();

  // ---------------------------------------------------------------- Choice

  const [firstDay, lastDay] = period("month", dayKey(api.now(), app.zone));
  const chosen = select(named(PERIODS), "month", {
    onchange: () => {
      if (chosen.value !== "custom") [from.value, to.value] = period(chosen.value, dayKey(api.now(), app.zone));
      load();
    },
  });
  const dayInput = (value) =>
    h("input", {
      type: "date",
      required: true,
      min: "2000-01-01",
      max: "2099-12-31",
      value,
      onchange: () => {
        chosen.value = "custom";
        load();
      },
    });
  const from = dayInput(firstDay);
  const to = dayInput(lastDay);
  const view = select([["summary", t("ui.reports.summary")], ["detailed", t("ui.reports.detailed")]], "summary", { onchange });
  const group = select(named(GROUPS), "project", { onchange });
  const then = select([[null, t("ui.reports.no_then")], ...named(GROUPS)], team ? "person" : "task", { onchange });
  const all = [null, t("ui.reports.all")];
  const person = select([all, ...members.map((m) => [m.user_id, m.name])], null, { onchange });
  const client = select([all, ...[...catalog.clients.values()].map((c) => [c.id, c.name])], null, {
    onchange: () => {
      fillProjects();
      load();
    },
  });
  const project = select([], null, { onchange });
  const grouping = [field(t("ui.reports.group"), group), field(t("ui.reports.then"), then)];

  function fillProjects() {
    const before = project.value;
    const offered = [...catalog.projects.values()].filter((p) => !client.value || p.client_id === client.value);
    const label = (p) => {
      const owner = !client.value && catalog.clients.get(p.client_id)?.name;
      return owner ? `${p.name} (${owner})` : p.name;
    };
    project.replaceChildren(new Option(all[1], ""), ...offered.map((p) => new Option(label(p), p.id)));
    project.value = offered.some((p) => p.id === before) ? before : "";
  }

  function query() {
    const summary = view.value === "summary";
    return {
      from: from.value,
      to: to.value,
      group: summary ? group.value : undefined,
      then: (summary && then.value) || undefined,
      user_id: person.value || undefined,
      client_id: client.value || undefined,
      project_id: project.value || undefined,
    };
  }

  // ---------------------------------------------------------------- Result

  const result = h("section.card.report", { "aria-live": "polite" });
  let latest = 0; // only the last request is drawn

  async function load() {
    const number = ++latest;
    for (const el of grouping) el.hidden = view.value !== "summary";
    for (const b of exports) b.hidden = true;
    const ready = from.checkValidity() && to.checkValidity();
    result.replaceChildren(ready ? h("p.loading", {}, t("ui.common.loading")) : "");
    if (!ready) return;
    try {
      const report = await api.get(app.path(`/reports/${view.value}`), query());
      if (signal.aborted || number !== latest) return;
      draw(report);
    } catch (e) {
      if (signal.aborted || number !== latest) return;
      result.replaceChildren(h("p", { role: "alert" }, e.message));
    }
  }

  function draw(report) {
    const { total } = report;
    for (const b of exports) b.hidden = total.entries === 0;
    result.replaceChildren(
      h(
        "p.report-total",
        {},
        h("strong", {}, time(total.seconds)),
        h("span", {}, app.i18n.plural("ui.entries.count", total.entries)),
        total.billable_seconds > 0 && h("span", {}, `${t("ui.entries.billable")} ${time(total.billable_seconds)}`),
      ),
      report.running ? h("p.hint", {}, t("ui.reports.running")) : "",
      total.entries === 0 ? h("p.empty", {}, t("ui.entries.empty")) : report.groups ? summary(report) : detailed(report),
    );
  }

  function name(dim, item) {
    if (dim === "day") return app.day(item.key, { dateStyle: "full" });
    if (dim === "week") {
      const format = new Intl.DateTimeFormat(app.i18n.locale, { dateStyle: "medium", timeZone: "UTC" });
      return format.formatRange(new Date(`${item.key}T00:00:00Z`), new Date(`${addDays(item.key, 6)}T00:00:00Z`));
    }
    return item.name ?? t(NONE[dim]);
  }

  function summary(report) {
    const title = (dim) => t(GROUPS.find(([value]) => value === dim)[1]);
    const row = (dim, item, selector) =>
      h(
        selector,
        {},
        h(
          "th",
          { scope: "row" },
          item.color && dot(item.color),
          name(dim, item),
          item.parent && h("span.hint", {}, ` ${item.parent}`),
        ),
        h("td", {}, time(item.seconds)),
        h("td", {}, item.billable_seconds ? time(item.billable_seconds) : "–"),
      );
    return h(
      "table",
      {},
      h(
        "thead",
        {},
        h(
          "tr",
          {},
          h("th", { scope: "col" }, [report.group, report.then].filter(Boolean).map(title).join(" / ")),
          h("th", { scope: "col" }, t("ui.entries.duration")),
          h("th", { scope: "col" }, t("ui.entries.billable")),
        ),
      ),
      report.groups.map((g) =>
        h(
          "tbody",
          {},
          row(report.group, g, report.then ? "tr.group" : "tr"),
          g.groups.map((item) => row(report.then, item, "tr.sub")),
        ),
      ),
    );
  }

  function detailed(report) {
    const { entries, total } = report;
    return h(
      "div",
      {},
      h(
        "ul.rows",
        {},
        entries.map((e) =>
          h(
            "li.row",
            {},
            h(
              "div.row-main",
              {},
              h(e.description ? "span.row-title" : "span.row-title.none", {}, e.description || t("ui.entries.no_description")),
              h(
                "span.row-meta",
                {},
                team && h("span", {}, e.person),
                e.project && h("span", {}, dot(e.color), [e.client, e.project, e.task].filter(Boolean).join(" · ")),
                e.tags.map((tag) => h("span.tag", {}, tag)),
                e.billable && h("span.tag", {}, t("ui.entries.billable")),
              ),
            ),
            h("span.row-times", {}, `${app.date(e.start_at)}, ${app.time(e.start_at)} – ${app.time(e.end_at)}`),
            h("span.row-duration", {}, time(e.seconds)),
          ),
        ),
      ),
      entries.length < total.entries && h("p.hint", {}, t("ui.reports.limited", { max: app.i18n.number(entries.length) })),
    );
  }

  const exports = ["pdf", "csv"].map((format) =>
    h(
      "button",
      {
        type: "button",
        hidden: true,
        onclick: (e) =>
          busy(e.currentTarget, async () => {
            const { blob, name } = await api.download(app.path(`/reports/${view.value}`), { ...query(), format });
            const url = URL.createObjectURL(blob);
            h("a", { href: url, download: name || `ppc-time.${format}` }).click();
            setTimeout(() => URL.revokeObjectURL(url), 60_000);
          }).catch((x) => signal.aborted || toast(x.message, { error: true })),
      },
      t(`ui.reports.${format}`),
    ),
  );

  fillProjects();
  await load();
  return h(
    "div.stack",
    {},
    h("div.head", {}, h("h1", {}, t("ui.reports.title")), exports),
    h(
      "section.card.report-choice",
      { "aria-label": t("ui.reports.period") },
      field(t("ui.reports.period"), chosen),
      field(t("ui.reports.from"), from),
      field(t("ui.reports.to"), to),
      team && field(t("ui.entries.person"), person),
      catalog.clients.size > 0 && field(t("ui.clients.client"), client),
      field(t("ui.projects.project"), project),
      field(t("ui.reports.view"), view),
      grouping,
    ),
    result,
  );
}
