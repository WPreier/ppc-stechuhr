// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Budgets of projects in hours, as an amount or both, and what is used of them. */

import { money, moneyInput, parseMoney } from "../money.js";
import { parseHours } from "../timesheet.js";
import { duration } from "../time.js";
import { field, formDialog, h, iconButton, select, toast } from "../ui.js";
import { dot } from "./catalog.js";

const MINUTE = 60_000;
const MAX_HOURS = 599_999 * MINUTE;
const PERIODS = [
  ["total", "ui.budget.total"],
  ["month", "ui.budget.monthly"],
  ["year", "ui.budget.yearly"],
];

/** The budget of a project that is used up furthest; `undefined` without one. */
export const tightest = (b) => [b.hours, b.amount].filter(Boolean).sort((x, y) => y.percent - x.percent)[0];

/** Percentage, in words as well if a threshold has been reached. */
export function budgetState(app, usage) {
  const { t } = app;
  const percent = app.i18n.number(usage.percent / 100, { style: "percent" });
  return h(`span.budget-${usage.state}`, {}, usage.state === "ok" ? percent : `${percent} · ${t(`ui.budget.state.${usage.state}`)}`);
}

/**
 * Sets the budget of a project. `budget` is a line of `GET /budgets`, `choices` are others to choose from instead.
 * `currency` is only given to those who may see amounts.
 */
export function budgetDialog(app, { budget, choices, currency }, done) {
  const { t, api, i18n } = app;
  const project = choices && select(choices.map((b) => [b.project_id, b.name]), choices[0].project_id);
  const entry = (value) => h("input", { type: "text", inputmode: "text", autocomplete: "off", maxlength: "12", value });
  const hours = entry(budget?.hours ? duration(budget.hours.budget_minutes * MINUTE) : "");
  const amount = entry(budget?.amount ? moneyInput(budget.amount.budget_cents, i18n) : "");
  const period = select(PERIODS.map(([value, key]) => [value, t(key)]), budget?.period ?? "total");
  const start = h("input", { type: "date", min: "2000-01-01", max: "2099-12-31", value: budget?.starts_on ?? "" });
  /** Value of a field, `null` if it is empty. */
  const read = (input, parse, message) => {
    if (!input.value.trim()) return null;
    const value = parse(input.value);
    if (value) return value;
    input.focus();
    throw new Error(t(message));
  };
  formDialog(
    t,
    { title: budget ? `${t("ui.budget.budget")}: ${budget.name}` : t("ui.budget.add") },
    async () => {
      const milliseconds = read(hours, (text) => parseHours(text, MAX_HOURS), "ui.account.invalid");
      const data = { minutes: milliseconds && milliseconds / MINUTE, period: period.value, starts_on: start.value || null };
      if (currency) data.cents = read(amount, (text) => parseMoney(text, 9), "ui.rates.invalid");
      await api.patch(app.path(`/budgets/${budget?.project_id ?? project.value}`), data);
      await done();
      toast(t("ui.common.saved"));
    },
    project && field(t("ui.projects.project"), project),
    h("div.pair", {}, field(t("ui.account.hours"), hours), currency && field(`${t("ui.rates.amount")} (${currency})`, amount)),
    currency && h("p.hint", {}, t("ui.budget.fields_hint")),
    field(t("ui.reports.period"), period),
    field(t("ui.budget.starts_on"), start, t("ui.budget.starts_hint")),
  );
  (project ?? hours).focus();
}

export async function budgetsView(app, signal) {
  const { t, api, i18n } = app;
  const manage = app.can("manageProjects");
  const box = h("div.stack");
  const add = h("button.primary", { type: "button", hidden: true });

  async function load() {
    const result = await api.get(app.path("/budgets"));
    if (!signal.aborted) draw(result);
  }

  function draw({ budgets, currency }) {
    const set = budgets.filter(tightest).sort((a, b) => tightest(b).percent - tightest(a).percent);
    const open = budgets.filter((b) => !tightest(b));
    add.hidden = !manage || !open.length;
    add.onclick = () => budgetDialog(app, { choices: open, currency }, load);
    box.replaceChildren(
      h(
        "section.card",
        { "aria-label": t("ui.budget.title") },
        set.length ? h("ul.rows", {}, set.map((b) => row(b, currency))) : h("p.empty", {}, t("ui.budget.none")),
        h("p.hint", {}, t("ui.budget.hint")),
      ),
    );
  }

  function row(b, currency) {
    const time = (secs) => duration(secs * 1000);
    const cash = (cents) => money(cents, currency, i18n);
    const period = { month: t("ui.reports.month"), year: t("ui.reports.year") }[b.period];
    const start = b.starts_on && `${t("ui.budget.starts_on")} ${app.day(b.starts_on, { dateStyle: "medium" })}`;
    return h(
      "li.row.budget",
      {},
      h(
        "div.row-main",
        {},
        h("span.row-title", {}, dot(b.color), b.name),
        h("span.row-meta", {}, [b.client, period, start].filter(Boolean).join(" · ")),
      ),
      h(
        "div.budget-usages",
        {},
        b.hours && usage(b.hours, t("ui.account.hours"), b.hours.used_seconds, b.hours.budget_minutes * 60, time),
        b.amount && usage(b.amount, t("ui.rates.amount"), b.amount.used_cents, b.amount.budget_cents, cash),
        b.amount?.unrated_seconds > 0 && h("p.hint", {}, t("ui.rates.missing", { hours: time(b.amount.unrated_seconds) })),
      ),
      manage && h("div.row-actions", {}, iconButton("edit", `${t("ui.common.edit")}: ${b.name}`, () => budgetDialog(app, { budget: b, currency }, load))),
    );
  }

  /** One budget as a bar with figures. */
  function usage(state, label, used, budget, text) {
    const bar = h("span");
    bar.style.inlineSize = `${Math.min(state.percent, 100)}%`;
    const rest = used > budget ? t("ui.budget.over", { value: text(used - budget) }) : t("ui.budget.left", { value: text(budget - used) });
    return h(
      "div",
      {},
      h("div.budget-line", {}, h("span", {}, `${label}: ${t("ui.budget.used", { used: text(used), budget: text(budget) })}`), budgetState(app, state)),
      h(`div.budget-bar.budget-${state.state}`, { "aria-hidden": "true" }, bar),
      h("div.hint", {}, rest),
    );
  }

  add.textContent = t("ui.budget.add");
  await load();
  return h("div.stack", {}, h("div.head", {}, h("h1", {}, t("ui.budget.title")), add), box);
}
