// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Time off: requests, sick leave, what is left of the leave, public holidays; of everyone, for members only who is away. */

import { dayKey, period } from "../time.js";
import { busy, check, field, formDialog, h, iconButton, select, toast } from "../ui.js";
import { holidayRow } from "./holidays.js";

const KINDS = ["vacation", "sick", "time_in_lieu", "special"];
/** Statutory leave in Austria: five weeks (§ 2 UrlG). */
const WEEKS_OF_LEAVE = 5;

export async function absencesView(app, signal) {
  const { t, api } = app;
  const team = app.can("viewTeam");
  const settings = await api.get(app.path("/settings"));
  const today = () => dayKey(api.now(), app.zone);
  const fail = (e) => signal.aborted || toast(e.message, { error: true });
  const number = (n) => app.i18n.number(n || 0); // never "-0"
  const decides = (id) => app.can(id === app.me.id ? "decideOwn" : "decideTeam");
  /** Whether entitlement and bookings of this person can be changed. */
  const manages = (id) => app.can("manageHours") && (id !== app.me.id || app.can("decideOwn"));
  const needsApproval = (kind) => (kind === "sick" ? settings.sick_approval : settings.absence_approval);
  /** Colleagues only learn the kind if the organisation wants so. */
  const kindName = (a) => t(a.kind ? `ui.absence.kind.${a.kind}` : "ui.absence.away");

  let person = team ? null : app.me.id; // null: everyone
  let year = Number(today().slice(0, 4));
  let people = team ? [] : [{ user_id: app.me.id, name: app.me.name }]; // for the selection lists
  const head = h("div.head");
  const box = h("div.stack", { "aria-live": "polite" });
  let latest = 0; // only the last request is drawn

  async function load() {
    const request = ++latest;
    const get = (path, query) => api.get(app.path(path), query);
    const accounts = team ? get("/leave-accounts") : { accounts: [] };
    let account;
    let content;
    if (person === null && !team) {
      const { absences } = await get("/absences", { status: "approved", from: today() });
      content = () => [section(t("ui.absence.upcoming"), absences)];
    } else if (person === null) {
      const [list, requested, coming] = await Promise.all([
        accounts,
        get("/absences", { status: "requested" }),
        get("/absences", { status: "approved", from: today() }),
      ]);
      people = list.accounts;
      content = () => [
        section(t("ui.absence.open"), requested.absences),
        section(t("ui.absence.upcoming"), coming.absences),
        balances(people),
      ];
    } else {
      const [list, leaveAccount, { absences }, { holidays }] = await Promise.all([
        accounts,
        get(`/leave-accounts/${person}`),
        get("/absences", { user_id: person, from: `${year}-01-01`, to: `${year}-12-31` }),
        get("/holidays", { year }),
      ]);
      if (team) people = list.accounts;
      account = leaveAccount;
      content = () => [leave(account), section(t("ui.absence.title"), absences, years()), publicHolidays(holidays)];
    }
    if (signal.aborted || request !== latest) return;
    drawHead(account);
    box.replaceChildren(...content());
  }

  function show(id) {
    person = id;
    load().catch(fail);
  }

  function drawHead(account) {
    head.replaceChildren(
      h("h1", {}, t("ui.absence.title")),
      select([[null, t("ui.reports.all")], ...people.map((a) => [a.user_id, a.name])], person, {
        "aria-label": t("ui.entries.person"),
        onchange: (e) => show(e.target.value || null),
      }),
      account && manages(account.user_id) ? h("button", { type: "button", onclick: () => entitlementDialog(account) }, t("ui.leave.entitlement")) : "",
      account?.entitlements.length && manages(account.user_id)
        ? h("button", { type: "button", onclick: () => bookDialog(account) }, t("ui.leave.book"))
        : "",
      person === null || person === app.me.id || app.can("decideTeam")
        ? h("button.primary", { type: "button", onclick: addDialog }, t("ui.absence.add"))
        : "",
    );
  }

  // ---------------------------------------------------------------- Absences

  function section(title, absences, navigation) {
    return h(
      "section.card",
      { "aria-label": title },
      h("div.week", {}, h("h2", {}, title), navigation),
      absences.length ? h("ul.rows", {}, absences.map(row)) : h("p.empty", {}, t("ui.absence.empty")),
    );
  }

  /** Steps from year to year. */
  function years() {
    const step = (icon, label, by) =>
      iconButton(icon, label, () => {
        year += by;
        load().catch(fail);
      });
    return h(
      "div.week.week-total",
      {},
      step("left", t("ui.holiday.previous_year"), -1),
      h("strong", {}, String(year)),
      step("right", t("ui.holiday.next_year"), 1),
    );
  }

  /** What needed no approval can be taken back in the same way; sick leave is for others to correct. */
  const free = (a) => a.status === "approved" && a.kind !== "sick" && !settings.absence_approval;

  function row(a) {
    const closed = a.status === "rejected" || a.status === "cancelled";
    const short = { day: "numeric", month: "short", year: "numeric" };
    const dates = a.from === a.to ? [a.from] : [a.from, a.to];
    const kind = kindName(a);
    const mine = a.user_id === app.me.id;
    const decide = (what, label, props = {}) =>
      h("button", { type: "button", "aria-label": `${label}: ${kind}, ${a.name}`, onclick: () => what(a), ...props }, label);
    return h(
      closed ? "li.row.voided" : "li.row",
      {},
      h(
        "div.row-main",
        {},
        h("span.row-title", {}, person === null ? `${a.name}: ${kind}` : kind),
        h(
          "span.row-meta",
          {},
          h("span.row-times", {}, dates.map((d) => app.day(d, { weekday: "short", ...short })).join(" – ")),
          a.half_day ? h("span", {}, t("ui.absence.half")) : a.days !== undefined && h("span", {}, `${t("ui.absence.days")}: ${number(a.days)}`),
          (a.status === "requested" || closed) && h("span.tag", {}, t(`ui.absence.status.${a.status}`)),
        ),
        a.note && h("span.hint", {}, a.note),
        a.decision_reason && h("span.hint", {}, `${a.decided_by}: ${a.decision_reason}`),
      ),
      !closed &&
        h(
          "div.row-actions",
          {},
          a.status === "requested" && decides(a.user_id) && [decide(approve, t("ui.absence.approve")), decide(reject, t("ui.absence.reject"))],
          mine && !decides(a.user_id) && (a.status === "requested" || free(a)) && decide(withdraw, t("ui.absence.withdraw")),
          a.status === "approved" && decides(a.user_id) && decide(cancel, t("ui.absence.cancel")),
        ),
    );
  }

  const change = async (a, what, body) => {
    await api.post(app.path(`/absences/${a.id}/${what}`), body);
    await load();
    toast(t("ui.common.saved"));
  };
  const approve = (a) => change(a, "approve").catch(fail);
  const withdraw = (a) => change(a, "cancel").catch(fail);
  const reject = (a) => reasonDialog(a, "reject", t("ui.absence.reject"));
  const cancel = (a) => reasonDialog(a, "cancel", t("ui.absence.cancel"));

  function reasonDialog(a, what, label) {
    const required = a.user_id !== app.me.id;
    const reason = h("input", { type: "text", required, minlength: "3", maxlength: "500" });
    formDialog(
      t,
      { title: `${label}: ${kindName(a)}, ${a.name}`, label, danger: true },
      () => change(a, what, reason.value.trim() ? { reason: reason.value } : {}),
      field(t("ui.entries.reason"), reason),
    );
  }

  const dayInput = (value, props) => h("input", { type: "date", required: true, min: "2000-01-01", max: "2099-12-31", value, ...props });

  function addDialog() {
    const choices = app.can("decideTeam") ? people.map((a) => [a.user_id, a.name]) : [];
    const who = select(choices, person ?? app.me.id, { onchange: () => update() });
    const kind = select(KINDS.map((k) => [k, t(`ui.absence.kind.${k}`)]), "vacation", { onchange: () => update() });
    const from = dayInput(today(), {
      onchange: () => {
        if (to.value < from.value) to.value = from.value;
        update();
      },
    });
    const to = dayInput(today(), { onchange: () => update() });
    const half = check(t("ui.absence.half"), false);
    const note = h("input", { type: "text", maxlength: "500" });
    const noteField = field(t("ui.absence.note"), note);
    const hint = h("p.hint", {});
    const update = () => {
      const user = choices.length ? who.value : app.me.id;
      const sick = kind.value === "sick";
      half.el.hidden = !settings.absence_half_days || from.value !== to.value;
      noteField.hidden = sick; // no place for a diagnosis
      hint.textContent = [
        sick && !needsApproval("sick") && t("ui.absence.sick_hint"),
        kind.value === "time_in_lieu" && t("ui.absence.lieu_hint"),
        needsApproval(kind.value) && !decides(user) && t("ui.absence.request_hint"),
      ]
        .filter(Boolean)
        .join(" ");
      hint.hidden = !hint.textContent;
    };
    update();
    formDialog(
      t,
      { title: t("ui.absence.add") },
      async () => {
        const user = choices.length ? who.value : app.me.id;
        await api.post(app.path("/absences"), {
          kind: kind.value,
          from: from.value,
          to: to.value,
          half_day: !half.el.hidden && half.input.checked,
          ...(kind.value !== "sick" && note.value.trim() && { note: note.value }),
          ...(user !== app.me.id && { user_id: user }),
        });
        year = Number(from.value.slice(0, 4));
        await load();
        toast(t("ui.common.saved"));
      },
      choices.length > 0 && field(t("ui.entries.person"), who),
      field(t("ui.absence.kind"), kind),
      h("div.pair", {}, field(t("ui.reports.from"), from), field(t("ui.reports.to"), to)),
      half.el,
      noteField,
      hint,
    );
  }

  // ---------------------------------------------------------------- Leave

  function balances(accounts) {
    const columns = ["taken", "planned", "left"];
    return h(
      "section.card.report",
      { "aria-label": t("ui.leave.left") },
      h(
        "table",
        {},
        h(
          "thead",
          {},
          h("tr", {}, h("th", { scope: "col" }, t("ui.entries.person")), columns.map((c) => h("th", { scope: "col" }, t(`ui.leave.${c}`)))),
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
              columns.map((c) => {
                const value = a.year ? number(a.year[`${c}_days`]) : "–";
                return h("td", {}, c === "left" ? h("strong", {}, value) : value);
              }),
            ),
          ),
        ),
      ),
    );
  }

  /** How the days left of the current leave year come about. */
  function leave(account) {
    const y = account.year;
    if (!y) return h("p.empty.card", {}, t("ui.leave.none"));
    const medium = (d) => app.day(d, { dateStyle: "medium" });
    const line = (key, value, always) =>
      (always || value !== 0) && h("tr", {}, h("th", { scope: "row" }, t(key)), h("td", {}, number(value)));
    const bookings = account.bookings.filter((b) => b.day >= y.from && b.day <= y.to);
    return h(
      "section.card.report",
      { "aria-label": t("ui.leave.left") },
      h(
        "p.report-total",
        {},
        h("strong", {}, number(y.left_days)),
        h("span", {}, t("ui.leave.left")),
        h("span", {}, `${t("ui.leave.year")}: ${medium(y.from)} – ${medium(y.to)}`),
      ),
      h(
        "table",
        {},
        h(
          "tbody",
          {},
          line("ui.account.opening", y.carried_days),
          line("ui.leave.entitlement", y.granted_days, true),
          bookings.map((b) =>
            h(
              "tr",
              {},
              h("th", { scope: "row" }, b.reason, h("span.hint", {}, ` ${app.day(b.day, { dateStyle: "short" })}, ${b.created_by}`)),
              h("td", {}, number(b.days)),
            ),
          ),
          line("ui.leave.taken", -y.taken_days, true),
          line("ui.leave.lapsed", -y.lapsed_days),
          line("ui.leave.planned", -y.planned_days, true),
          h("tr.group", {}, h("th", { scope: "row" }, t("ui.leave.left")), h("td", {}, number(y.left_days))),
        ),
      ),
      y.requested_days > 0 && h("p.hint", {}, `${t("ui.absence.open")}: ${number(y.requested_days)}`),
    );
  }

  const daysInput = (value, props) => h("input", { type: "number", required: true, step: "0.5", value, ...props });

  async function entitlementDialog(account) {
    // Suggestion: five weeks, counted in the working days of this person.
    let workdays = settings.work_week.filter(Boolean).length;
    try {
      const day = account.today;
      const { schedules } = await api.get(app.path(`/time-accounts/${account.user_id}`), { from: day, to: day });
      workdays = schedules.find((s) => s.valid_from <= day)?.minutes.filter(Boolean).length || workdays;
    } catch (e) {
      fail(e);
      return;
    }
    const from = dayInput(period("year", account.today)[0]);
    const amount = daysInput(String(account.entitlements[0]?.days ?? WEEKS_OF_LEAVE * workdays), { min: "0", max: "100" });
    const existing = account.entitlements.map((x) =>
      h(
        "li.row",
        {},
        h(
          "div.row-main",
          {},
          h("span.row-title", {}, `${t("ui.leave.per_year")}: ${number(x.days)}`),
          h("span.row-meta", {}, `${t("ui.account.valid_from")} ${app.day(x.valid_from, { dateStyle: "medium" })}`),
        ),
        h(
          "button.quiet",
          {
            type: "button",
            onclick: (e) =>
              busy(e.currentTarget, async () => {
                await api.post(app.path(`/leave-accounts/${account.user_id}/entitlements/${x.id}/remove`));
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
      { title: `${t("ui.leave.entitlement")}: ${account.name}` },
      async () => {
        await api.post(app.path(`/leave-accounts/${account.user_id}/entitlements`), {
          valid_from: from.value,
          days: Number(amount.value),
        });
        await load();
        toast(t("ui.common.saved"));
      },
      settings.leave_carry_years === null && h("p.hint", {}, t("ui.leave.entitlement_hint")),
      existing.length > 0 && h("ul.rows", {}, existing),
      h("div.pair", {}, field(t("ui.leave.start"), from), field(t("ui.leave.per_year"), amount)),
    );
  }

  function bookDialog(account) {
    const day = dayInput(account.today, { max: account.today });
    const amount = daysInput("", { min: "-500", max: "500" });
    const reason = h("input", { type: "text", required: true, minlength: "3", maxlength: "500" });
    formDialog(
      t,
      { title: `${t("ui.leave.book")}: ${account.name}`, label: t("ui.leave.book") },
      async () => {
        await api.post(app.path(`/leave-accounts/${account.user_id}/bookings`), {
          day: day.value,
          days: Number(amount.value),
          reason: reason.value,
        });
        await load();
        toast(t("ui.common.saved"));
      },
      h("p.hint", {}, t("ui.leave.book_hint")),
      h("div.pair", {}, field(t("ui.reports.day"), day), field(t("ui.leave.days"), amount)),
      field(t("ui.entries.reason"), reason),
    );
  }

  // ---------------------------------------------------------------- Public holidays

  function publicHolidays(holidays) {
    return h(
      "section.card",
      { "aria-label": t("ui.holiday.title") },
      h("h2", {}, `${t("ui.holiday.title")} ${year}`),
      holidays.length ? h("ul.rows", {}, holidays.map((x) => holidayRow(app, x))) : h("p.empty", {}, t("ui.common.empty")),
    );
  }

  await load();
  return h("div.stack", {}, head, box);
}
