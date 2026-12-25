// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Warnings according to the working-time acts: a month of one person or of everyone, and a note for other pages. */

import { addDays, dayKey, duration, period } from "../time.js";
import { check, h, iconButton, select, toast } from "../ui.js";
import { holidayName } from "./holidays.js";

/** Where the limits come from; the names of the acts are not translated. */
const SECTION = {
  daily_max: "§ 9 AZG",
  break: "§ 11 AZG",
  daily_rest: "§ 12 AZG",
  sunday: "§ 3 ARG",
  rest_day: "§§ 3, 4 ARG",
  holiday: "§ 7 ARG",
  weekly_max: "§ 9 AZG",
  weekly_rest: "§§ 3, 4 ARG",
  weekly_average: "§ 9 AZG",
};

const hours = (minutes) => duration((minutes ?? 0) * 60_000);
const text = (app, w) => app.t(`ui.warnings.rule.${w.rule}`, { value: hours(w.minutes), limit: hours(w.limit_minutes), hours: w.after_hours ?? "" });

/** The warnings of a week in short, with a link to the page. */
export function warningNote(app, warnings) {
  const { t } = app;
  return h(
    "section.note.warnings",
    { "aria-label": t("ui.warnings.title") },
    h("a", { href: "#/warnings" }, t("ui.warnings.title")),
    h(
      "ul",
      {},
      warnings.map((w) => h("li", {}, h("span.warning-day", {}, app.day(w.day, { weekday: "short", day: "numeric", month: "short" })), ` ${text(app, w)}`)),
    ),
  );
}

export async function warningsView(app, signal) {
  const { t, api } = app;
  const team = app.can("viewTeam");
  const manage = app.can("manageMembers");
  const today = dayKey(api.now(), app.zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });

  let person = team ? null : app.me.id; // null: everyone
  let month = today;
  let people = [];
  const head = h("div.head");
  const box = h("div.stack", { "aria-live": "polite" });
  let latest = 0; // only the last request is drawn

  async function load() {
    const number = ++latest;
    const [from, to] = period("month", month);
    const result = await api.get(app.path("/warnings"), { from, to, user_id: person ?? undefined });
    if (signal.aborted || number !== latest) return;
    if (person === null) people = result.people;
    drawHead();
    box.replaceChildren(...draw(result));
  }

  function show(id) {
    person = id;
    load().catch(fail);
  }

  function drawHead() {
    head.replaceChildren(
      h("h1", {}, t("ui.warnings.title")),
      team
        ? select([[null, t("ui.reports.all")], ...people.map((p) => [p.user_id, p.name])], person, {
            "aria-label": t("ui.entries.person"),
            onchange: (e) => show(e.target.value || null),
          })
        : "",
    );
  }

  function row(w) {
    return h(
      "li.row",
      {},
      h(
        "div.row-main",
        {},
        h("span.row-title", {}, text(app, w)),
        h(
          "span.row-meta",
          {},
          h("span", {}, app.day(w.day, { weekday: "long", day: "numeric", month: "long" })),
          w.holiday && h("span", {}, holidayName(app, { code: w.holiday })),
          person === null && h("button.link", { type: "button", onclick: () => show(w.user_id) }, w.name),
          h("span.tag", {}, SECTION[w.rule]),
        ),
      ),
    );
  }

  function draw({ from, to, warnings, people: shown, labour_rules, source }) {
    if (labour_rules === "none") return [h("p.empty.card", {}, t("ui.warnings.off"))];
    const move = (day) => {
      month = day;
      load().catch(fail);
    };
    const unchecked = shown.filter((p) => !p.checked);
    const one = person !== null && shown[0];
    return [
      h(
        "section.card",
        { "aria-label": app.day(from, { month: "long", year: "numeric" }) },
        h(
          "div.week",
          {},
          iconButton("left", t("ui.reports.last_month"), () => move(addDays(from, -1))),
          h("strong", {}, app.day(from, { month: "long", year: "numeric" })),
          to < today && iconButton("right", t("ui.account.next_month"), () => move(addDays(to, 1))),
        ),
        one && !one.checked
          ? h("p.empty", {}, t("ui.warnings.unchecked"))
          : warnings.length
            ? h("ul.rows", {}, warnings.toReversed().map(row))
            : h("p.empty", {}, t("ui.warnings.empty")),
        person === null && unchecked.length > 0 && h("p.hint", {}, `${t("ui.warnings.unchecked")}: ${unchecked.map((p) => p.name).join(", ")}`),
      ),
      h(
        "section.card",
        {},
        h("p", {}, `${t("ui.account.actual")}: ${t(source === "clock" ? "ui.clock.title" : "ui.entries.title")}`),
        h("p.hint", {}, t("ui.warnings.hint")),
        manage && one && personCheck(one),
      ),
    ];
  }

  function personCheck({ user_id, checked }) {
    const c = check(t("ui.warnings.check"), checked, async () => {
      c.input.disabled = true;
      try {
        await api.patch(app.path(`/warnings/${user_id}`), { checked: c.input.checked });
        await load();
        toast(t("ui.common.saved"));
      } catch (e) {
        c.input.checked = checked;
        c.input.disabled = false;
        fail(e);
      }
    });
    c.el.append(h("span.hint", {}, t("ui.warnings.check_hint")));
    return h("div", {}, c.el);
  }

  await load();
  return h("div.stack", {}, head, box);
}
