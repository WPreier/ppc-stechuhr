// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Settings of the organisation: mandatory fields, location stamps, basis of the time accounts, public holidays, working-time rules, reminder of a running timer. */

import { check, field, form, h, select, toast } from "../ui.js";
import { companyHolidays } from "./holidays.js";

export async function organizationView(app, signal) {
  const { t, api } = app;
  let saved = await api.get(app.path("/settings"));
  const box = (name, label) => [name, check(label, saved[name])];
  const required = [
    box("require_project", t("ui.projects.project")),
    box("require_task", t("ui.tasks.task")),
    box("require_description", t("ui.timer.description")),
  ];
  const location = box("location_stamping", t("ui.org.location"));
  const hours = Array.from({ length: 24 }, (_, i) => [i + 1, `${i + 1} h`]);
  const reminder = select([[null, t("ui.org.reminder_off")], ...hours], saved.timer_reminder_hours);
  const reminderHours = () => (reminder.value ? Number(reminder.value) : null);
  const source = select([["entries", t("ui.entries.title")], ["clock", t("ui.clock.title")]], saved.time_account_source);
  const holidays = select([["AT", t("ui.holiday.austria")], ["none", t("ui.holiday.none")]], saved.public_holidays);
  const number = (min, max, value) => h("input", { type: "number", inputmode: "numeric", required: true, min: String(min), max: String(max), value: String(value) });
  const minutes = [15, 20, 25, 30, 45, 60];
  if (saved.min_break_minutes && !minutes.includes(saved.min_break_minutes)) minutes.push(saved.min_break_minutes);
  /** Limits for the warnings: setting, label, control. */
  const limits = [
    ["max_daily_hours", t("ui.org.max_day"), number(8, 24, saved.max_daily_hours)],
    ["max_weekly_hours", t("ui.org.max_week"), number(40, 84, saved.max_weekly_hours)],
    ["average_weeks", t("ui.org.average"), select([17, 26, 52].map((n) => [n, String(n)]), saved.average_weeks)],
    ["min_break_minutes", t("ui.org.min_break"), select([...minutes.map((n) => [n, String(n)]), [null, t("ui.warnings.unchecked")]], saved.min_break_minutes)],
    ["min_daily_rest_hours", t("ui.org.min_rest"), number(8, 24, saved.min_daily_rest_hours)],
    ["min_weekly_rest_hours", t("ui.org.min_week_rest"), number(24, 48, saved.min_weekly_rest_hours)],
  ];
  const limit = (control) => (control.value === "" ? null : Number(control.value));
  const rules = select([["AT", t("ui.org.rules_austria")], ["none", t("ui.warnings.unchecked")]], saved.labour_rules);
  const warnDaysOff = box("warn_days_off", t("ui.org.warn_days_off"));
  const daysOff = companyHolidays(app, signal);
  await daysOff.load();
  const [project, task, description] = required.map(([, c]) => c.el);
  task.append(h("span.hint", {}, t("ui.org.task_hint")));

  return h(
    "div.stack",
    {},
    h("h1", {}, app.org.name),
    form(
      { label: t("ui.common.save") },
      async () => {
        // Send only what changed, so that nobody else's change is undone.
        const changed = [...required, location, warnDaysOff]
          .filter(([name, c]) => c.input.checked !== saved[name])
          .map(([name, c]) => [name, c.input.checked]);
        if (reminderHours() !== saved.timer_reminder_hours) changed.push(["timer_reminder_hours", reminderHours()]);
        if (source.value !== saved.time_account_source) changed.push(["time_account_source", source.value]);
        if (holidays.value !== saved.public_holidays) changed.push(["public_holidays", holidays.value]);
        if (rules.value !== saved.labour_rules) changed.push(["labour_rules", rules.value]);
        for (const [name, , control] of limits) if (limit(control) !== saved[name]) changed.push([name, limit(control)]);
        if (changed.length) saved = await api.patch(app.path("/settings"), Object.fromEntries(changed));
        for (const [name, c] of [...required, location, warnDaysOff]) c.input.checked = saved[name];
        reminder.value = saved.timer_reminder_hours ?? "";
        source.value = saved.time_account_source;
        holidays.value = saved.public_holidays;
        rules.value = saved.labour_rules;
        for (const [name, , control] of limits) control.value = saved[name] ?? "";
        await daysOff.load();
        toast(t("ui.common.saved"));
      },
      h(
        "section.card",
        { role: "group", "aria-labelledby": "org-required" },
        h("h2", { id: "org-required" }, t("ui.org.required")),
        h("p", {}, t("ui.org.required_hint")),
        h("div", {}, project),
        h("div", {}, task),
        h("div", {}, description),
      ),
      h(
        "section.card",
        { role: "group", "aria-labelledby": "org-location" },
        h("h2", { id: "org-location" }, t("ui.org.location_title")),
        h("p", {}, t("ui.org.location_hint")),
        location[1].el,
      ),
      h(
        "section.card",
        { role: "group", "aria-labelledby": "org-account" },
        h("h2", { id: "org-account" }, t("ui.org.account")),
        h("p", {}, t("ui.org.account_hint")),
        field(t("ui.account.actual"), source),
      ),
      h(
        "section.card",
        { role: "group", "aria-labelledby": "org-holidays" },
        h("h2", { id: "org-holidays" }, t("ui.holiday.title")),
        h("p", {}, t("ui.holiday.hint")),
        field(t("ui.holiday.title"), holidays),
      ),
      h(
        "section.card",
        { role: "group", "aria-labelledby": "org-rules" },
        h("h2", { id: "org-rules" }, t("ui.org.rules")),
        h("p", {}, t("ui.org.rules_hint")),
        field(t("ui.org.rules"), rules),
        h("div.limits", {}, limits.map(([, label, control]) => field(label, control))),
        warnDaysOff[1].el,
      ),
      // Without M-Con nothing is sent, so there is nothing to set.
      saved.mail_enabled &&
        h(
          "section.card",
          { role: "group", "aria-labelledby": "org-reminder" },
          h("h2", { id: "org-reminder" }, t("ui.org.reminder")),
          h("p", {}, t("ui.org.reminder_hint")),
          field(t("ui.org.reminder_after"), reminder),
        ),
    ),
    daysOff.el,
  );
}
