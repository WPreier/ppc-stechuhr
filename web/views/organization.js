// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Settings of the organisation: mandatory fields, location stamps, basis of the time accounts, public holidays, reminder of a running timer. */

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
        const changed = [...required, location]
          .filter(([name, c]) => c.input.checked !== saved[name])
          .map(([name, c]) => [name, c.input.checked]);
        if (reminderHours() !== saved.timer_reminder_hours) changed.push(["timer_reminder_hours", reminderHours()]);
        if (source.value !== saved.time_account_source) changed.push(["time_account_source", source.value]);
        if (holidays.value !== saved.public_holidays) changed.push(["public_holidays", holidays.value]);
        if (changed.length) saved = await api.patch(app.path("/settings"), Object.fromEntries(changed));
        for (const [name, c] of [...required, location]) c.input.checked = saved[name];
        reminder.value = saved.timer_reminder_hours ?? "";
        source.value = saved.time_account_source;
        holidays.value = saved.public_holidays;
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
