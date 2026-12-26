// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Rules of the organisation: working week, days off, absences, time account, limits, approval, record, budgets, overview, calendar, rights. */

import { MONDAY, addDays, clockTime, duration } from "../time.js";
import { parseHours } from "../timesheet.js";
import { check, field, form, h, select, toast } from "../ui.js";
import { companyHolidays } from "./holidays.js";

const MINUTE = 60_000;
/** In the order of the year, as in crates/server/src/leave.rs. */
const HOLIDAYS = [
  "new_year",
  "epiphany",
  "good_friday",
  "easter_monday",
  "labour_day",
  "ascension",
  "whit_monday",
  "corpus_christi",
  "assumption",
  "national_day",
  "all_saints",
  "immaculate_conception",
  "christmas",
  "st_stephen",
];
/** As `Permission::GRANTABLE` in crates/server/src/rbac.rs. */
const RIGHTS = ["correct_team", "decide_team", "decide_own", "manage_projects", "manage_hours", "view_amounts", "manage_rates"];
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

export async function rulesView(app, signal) {
  const { t, api } = app;
  let saved = await api.get(app.path("/settings"));
  const daysOff = companyHolidays(app, signal);
  await daysOff.load();

  /** Per setting: `read` returns what is entered, `write` shows what is saved. */
  const controls = new Map();
  const bind = (name, read, write) => {
    controls.set(name, { read, write });
    write(saved[name]);
  };

  const box = (name, label) => {
    const c = check(label, false);
    bind(name, () => c.input.checked, (value) => (c.input.checked = value));
    return h("div", {}, c.el);
  };
  const choice = (name, label, options) => {
    const el = select(options, null);
    const known = new Map(options.map(([value]) => [String(value ?? ""), value]));
    bind(name, () => known.get(el.value), (value) => (el.value = value ?? ""));
    return field(label, el);
  };
  const number = (name, label, min, max) => {
    const el = h("input", { type: "number", inputmode: "numeric", required: true, min: String(min), max: String(max) });
    bind(name, () => Number(el.value), (value) => (el.value = String(value)));
    return field(label, el);
  };
  /** Several boxes for a list; `make` draws the box of one value. */
  const list = (name, values, make) => {
    const boxes = values.map((value) => [value, make(value)]);
    bind(
      name,
      () => boxes.filter(([, c]) => c.input.checked).map(([value]) => value),
      (chosen) => boxes.forEach(([value, c]) => (c.input.checked = chosen.includes(value))),
    );
    return boxes.map(([, c]) => c);
  };
  const card = (id, title, ...content) =>
    h("section.card", { role: "group", "aria-labelledby": `rules-${id}` }, h("h2", { id: `rules-${id}` }, title), ...content);
  const range = (from, to) => Array.from({ length: to - from + 1 }, (_, i) => from + i);
  const weekday = (i, style) => app.day(addDays(MONDAY, i), { weekday: style });

  // ---------------------------------------------------------------- Working week

  const hours = range(0, 6).map((i) =>
    h("input", { type: "text", inputmode: "text", autocomplete: "off", required: true, "aria-label": weekday(i, "long") }),
  );
  bind(
    "work_week",
    () =>
      hours.map((input) => {
        const value = parseHours(input.value);
        if (value === null) {
          input.focus();
          throw new Error(t("ui.account.invalid"));
        }
        return value / MINUTE;
      }),
    (week) => hours.forEach((input, i) => (input.value = duration(week[i] * MINUTE))),
  );
  const rest = list("rest_days", range(1, 7), (day) => check(weekday(day - 1, "long"), false));
  const start = h("input", { type: "time", required: true });
  bind(
    "day_start",
    () => {
      const [hour, minute] = start.value.split(":").map(Number);
      return hour * 60 + minute;
    },
    (value) => (start.value = clockTime(value)),
  );
  const restStart = range(0, 24).map((n) => [n, n === 24 ? t("ui.rules.rest_midnight") : clockTime(n * 60)]);

  // ---------------------------------------------------------------- Limits

  const minutes = [15, 20, 25, 30, 45, 60];
  if (saved.min_break_minutes && !minutes.includes(saved.min_break_minutes)) minutes.push(saved.min_break_minutes);
  const percents = [50, 60, 70, 75, 80, 85, 90, 95];
  if (saved.budget_warn_percent && !percents.includes(saved.budget_warn_percent)) percents.push(saved.budget_warn_percent);
  /** Two labels name a limit that is set right beside them. */
  const averageLabel = h("span", {});
  const breakLabel = h("span", {});
  const labels = () => {
    averageLabel.textContent = t("ui.org.average", { hours: saved.max_average_hours });
    breakLabel.textContent = t("ui.org.min_break", { hours: saved.break_after_hours });
  };
  labels();

  // ---------------------------------------------------------------- Rights

  const roles = ["manager", "accountant"];
  const granted = roles.map((role) =>
    list(`${role}_rights`, RIGHTS, (right) => {
      const c = check("", false);
      c.input.setAttribute("aria-label", `${t(`ui.role.${role}`)}: ${t(`ui.right.${right}`)}`);
      return c;
    }),
  );
  const rights = h(
    "div.report",
    {},
    h(
      "table.rights",
      {},
      h("thead", {}, h("tr", {}, h("td", {}), roles.map((role) => h("th", { scope: "col" }, t(`ui.role.${role}`))))),
      h(
        "tbody",
        {},
        RIGHTS.map((right, i) => h("tr", {}, h("th", { scope: "row" }, t(`ui.right.${right}`)), granted.map((boxes) => h("td", {}, boxes[i].el)))),
      ),
    ),
  );

  return h(
    "div.stack",
    {},
    h("h1", {}, t("ui.rules.title")),
    form(
      { label: t("ui.common.save") },
      async () => {
        // Send only what changed, so that nobody else's change is undone.
        const entered = [...controls].map(([name, c]) => [name, c.read()]);
        const changed = entered.filter(([name, value]) => !same(value, saved[name]));
        if (changed.length) saved = await api.patch(app.path("/settings"), Object.fromEntries(changed));
        for (const [name, c] of controls) c.write(saved[name]);
        labels();
        await daysOff.load();
        toast(t("ui.common.saved"));
      },
      card(
        "week",
        t("ui.rules.week"),
        h("p", {}, t("ui.rules.week_hint")),
        h("div.weekdays", {}, hours.map((input, i) => field(weekday(i, "short"), input))),
        h("div.limits", {}, field(t("ui.rules.day_start"), start), choice("rest_start_hour", t("ui.rules.rest_start"), restStart)),
        h("fieldset.choices", {}, h("legend", {}, t("ui.rules.rest_day")), rest.map((c) => c.el)),
        h("p.hint", {}, t("ui.rules.rest_hint")),
      ),
      card(
        "holidays",
        t("ui.holiday.title"),
        h("p", {}, t("ui.holiday.hint")),
        h("div.choices", {}, list("holidays", HOLIDAYS, (code) => check(t(`ui.holiday.day.${code}`), false)).map((c) => c.el)),
      ),
      card(
        "absences",
        t("ui.absence.title"),
        box("absence_kinds_public", t("ui.rules.kinds_public")),
        h("p.hint", {}, t("ui.rules.kinds_hint")),
        box("absence_approval", t("ui.rules.approval")),
        box("sick_approval", t("ui.rules.sick_approval")),
        box("absence_half_days", t("ui.rules.half_days")),
        box("leave_overdraw", t("ui.rules.overdraw")),
        h(
          "div.limits",
          {},
          choice("leave_carry_years", t("ui.rules.carry"), [[null, t("ui.org.reminder_off")], ...range(0, 10).map((n) => [n, String(n)])]),
          number("leave_sick_days", t("ui.rules.sick_days"), 0, 30),
        ),
      ),
      card(
        "account",
        t("ui.account.title"),
        h("p", {}, t("ui.org.account_hint")),
        choice("time_account_source", t("ui.org.account"), [["entries", t("ui.entries.title")], ["clock", t("ui.clock.title")]]),
        box("account_counts_today", t("ui.rules.counts_today")),
      ),
      card(
        "limits",
        t("ui.org.rules"),
        h("p", {}, t("ui.org.rules_hint")),
        choice("labour_rules", t("ui.org.rules"), [["AT", t("ui.org.rules_austria")], ["none", t("ui.warnings.unchecked")]]),
        h(
          "div.limits",
          {},
          number("max_daily_hours", t("ui.org.max_day"), 8, 24),
          number("max_weekly_hours", t("ui.org.max_week"), 40, 84),
          number("max_average_hours", t("ui.rules.average_hours"), 30, 60),
          choice("average_weeks", averageLabel, [17, 26, 52].map((n) => [n, String(n)])),
          number("break_after_hours", t("ui.rules.break_after"), 1, 12),
          choice("min_break_minutes", breakLabel, [...minutes.map((n) => [n, String(n)]), [null, t("ui.warnings.unchecked")]]),
          number("min_break_part_minutes", t("ui.rules.break_part"), 1, 30),
          number("min_daily_rest_hours", t("ui.org.min_rest"), 8, 24),
          number("min_weekly_rest_hours", t("ui.org.min_week_rest"), 24, 48),
        ),
        box("warn_days_off", t("ui.org.warn_days_off")),
      ),
      card("approval", t("ui.approval.title"), box("lock_on_submit", t("ui.rules.lock_on_submit"))),
      card(
        "record",
        t("ui.record.title"),
        box("record_signatures", t("ui.rules.signatures")),
        box("record_absence_kinds", t("ui.rules.record_kinds")),
      ),
      card(
        "budgets",
        t("ui.budget.title"),
        choice("budget_warn_percent", t("ui.rules.budget_warn"), [...percents.map((n) => [n, app.i18n.number(n / 100, { style: "percent" })]), [null, t("ui.org.reminder_off")]]),
        box("budget_billable_only", t("ui.rules.budget_billable")),
        box("budgets_public", t("ui.rules.budgets_public")),
        // Without M-Con it would promise something that does not happen.
        saved.mail_enabled && box("budget_mail", t("ui.rules.budget_mail")),
      ),
      card(
        "presence",
        t("ui.overview.title"),
        choice("presence_source", t("ui.rules.presence_source"), [
          ["both", `${t("ui.clock.title")} + ${t("ui.timer.title")}`],
          ["clock", t("ui.clock.title")],
          ["timer", t("ui.timer.title")],
        ]),
        box("presence_public", t("ui.rules.presence_public")),
      ),
      card(
        "calendar",
        t("ui.calendar.title"),
        choice("calendar_step", t("ui.rules.calendar_step"), [1, 5, 6, 10, 15, 30, 60].map((n) => [n, String(n)])),
      ),
      card("rights", t("ui.rules.rights"), h("p", {}, t("ui.rules.rights_hint")), rights),
    ),
    daysOff.el,
  );
}
