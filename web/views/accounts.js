// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Time account: target and actual hours, balance, manual bookings; for managers the balances of everyone. */

import { MONDAY, addDays, dayKey, duration, period, signed } from "../time.js";
import { parseHours } from "../timesheet.js";
import { busy, field, formDialog, h, iconButton, select, toast } from "../ui.js";
import { holidayName } from "./holidays.js";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

export async function accountsView(app, signal) {
  const { t, api } = app;
  const team = app.can("viewTeam");
  /** Whether target hours and bookings of this person can be changed. */
  const manages = (id) => app.can("manageHours") && (id !== app.me.id || app.can("decideOwn"));
  const settings = await api.get(app.path("/settings"));
  const today = () => dayKey(api.now(), app.zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });
  const balance = (seconds) => signed(seconds * 1000);
  const perWeek = (minutes) => t("ui.account.week", { hours: duration(minutes * MINUTE) });

  let person = team ? null : app.me.id; // null: everyone
  let month = today();
  const box = h("div.stack", { "aria-live": "polite" });
  const head = h("div.head");
  let latest = 0; // only the last request is drawn

  async function load() {
    const number = ++latest;
    if (person === null) {
      const { accounts } = await api.get(app.path("/time-accounts"));
      if (signal.aborted || number !== latest) return;
      drawHead(accounts);
      box.replaceChildren(everyone(accounts));
      return;
    }
    const [from, to] = period("month", month);
    const [{ accounts }, account] = await Promise.all([
      team ? api.get(app.path("/time-accounts")) : { accounts: [] },
      api.get(app.path(`/time-accounts/${person}`), { from, to }),
    ]);
    if (signal.aborted || number !== latest) return;
    drawHead(accounts, account);
    box.replaceChildren(...one(account));
  }

  function show(id) {
    person = id;
    month = today();
    load().catch(fail);
  }

  function drawHead(accounts, account) {
    head.replaceChildren(
      h("h1", {}, t("ui.account.title")),
      team
        ? select([[null, t("ui.reports.all")], ...accounts.map((a) => [a.user_id, a.name])], person, {
            "aria-label": t("ui.entries.person"),
            onchange: (e) => show(e.target.value || null),
          })
        : "",
      account && manages(account.user_id) ? h("button", { type: "button", onclick: () => scheduleDialog(account) }, t("ui.account.schedule")) : "",
      account?.schedules.length && manages(account.user_id)
        ? h("button", { type: "button", onclick: () => bookDialog(account) }, t("ui.account.book"))
        : "",
    );
  }

  // ---------------------------------------------------------------- Everyone

  function everyone(accounts) {
    return h(
      "section.card.report",
      { "aria-label": t("ui.account.title") },
      h(
        "table",
        {},
        h(
          "thead",
          {},
          h(
            "tr",
            {},
            h("th", { scope: "col" }, t("ui.entries.person")),
            h("th", { scope: "col" }, t("ui.account.schedule")),
            h("th", { scope: "col" }, t("ui.account.balance")),
          ),
        ),
        h(
          "tbody",
          {},
          accounts.map((a) =>
            h(
              a.status === "active" ? "tr" : "tr.muted",
              {},
              h(
                "th",
                { scope: "row" },
                h("button.link", { type: "button", onclick: () => show(a.user_id) }, a.name),
                a.status !== "active" && h("span.hint", {}, ` ${t("ui.members.disabled")}`),
              ),
              h("td", {}, a.week_target_minutes === null ? "–" : perWeek(a.week_target_minutes)),
              h("td", {}, a.balance_seconds === null ? "–" : h("strong", {}, balance(a.balance_seconds))),
            ),
          ),
        ),
      ),
    );
  }

  // ---------------------------------------------------------------- One person

  function one(account) {
    const { schedules, source } = account;
    if (!schedules.length) return [h("p.empty.card", {}, t("ui.account.none"))];
    const current = schedules.find((s) => s.valid_from <= account.today);
    return [
      h(
        "section.card",
        { "aria-label": t("ui.account.balance") },
        h(
          "p.report-total",
          {},
          h("strong", {}, balance(account.balance_seconds)),
          current && h("span", {}, `${t("ui.account.schedule")}: ${perWeek(sum(current.minutes))}`),
          h("span", {}, `${t("ui.account.actual")}: ${t(source === "clock" ? "ui.clock.title" : "ui.entries.title")}`),
        ),
        !account.counts_today && h("p.hint", {}, t("ui.account.today_hint")),
      ),
      ledger(account),
    ];
  }

  /** The days of a month from the balance carried over to the one at its end. */
  function ledger(account) {
    const move = (day) => {
      month = day;
      load().catch(fail);
    };
    const line = (selector, title, target, actual, difference) =>
      h(
        selector,
        {},
        h("th", { scope: "row" }, title),
        [target, actual, difference].map((x) => h("td", {}, x)),
      );
    const hours = (seconds) => duration(seconds * 1000);
    const booked = (b) =>
      line("tr", [b.reason, h("span.hint", {}, ` ${app.day(b.day, { dateStyle: "short" })}, ${b.created_by}`)], "", "", signed(b.minutes * MINUTE));
    const shown = account.days.filter((d) => d.day <= account.today && (d.agreed_seconds || (d.target_seconds !== null && d.actual_seconds)));
    /** Why the target hours differ from the agreed ones. */
    const reasons = (d) =>
      [
        ...(d.holiday ? [[holidayName(app, d.holiday), d.holiday.half_day]] : []),
        ...d.absences.map((a) => [t(`ui.absence.kind.${a.kind}`), a.half_day]),
      ].map(([name, half]) => (half ? `${name} (${t("ui.absence.half")})` : name));
    const day = (d) =>
      line(
        d.counted ? "tr" : "tr.muted",
        [app.day(d.day, { weekday: "short", day: "numeric", month: "short" }), h("span.hint", {}, ` ${reasons(d).join(", ")}`)],
        hours(d.target_seconds),
        hours(d.actual_seconds),
        d.counted ? balance(d.actual_seconds - d.target_seconds) : "–",
      );
    return h(
      "section.card.report",
      { "aria-label": app.day(account.from, { month: "long", year: "numeric" }) },
      h(
        "div.week",
        {},
        iconButton("left", t("ui.reports.last_month"), () => move(addDays(account.from, -1))),
        h("strong", {}, app.day(account.from, { month: "long", year: "numeric" })),
        account.to < account.today && iconButton("right", t("ui.account.next_month"), () => move(addDays(account.to, 1))),
      ),
      h(
        "table",
        {},
        h(
          "thead",
          {},
          h(
            "tr",
            {},
            ["ui.reports.day", "ui.account.target", "ui.account.actual", "ui.account.difference"].map((key) => h("th", { scope: "col" }, t(key))),
          ),
        ),
        h(
          "tbody",
          {},
          line("tr", t("ui.account.opening"), "", "", balance(account.opening_seconds)),
          shown.map(day),
          line(
            "tr.group",
            t("ui.reports.total"),
            hours(account.target_seconds),
            hours(account.actual_seconds),
            balance(account.actual_seconds - account.target_seconds),
          ),
          account.bookings.map(booked),
          line("tr.group", t("ui.account.balance"), "", "", balance(account.closing_seconds)),
        ),
      ),
    );
  }

  // ---------------------------------------------------------------- Dialogs

  const dayInput = (value, max = "2099-12-31") => h("input", { type: "date", required: true, min: "2000-01-01", max, value });
  const hoursInput = (value, props) => h("input", { type: "text", inputmode: "text", autocomplete: "off", required: true, value, ...props });
  function readHours(input, max) {
    const value = parseHours(input.value, max);
    if (value === null) {
      input.focus();
      throw new Error(t("ui.account.invalid"));
    }
    return value / MINUTE;
  }

  function scheduleDialog(account) {
    const { schedules } = account;
    const before = schedules[0]?.minutes ?? settings.work_week;
    const from = dayInput(period("month", account.today)[0]);
    const total = h("output");
    const update = () => {
      const read = days.map((d) => parseHours(d.value));
      total.textContent = read.includes(null) ? "–" : perWeek(sum(read) / MINUTE);
    };
    const days = before.map((minutes) => hoursInput(duration(minutes * MINUTE), { oninput: update }));
    update();
    const existing = schedules.map((s) =>
      h(
        "li.row",
        {},
        h(
          "div.row-main",
          {},
          h("span.row-title", {}, perWeek(sum(s.minutes))),
          h("span.row-meta", {}, `${t("ui.account.valid_from")} ${app.day(s.valid_from, { dateStyle: "medium" })}`),
        ),
        h(
          "button.quiet",
          {
            type: "button",
            onclick: (e) =>
              busy(e.currentTarget, async () => {
                await api.post(app.path(`/time-accounts/${account.user_id}/schedules/${s.id}/remove`));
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
      { title: `${t("ui.account.schedule")}: ${account.name}` },
      async () => {
        await api.post(app.path(`/time-accounts/${account.user_id}/schedules`), {
          valid_from: from.value,
          minutes: days.map((d) => readHours(d)),
        });
        await load();
        toast(t("ui.common.saved"));
      },
      h("p.hint", {}, t("ui.account.schedule_hint")),
      existing.length > 0 && h("ul.rows", {}, existing),
      field(t("ui.account.valid_from"), from),
      h(
        "div.weekdays",
        {},
        days.map((input, i) => field(app.day(addDays(MONDAY, i), { weekday: "short" }), input)),
      ),
      h("p", {}, h("strong", {}, total)),
    );
  }

  function bookDialog(account) {
    const day = dayInput(account.today, account.today);
    const kind = select([["1", t("ui.account.add")], ["-1", t("ui.account.subtract")]], "1");
    const hours = hoursInput("", { placeholder: "7:30" });
    const reason = h("input", { type: "text", required: true, minlength: "3", maxlength: "500" });
    formDialog(
      t,
      { title: `${t("ui.account.book")}: ${account.name}`, label: t("ui.account.book") },
      async () => {
        await api.post(app.path(`/time-accounts/${account.user_id}/bookings`), {
          day: day.value,
          minutes: Number(kind.value) * readHours(hours, 9999 * HOUR),
          reason: reason.value,
        });
        month = day.value;
        await load();
        toast(t("ui.common.saved"));
      },
      h("p.hint", {}, t("ui.account.book_hint")),
      field(t("ui.reports.day"), day),
      h("div.pair", {}, field(`${t("ui.account.add")} / ${t("ui.account.subtract")}`, kind), field(t("ui.account.hours"), hours)),
      field(t("ui.entries.reason"), reason),
    );
  }

  await load();
  return h("div.stack", {}, head, box);
}

const sum = (list) => list.reduce((n, x) => n + x, 0);
