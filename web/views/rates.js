// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Hourly rates of the organisation, people, projects and tasks; cost rates of the organisation and people. */

import { money, moneyInput, parseMoney, ratesOf } from "../money.js";
import { dayKey, period } from "../time.js";
import { busy, field, formDialog, h, select, toast } from "../ui.js";
import { dot } from "./catalog.js";

const CURRENCIES = ["EUR", "CHF", "CZK", "DKK", "GBP", "HUF", "NOK", "PLN", "RON", "SEK", "USD"];
const KIND = { hourly: "ui.rates.hourly", cost: "ui.rates.cost" };

export async function ratesView(app, signal) {
  const { t, api, i18n } = app;
  const manage = app.can("manageRates");
  const kinds = manage ? ["hourly", "cost"] : ["hourly"];
  const today = () => dayKey(api.now(), app.zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });
  const [{ members }, { projects }, { clients }, settings] = await Promise.all([
    api.get(app.path("/members")),
    api.get(app.path("/projects")),
    api.get(app.path("/clients"), { include_archived: true }),
    api.get(app.path("/settings")),
  ]);
  /** The text about who sees the rates only fits the rights that are preset. */
  const presetRights =
    settings.accountant_rights.join() === "view_amounts" &&
    !settings.manager_rights.some((r) => ["view_amounts", "manage_rates"].includes(r));
  const people = members.filter((m) => m.role !== "kiosk");
  const tasks = new Map(); // project → its tasks, only for those that are expanded
  const box = h("div.stack");
  let currency;
  let rates;

  async function load() {
    ({ currency, rates } = await api.get(app.path("/rates")));
    // Tasks with a rate of their own must not be overlooked.
    const wanted = new Set(rates.map((r) => r.project_id).filter((id) => projects.some((p) => p.id === id)));
    await Promise.all([...wanted].filter((id) => !tasks.has(id)).map(loadTasks));
    if (!signal.aborted) draw();
  }

  async function loadTasks(project) {
    tasks.set(project, (await api.get(app.path(`/projects/${project}/tasks`))).tasks);
  }

  const perHour = (cents) => (cents === null ? t("ui.rates.none") : `${money(cents, currency, i18n)}/h`);
  const from = (rate) => `${t("ui.account.valid_from")} ${app.day(rate.valid_from, { dateStyle: "medium" })}`;

  // ---------------------------------------------------------------- Tables

  /** Cell with the rate that applies today and the next change. */
  function cell(kind, scope, subject, name) {
    const { all, current, next } = ratesOf(rates, kind, subject, today());
    const known = current && current.cents !== null;
    const open = () => edit(kind, scope, subject, name, all);
    return h(
      "td",
      {},
      manage
        ? h(
            "button.link",
            { type: "button", "aria-label": `${name}, ${t(KIND[kind])}: ${known ? perHour(current.cents) : t("ui.rates.set")}`, onclick: open },
            known ? perHour(current.cents) : t("ui.rates.set"),
          )
        : known
          ? perHour(current.cents)
          : "–",
      next && h("div.hint", {}, `${from(next)}: ${perHour(next.cents)}`),
    );
  }

  function table(title, columns, rows) {
    return h(
      "table",
      {},
      h("thead", {}, h("tr", {}, [title, ...columns.map((kind) => t(KIND[kind]))].map((x) => h("th", { scope: "col" }, x)))),
      h("tbody", {}, rows),
    );
  }

  function row(selector, columns, scope, subject, name, ...label) {
    return h(selector, {}, h("th", { scope: "row" }, ...label), columns.map((kind) => cell(kind, scope, subject, name)));
  }

  function projectRows(p) {
    const list = tasks.get(p.id);
    const client = clients.find((c) => c.id === p.client_id);
    const toggle = h(
      "button.link",
      {
        type: "button",
        "aria-label": `${t("ui.tasks.title")}: ${p.name}`,
        "aria-expanded": String(Boolean(list)),
        onclick: (e) =>
          busy(e.currentTarget, async () => {
            if (list) tasks.delete(p.id);
            else await loadTasks(p.id);
            if (!signal.aborted) draw();
          }).catch(fail),
      },
      t("ui.tasks.title"),
    );
    return [
      row(
        "tr",
        ["hourly"],
        "project",
        p.id,
        p.name,
        dot(p.color),
        p.name,
        client && h("span.hint", {}, ` ${client.name}`),
        !p.billable && h("span.hint", {}, ` · ${t("ui.rates.not_billable")}`),
        h("div.row-meta", {}, toggle, list?.length === 0 && t("ui.common.empty")),
      ),
      (list ?? []).map((task) => row("tr.sub", ["hourly"], "task", task.id, `${p.name}, ${task.name}`, task.name)),
    ];
  }

  function draw() {
    const chosen = select(CURRENCIES.map((c) => [c, c]), currency, {
      onchange: () =>
        busy(chosen, async () => {
          try {
            await api.patch(app.path("/settings"), { currency: chosen.value });
            toast(t("ui.common.saved"));
          } finally {
            await load();
          }
        }).catch(fail),
    });
    const everyone = t("ui.rates.default");
    box.replaceChildren(
      h(
        "section.card",
        {},
        h("p", {}, t("ui.rates.hint")),
        presetRights && h("p.hint", {}, t("ui.rates.visible")),
        manage && field(t("ui.rates.currency"), chosen, t("ui.rates.currency_hint")),
      ),
      h(
        "section.card.report",
        { "aria-label": t("ui.entries.person") },
        table(t("ui.entries.person"), kinds, [
          row("tr.group", kinds, "organization", null, everyone, everyone),
          people.map((m) =>
            row(
              m.status === "active" ? "tr" : "tr.muted",
              kinds,
              "person",
              m.user_id,
              m.name,
              m.name,
              m.status !== "active" && h("span.hint", {}, ` ${t("ui.members.disabled")}`),
            ),
          ),
        ]),
      ),
      h(
        "section.card.report",
        { "aria-label": t("ui.projects.title") },
        projects.length
          ? table(t("ui.projects.project"), ["hourly"], projects.map(projectRows))
          : h("p.empty", {}, t("ui.projects.none")),
      ),
    );
  }

  // ---------------------------------------------------------------- Dialog

  function edit(kind, scope, subject, name, all) {
    const start = h("input", { type: "date", required: true, min: "2000-01-01", max: "2099-12-31", value: period("month", today())[0] });
    const amount = h("input", {
      type: "text",
      inputmode: "decimal",
      autocomplete: "off",
      maxlength: "9",
      placeholder: moneyInput(8500, i18n),
    });
    const existing = all.map((r) =>
      h(
        "li.row",
        {},
        h("div.row-main", {}, h("span.row-title", {}, perHour(r.cents)), h("span.row-meta", {}, from(r))),
        h(
          "button.quiet",
          {
            type: "button",
            onclick: (e) =>
              busy(e.currentTarget, async () => {
                await api.post(app.path(`/rates/${r.id}/remove`));
                el.close();
                await load();
              }).catch(fail),
          },
          t("ui.account.remove"),
        ),
      ),
    );
    const el = formDialog(
      t,
      { title: `${t(KIND[kind])}: ${name}` },
      async () => {
        const cents = amount.value.trim() ? parseMoney(amount.value) : null;
        // Without a rate to end, an empty field is an oversight.
        if (cents === null && (amount.value.trim() || !all.length)) {
          amount.focus();
          throw new Error(t("ui.rates.invalid"));
        }
        await api.post(app.path("/rates"), { kind, scope, subject_id: subject, valid_from: start.value, cents });
        await load();
        toast(t("ui.common.saved"));
      },
      existing.length > 0 && h("ul.rows", {}, existing),
      h("div.pair", {}, field(`${t(KIND[kind])} (${currency})`, amount), field(t("ui.account.valid_from"), start)),
      h("p.hint", {}, t("ui.rates.valid_hint")),
    );
    amount.focus();
  }

  await load();
  return h("div.stack", {}, h("div.head", {}, h("h1", {}, t("ui.rates.title"))), box);
}
