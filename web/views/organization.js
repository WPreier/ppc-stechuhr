// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Settings of the organisation: mandatory fields of time entries and location stamps. */

import { check, form, h, toast } from "../ui.js";

export async function organizationView(app) {
  const { t, api } = app;
  let saved = await api.get(app.path("/settings"));
  const box = (name, label) => [name, check(label, saved[name])];
  const required = [
    box("require_project", t("ui.projects.project")),
    box("require_task", t("ui.tasks.task")),
    box("require_description", t("ui.timer.description")),
  ];
  const location = box("location_stamping", t("ui.org.location"));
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
        if (changed.length) saved = await api.patch(app.path("/settings"), Object.fromEntries(changed));
        for (const [name, c] of [...required, location]) c.input.checked = saved[name];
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
    ),
  );
}
