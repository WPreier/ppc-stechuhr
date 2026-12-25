// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Working-time record: a month of one person with start, end and breaks, to print and sign. */

import { addDays, dayKey, duration, period } from "../time.js";
import { busy, h, iconButton, save, select, toast } from "../ui.js";
import { holidayName } from "./holidays.js";

export async function recordView(app, signal) {
  const { t, api } = app;
  const team = app.can("viewTeam");
  const members = team ? (await api.get(app.path("/members"))).members.filter((m) => m.role !== "kiosk") : [];
  const { record_signatures } = await api.get(app.path("/settings"));
  const today = dayKey(api.now(), app.zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });
  const hours = (seconds) => duration(seconds * 1000, true);

  let { person, month } = app.recordOf ?? { person: app.me.id, month: today };
  app.recordOf = null;
  const box = h("div.stack", { "aria-live": "polite" });
  let latest = 0; // only the last request is drawn

  const range = () => {
    const [from, to] = period("month", month);
    return { from, to };
  };
  const path = () => app.path(`/work-records/${person}`);

  async function load() {
    const number = ++latest;
    const record = await api.get(path(), range());
    if (signal.aborted || number !== latest) return;
    box.replaceChildren(...draw(record));
  }

  const files = ["pdf", "csv"].map((format) =>
    h(
      "button",
      {
        type: "button",
        onclick: (e) =>
          busy(e.currentTarget, async () => {
            const name = members.find((m) => m.user_id === person)?.name ?? app.me.name;
            const { blob } = await api.download(path(), { ...range(), format });
            save(blob, `${t("ui.record.title")} ${name} ${range().from.slice(0, 7)}.${format}`);
          }).catch(fail),
      },
      t(`ui.reports.${format}`),
    ),
  );

  const spans = (list) => list.map((s, i) => [i > 0 && ", ", h("span", {}, `${s.start.slice(0, 5)}–${s.end.slice(0, 5)}`)]);

  /** Public holidays and absences of a day. */
  const remarks = (d) =>
    [
      ...(d.holiday ? [[holidayName(app, d.holiday), d.holiday.half_day]] : []),
      ...d.absences.map((a) => [t(a.kind ? `ui.absence.kind.${a.kind}` : "ui.absence.away"), a.half_day]),
    ]
      .map(([name, half]) => (half ? `${name} (${t("ui.absence.half")})` : name))
      .join(", ");

  function rows(d) {
    const line = [];
    if (d.seconds || d.holiday || d.absences.length) {
      line.push(
        h(
          "tr",
          {},
          h("th", { scope: "row" }, app.day(d.day, { weekday: "short", day: "numeric", month: "short" })),
          h("td.spans", {}, spans(d.work), h("div.hint", {}, remarks(d)), d.breaks.length > 0 && h("div.hint", {}, `${t("ui.clock.pause")} `, spans(d.breaks))),
          h("td", {}, d.seconds ? hours(d.seconds) : "–"),
        ),
      );
    }
    if (d.week_seconds) {
      line.push(h("tr.muted", {}, h("th", { scope: "row", colspan: 2 }, t("ui.reports.week")), h("td", {}, hours(d.week_seconds))));
    }
    return line;
  }

  function draw({ from, days, seconds, running, source, approval, today: now }) {
    const [first, last] = period("month", from);
    const move = (day) => {
      month = day;
      load().catch(fail);
    };
    const title = app.day(first, { month: "long", year: "numeric" });
    const lines = days.flatMap(rows);
    const rest = days.filter((d) => d.rest_work);
    return [
      h(
        "section.card.report.record",
        { "aria-label": title },
        h(
          "div.week",
          {},
          iconButton("left", t("ui.reports.last_month"), () => move(addDays(first, -1))),
          h("strong", {}, title),
          last < now && iconButton("right", t("ui.account.next_month"), () => move(addDays(last, 1))),
        ),
        approval && h("p.hint", {}, `${t("ui.approval.status.approved")}: ${approval.by}, ${app.day(approval.day, { dateStyle: "medium" })}`),
        running && h("p.hint", {}, t("ui.record.running")),
        lines.length === 0
          ? h("p.empty", {}, t("ui.entries.empty"))
          : h(
              "table",
              {},
              h(
                "thead",
                {},
                h(
                  "tr",
                  {},
                  [t("ui.reports.day"), `${t("ui.entries.start")} – ${t("ui.entries.end")}`, t("ui.clock.worked")].map((x) =>
                    h("th", { scope: "col" }, x),
                  ),
                ),
              ),
              h(
                "tbody",
                {},
                lines,
                h("tr.group", {}, h("th", { scope: "row", colspan: 2 }, t("ui.reports.total")), h("td", {}, hours(seconds))),
              ),
            ),
      ),
      rest.length > 0 &&
        h(
          "section.card",
          {},
          h("h2", {}, t("ui.record.rest_work")),
          h(
            "ul.rows",
            {},
            rest.map((d) =>
              h(
                "li.row",
                {},
                h(
                  "div.row-main",
                  {},
                  h("span.row-title", {}, app.day(d.day, { weekday: "long", day: "numeric", month: "long" })),
                  h("span.row-meta", {}, d.rest_work.kinds.join("; ")),
                ),
                h("span.row-duration", {}, hours(d.rest_work.seconds)),
              ),
            ),
          ),
        ),
      h(
        "section.card",
        {},
        h("p", {}, `${t("ui.record.source")}: ${t(source === "clock" ? "ui.clock.title" : "ui.entries.title")}`),
        lines.length > 0 && days.some((d) => d.week_seconds) && h("p.hint", {}, t("ui.record.week_hint")),
        record_signatures && h("p.hint", {}, t("ui.record.hint")),
      ),
    ].filter(Boolean);
  }

  await load();
  return h(
    "div.stack",
    {},
    h(
      "div.head",
      {},
      h("h1", {}, t("ui.record.title")),
      team &&
        select(members.map((m) => [m.user_id, m.name]), person, {
          "aria-label": t("ui.entries.person"),
          onchange: (e) => {
            person = e.target.value;
            load().catch(fail);
          },
        }),
      files,
    ),
    box,
  );
}
