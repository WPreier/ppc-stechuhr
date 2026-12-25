// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Public holidays and further days off, shared by several pages. */

import { dayKey } from "../time.js";
import { busy, check, field, formDialog, h, iconButton, toast } from "../ui.js";

/** Statutory holidays are translated, further days off keep the name they were given. */
export const holidayName = (app, holiday) => holiday.name ?? app.t(`ui.holiday.day.${holiday.code}`);

export function holidayRow(app, holiday, action) {
  return h(
    "li.row",
    {},
    h(
      "div.row-main",
      {},
      h("span.row-title", {}, holidayName(app, holiday)),
      h(
        "span.row-meta",
        {},
        h("span", {}, app.day(holiday.day, { weekday: "long", day: "numeric", month: "long" })),
        holiday.half_day && h("span.tag", {}, app.t("ui.absence.half")),
        holiday.id && holiday.yearly && h("span.tag", {}, app.t("ui.holiday.yearly")),
      ),
    ),
    action,
  );
}

/** Card for the rules of the organisation: the days off of a year, add and remove. */
export function companyHolidays(app, signal) {
  const { t, api } = app;
  const today = dayKey(api.now(), app.zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });
  let year = Number(today.slice(0, 4));
  const list = h("div", { "aria-live": "polite" });
  const title = h("strong", {});

  async function load() {
    const { year: shown, holidays } = await api.get(app.path("/holidays"), { year });
    if (signal.aborted || shown !== year) return;
    title.textContent = String(year);
    list.replaceChildren(
      holidays.length ? h("ul.rows", {}, holidays.map((x) => holidayRow(app, x, x.id && removeButton(x)))) : h("p.empty", {}, t("ui.common.empty")),
    );
  }

  function removeButton(holiday) {
    return h(
      "button.quiet",
      {
        type: "button",
        "aria-label": `${t("ui.account.remove")}: ${holiday.name}`,
        onclick: (e) =>
          busy(e.currentTarget, async () => {
            await api.post(app.path(`/holidays/${holiday.id}/remove`), holiday.yearly ? { from_year: year } : {});
            await load();
          }).catch(fail),
      },
      t("ui.account.remove"),
    );
  }

  function add() {
    const day = h("input", { type: "date", required: true, min: "2000-01-01", max: "2099-12-31", value: `${year}-12-24` });
    const name = h("input", { type: "text", required: true, maxlength: "100" });
    const half = check(t("ui.absence.half"), false);
    const yearly = check(t("ui.holiday.yearly"), true);
    formDialog(
      t,
      { title: t("ui.holiday.add") },
      async () => {
        await api.post(app.path("/holidays"), {
          day: day.value,
          name: name.value,
          half_day: half.input.checked,
          yearly: yearly.input.checked,
        });
        year = Number(day.value.slice(0, 4));
        await load();
        toast(t("ui.common.saved"));
      },
      field(t("ui.projects.name"), name),
      field(t("ui.reports.day"), day),
      h("div", {}, half.el),
      h("div", {}, yearly.el),
    );
  }

  const move = (by) => {
    year += by;
    load().catch(fail);
  };
  const el = h(
    "section.card",
    { "aria-labelledby": "org-days-off" },
    h("h2", { id: "org-days-off" }, t("ui.holiday.own")),
    h("p", {}, t("ui.holiday.own_hint")),
    h(
      "div.week",
      {},
      iconButton("left", t("ui.holiday.previous_year"), () => move(-1)),
      title,
      iconButton("right", t("ui.holiday.next_year"), () => move(1)),
    ),
    list,
    h("p.hint", {}, t("ui.holiday.yearly_hint")),
    h("div", {}, h("button", { type: "button", onclick: add }, t("ui.holiday.add"))),
  );
  return { el, load };
}
