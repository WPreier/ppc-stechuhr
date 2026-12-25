// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

import { check, field, h, select } from "../ui.js";

/** Projects, clients, tags and tasks of an organisation, including archived ones (for old entries), and its settings. */
export class Catalog {
  #tasks = new Map();

  constructor(app, projects, clients, tags, settings) {
    this.app = app;
    this.settings = settings;
    this.projects = new Map(projects.map((p) => [p.id, p]));
    this.clients = new Map(clients.map((c) => [c.id, c]));
    this.tags = new Map(tags.map((x) => [x.id, x]));
  }

  static async load(app) {
    const all = { include_archived: true };
    const [{ projects }, { clients }, { tags }, settings] = await Promise.all([
      app.api.get(app.path("/projects"), all),
      app.api.get(app.path("/clients"), all),
      app.api.get(app.path("/tags"), all),
      app.api.get(app.path("/settings")),
    ]);
    return new Catalog(app, projects, clients, tags, settings);
  }

  /** Tasks of a project; simultaneous calls share the request. */
  tasks(project) {
    if (!project) return Promise.resolve([]);
    if (!this.#tasks.has(project)) {
      const request = this.app.api
        .get(this.app.path(`/projects/${project}/tasks`), { include_archived: true })
        .then((r) => r.tasks);
      request.catch(() => this.#tasks.delete(project));
      this.#tasks.set(project, request);
    }
    return this.#tasks.get(project);
  }
}

/**
 * Input fields of a time entry. `changed(name)` reports every change with the name of the
 * field in the API. `follow`: billable follows the default of the chosen project. `running`: the
 * entry has no end yet, so the mandatory fields of the organisation may stay empty for now.
 */
export function entryFields(app, catalog, { follow = false, running = false, changed = () => {} } = {}) {
  const { t } = app;
  const required = running ? {} : catalog.settings;
  const description = h("input", {
    type: "text",
    maxlength: "2000",
    autocomplete: "off",
    required: required.require_description,
    onchange: () => changed("description"),
  });
  const project = h("select", { required: required.require_project, onchange: () => projectChanged() });
  const task = h("select", { onchange: () => changed("task_id") });
  const billable = check(t("ui.entries.billable"), false, () => changed("billable"));
  const tagList = h("div.tag-list");
  const tagSummary = h("summary");
  const tags = h("details.tags", {}, tagSummary, tagList);
  const projectField = field(t("ui.projects.project"), project);
  const taskField = field(t("ui.tasks.task"), task);

  const chosen = () => [...tagList.querySelectorAll("input:checked")].map((i) => i.value);

  function summarize() {
    const names = chosen().map((id) => catalog.tags.get(id)?.name);
    tagSummary.textContent = names.length ? names.join(", ") : t("ui.tags.title");
  }

  function fillProjects(current) {
    const groups = new Map();
    for (const p of catalog.projects.values()) {
      if (p.archived && p.id !== current) continue;
      const client = catalog.clients.get(p.client_id)?.name ?? "";
      groups.set(client, [...(groups.get(client) ?? []), new Option(p.name, p.id)]);
    }
    const sorted = [...groups].sort(([a], [b]) => a.localeCompare(b, app.i18n.locale));
    project.replaceChildren(
      new Option(t("ui.projects.none"), ""),
      ...sorted.flatMap(([client, options]) => (client ? [h("optgroup", { label: client }, options)] : options)),
    );
    project.value = current ?? "";
  }

  async function fillTasks(current) {
    const wanted = project.value;
    const items = await catalog.tasks(wanted).catch(() => []);
    if (project.value !== wanted) return; // a different project was chosen in the meantime
    const open = items.filter((x) => !x.archived || x.id === current);
    task.replaceChildren(new Option(t("ui.tasks.none"), ""), ...open.map((x) => new Option(x.name, x.id)));
    task.value = current ?? "";
    taskField.hidden = open.length === 0;
    task.required = Boolean(required.require_task) && items.some((x) => !x.archived);
  }

  async function projectChanged() {
    const followed = follow && catalog.projects.get(project.value);
    if (followed) billable.input.checked = followed.billable;
    task.value = ""; // the task belongs to the old project
    task.required = false; // until the tasks of the new one are loaded
    changed("project_id");
    await fillTasks(null);
  }

  function set(entry = {}) {
    description.value = entry.description ?? "";
    billable.input.checked = entry.billable ?? false;
    fillProjects(entry.project_id);
    task.replaceChildren(...(entry.task_id ? [new Option("…", entry.task_id)] : []));
    taskField.hidden = !entry.task_id;
    task.required = false; // until the tasks are loaded
    fillTasks(entry.task_id);
    const current = entry.tag_ids ?? [];
    const offered = [...catalog.tags.values()].filter((x) => !x.archived || current.includes(x.id));
    tagList.replaceChildren(
      ...offered.map((x) => {
        const c = check(x.name, current.includes(x.id), () => {
          summarize();
          changed("tag_ids");
        });
        c.input.value = x.id;
        return c.el;
      }),
    );
    tags.hidden = offered.length === 0;
    summarize();
  }

  set();
  return {
    set,
    description,
    read: () => ({
      description: description.value.trim(),
      project_id: project.value || null,
      task_id: task.value || null,
      billable: billable.input.checked,
      tag_ids: chosen(),
    }),
    /** Only project and task. */
    choice: [projectField, taskField],
    elements: [
      field(t("ui.timer.description"), description),
      projectField,
      taskField,
      tags,
      billable.el,
    ],
  };
}
