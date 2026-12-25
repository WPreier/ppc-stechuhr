// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

import { busy, check, field, formDialog, h, iconButton, select, toast } from "../ui.js";
import { budgetDialog, budgetState, tightest } from "./budgets.js";

const LABELS = {
  projects: { title: "ui.projects.title", add: "ui.projects.new", max: 200 },
  clients: { title: "ui.clients.title", add: "ui.clients.new", max: 200 },
  tags: { title: "ui.tags.title", add: "ui.tags.new", max: 100 },
  tasks: { title: "ui.tasks.title", add: "ui.tasks.new", max: 200 },
};

/** Management of projects (with tasks), clients or tags. */
export function catalogView(kind) {
  return async (app) => {
    const { t, api } = app;
    const labels = LABELS[kind];
    let archived = false;
    let clients = [];
    let budgets = [];
    let currency; // only for those who see amounts
    const body = h("div");

    async function load() {
      const query = { include_archived: archived || undefined };
      const [list, all, budget] = await Promise.all([
        api.get(app.path(`/${kind}`), query),
        kind === "projects" ? api.get(app.path("/clients"), { include_archived: true }) : { clients: [] },
        kind === "projects" ? api.get(app.path("/budgets")) : { budgets: [] },
      ]);
      clients = all.clients;
      ({ budgets, currency } = budget);
      const items = list[kind];
      body.replaceChildren(
        items.length ? h("ul.rows", {}, items.map(row)) : h("p.empty", {}, t("ui.common.empty")),
      );
    }

    function row(item) {
      const client = clients.find((c) => c.id === item.client_id);
      const budget = budgets.find((b) => b.project_id === item.id);
      const usage = budget && tightest(budget);
      return h(
        item.archived ? "li.row.muted" : "li.row",
        {},
        h(
          "div.row-main",
          {},
          h("span.row-title", {}, kind === "projects" && dot(item.color), item.name),
          h(
            "span.row-meta",
            {},
            [client?.name, item.billable && t("ui.entries.billable"), item.archived && t("ui.common.archived")]
              .filter(Boolean)
              .join(" · "),
            usage && h("span", {}, `${t("ui.budget.budget")}: `, budgetState(app, usage)),
          ),
          kind === "projects" && tasks(item),
        ),
        actions(
          app,
          `/${kind}/${item.id}`,
          item,
          () => edit(item),
          load,
          budget &&
            h(
              "button.quiet",
              { type: "button", "aria-label": `${t("ui.budget.budget")}: ${item.name}`, onclick: () => budgetDialog(app, { budget, currency }, load) },
              t("ui.budget.budget"),
            ),
        ),
      );
    }

    /** Tasks are only loaded when the item is expanded. */
    function tasks(project) {
      const list = h("div");
      const refresh = async () => {
        const { tasks: items } = await api.get(app.path(`/projects/${project.id}/tasks`), {
          include_archived: archived || undefined,
        });
        list.replaceChildren(
          items.length
            ? h(
                "ul.rows",
                {},
                items.map((task) =>
                  h(
                    task.archived ? "li.row.muted" : "li.row",
                    {},
                    h("span.row-main", {}, task.name),
                    actions(app, `/tasks/${task.id}`, task, () => nameDialog("tasks", `/tasks/${task.id}`, refresh, task), refresh),
                  ),
                ),
              )
            : h("p.empty", {}, t("ui.common.empty")),
          project.archived
            ? ""
            : h(
                "button",
                { type: "button", onclick: () => nameDialog("tasks", `/projects/${project.id}/tasks`, refresh) },
                t("ui.tasks.new"),
              ),
        );
      };
      return h(
        "details",
        {
          ontoggle: async (e) => {
            if (e.target.open && !list.hasChildNodes()) await refresh().catch((x) => toast(x.message, { error: true }));
          },
        },
        h("summary", {}, t("ui.tasks.title")),
        list,
      );
    }

    /** Dialog for everything that only has a name. With `item` change, otherwise create. */
    function nameDialog(what, path, done, item) {
      const name = h("input", { type: "text", required: true, maxlength: String(LABELS[what].max), value: item?.name ?? "" });
      formDialog(
        t,
        { title: item ? t("ui.common.edit") : t(LABELS[what].add) },
        async () => {
          await (item ? api.patch(app.path(path), { name: name.value }) : api.post(app.path(path), { name: name.value }));
          await done();
        },
        field(t("ui.projects.name"), name),
      );
    }

    function edit(item) {
      if (kind !== "projects") {
        nameDialog(kind, item ? `/${kind}/${item.id}` : `/${kind}`, load, item);
        return;
      }
      const name = h("input", { type: "text", required: true, maxlength: "200", value: item?.name ?? "" });
      const color = h("input", { type: "color", value: item?.color ?? "#3366cc" });
      const billable = check(t("ui.entries.billable"), item?.billable ?? true);
      const choices = clients.filter((c) => !c.archived || c.id === item?.client_id).map((c) => [c.id, c.name]);
      const client = select([[null, t("ui.clients.none")], ...choices], item?.client_id);
      formDialog(
        t,
        { title: item ? t("ui.common.edit") : t("ui.projects.new") },
        async () => {
          const data = {
            name: name.value,
            color: color.value,
            billable: billable.input.checked,
            client_id: client.value || null,
          };
          await (item ? api.patch(app.path(`/projects/${item.id}`), data) : api.post(app.path("/projects"), data));
          await load();
        },
        field(t("ui.projects.name"), name),
        field(t("ui.clients.client"), client),
        field(t("ui.projects.color"), color),
        billable.el,
      );
    }

    await load();
    const toggle = check(t("ui.common.show_archived"), false, async (e) => {
      archived = e.target.checked;
      await load().catch((x) => toast(x.message, { error: true }));
    });
    return h(
      "section",
      {},
      h(
        "div.head",
        {},
        h("h1", {}, t(labels.title)),
        toggle.el,
        h("button.primary", { type: "button", onclick: () => edit() }, t(labels.add)),
      ),
      h("div.card", {}, body),
    );
  };
}

export function dot(color) {
  const el = h("span.dot", { "aria-hidden": "true" });
  el.style.backgroundColor = color;
  return el;
}

function actions(app, path, item, edit, done, more) {
  const { t, api } = app;
  return h(
    "div.row-actions",
    {},
    more,
    !item.archived && iconButton("edit", `${t("ui.common.edit")}: ${item.name}`, edit),
    h(
      "button.quiet",
      {
        type: "button",
        onclick: (e) =>
          busy(e.currentTarget, async () => {
            await api.patch(app.path(path), { archived: !item.archived });
            await done();
          }).catch((x) => toast(x.message, { error: true })),
      },
      t(item.archived ? "ui.common.restore" : "ui.common.archive"),
    ),
  );
}
