// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Months to submit and approve, of one person or of everyone, and the lock that other pages show. */

import { addDays, dayKey, duration, period } from "../time.js";
import { busy, field, formDialog, h, iconButton, select, toast } from "../ui.js";

/** Nothing to submit any more. */
const HANDED_IN = ["submitted", "approved"];
export const monthName = (app, month) => app.day(`${month}-01`, { month: "long", year: "numeric" });

/** The months (`YYYY-MM`) between two days in which nothing of this person can be changed any more. */
export async function lockedMonths(app, from, to, user) {
  const query = { from: from.slice(0, 7), to: to.slice(0, 7), user_id: user };
  const { timesheets } = await app.api.get(app.path("/timesheets"), query);
  return new Set(timesheets.filter((s) => s.locked).map((s) => s.month));
}

/** Says that months are locked, with a link to the page. */
export function lockNote(app, months) {
  const names = [...months].map((m) => monthName(app, m)).join(", ");
  return h("p.note", {}, app.t("ui.approval.locked", { month: names }), " · ", h("a", { href: "#/approval" }, app.t("ui.approval.title")));
}

export async function approvalView(app, signal) {
  const { t, api } = app;
  const team = app.can("viewTeam");
  const fail = (e) => signal.aborted || toast(e.message, { error: true });
  const decides = (id) => app.can(id === app.me.id ? "decideOwn" : "decideTeam");
  const today = dayKey(api.now(), app.zone);
  const { lock_on_submit } = await api.get(app.path("/settings"));
  const members = team ? (await api.get(app.path("/members"))).members.filter((m) => m.role !== "kiosk") : [];

  let person = team ? null : app.me.id; // null: everyone
  let month = period("last_month", today)[0]; // for everyone: usually the one to approve
  let year = Number(today.slice(0, 4));
  const box = h("div.stack", { "aria-live": "polite" });
  let latest = 0; // only the last request is drawn

  async function load() {
    const request = ++latest;
    const get = async (query) => (await api.get(app.path("/timesheets"), query)).timesheets;
    let content;
    if (person === null) {
      const key = month.slice(0, 7);
      const [waiting, list] = await Promise.all([get({ status: "submitted" }), get({ from: key, to: key })]);
      content = [
        section(t("ui.approval.waiting"), waiting, t("ui.approval.none"), (s) => `${s.name}, ${monthName(app, s.month)}`),
        section(monthName(app, key), list, t("ui.entries.empty"), (s) => s.name, months()),
      ];
    } else {
      const list = await get({ from: `${year}-01`, to: `${year}-12`, user_id: person });
      const shown = list.filter((s) => !s.empty || s.status !== "open").reverse();
      content = [section(String(year), shown, t("ui.entries.empty"), (s) => monthName(app, s.month), years())];
    }
    if (signal.aborted || request !== latest) return;
    box.replaceChildren(...content, lock_on_submit ? h("p.hint", {}, t("ui.approval.hint")) : "");
  }

  function steps(previous, following, move, more) {
    const step = (icon, label, by) =>
      iconButton(icon, label, () => {
        move(by);
        load().catch(fail);
      });
    return h("div.week.week-total", {}, step("left", previous, -1), more && step("right", following, 1));
  }
  const months = () => {
    const [first, last] = period("month", month);
    return steps(t("ui.reports.last_month"), t("ui.account.next_month"), (by) => (month = by < 0 ? addDays(first, -1) : addDays(last, 1)), last < today);
  };
  const years = () => steps(t("ui.holiday.previous_year"), t("ui.holiday.next_year"), (by) => (year += by), year < Number(today.slice(0, 4)));

  function section(title, list, none, name, navigation) {
    return h(
      "section.card",
      { "aria-label": title },
      h("div.week", {}, h("h2", {}, title), navigation),
      list.length ? h("ul.rows", {}, list.map((s) => row(s, name(s)))) : h("p.empty", {}, none),
    );
  }

  function row(s, title) {
    const own = s.user_id === app.me.id;
    const open = !HANDED_IN.includes(s.status);
    const action = (label, run, selector = "button") =>
      h(
        selector,
        { type: "button", "aria-label": `${label}: ${s.name}, ${monthName(app, s.month)}`, onclick: (e) => busy(e.currentTarget, () => run(s)).catch(fail) },
        label,
      );
    const by = s.status === "submitted" ? [s.submitted_by, s.submitted_at] : [s.decided_by, s.decided_at];
    return h(
      s.empty && open ? "li.row.muted" : "li.row",
      {},
      h(
        "div.row-main",
        {},
        h("span.row-title", {}, title),
        h(
          "span.row-meta",
          {},
          h(`span.tag.status-${s.status}`, {}, t(`ui.approval.status.${s.status}`)),
          s.status !== "open" && h("span", {}, `${by[0]}, ${app.date(by[1])}`),
          action(t("ui.record.title"), showRecord, "button.link"),
        ),
        s.reason && h("span.hint", {}, s.reason),
      ),
      h("span.row-duration", {}, duration(s.seconds * 1000)),
      h(
        "div.row-actions",
        {},
        open && s.over && !s.empty && decides(s.user_id) && action(t("ui.approval.approve"), submit),
        open && s.over && !s.empty && own && !decides(s.user_id) && action(t("ui.approval.submit"), submit, "button.primary"),
        s.status === "submitted" && own && !decides(s.user_id) && action(t("ui.absence.withdraw"), (x) => decide(x, "withdraw")),
        s.status === "submitted" &&
          decides(s.user_id) && [action(t("ui.approval.approve"), (x) => decide(x, "approve")), action(t("ui.absence.reject"), (x) => ask(x, "reject"))],
        s.status === "approved" && decides(s.user_id) && action(t("ui.approval.reopen"), (x) => ask(x, "reopen")),
      ),
    );
  }

  /** What is to be approved, day by day. */
  async function showRecord(s) {
    app.recordOf = { person: s.user_id, month: `${s.month}-01` };
    location.hash = "#/record";
  }

  async function change(path, body) {
    try {
      await api.post(app.path(path), body);
      toast(t("ui.common.saved"));
    } catch (e) {
      // Somebody else was faster: show the real state.
      if (e.code === "timesheet_state") await load().catch(fail);
      throw e;
    }
    await load();
  }
  const submit = (s) => change("/timesheets", { month: s.month, ...(s.user_id !== app.me.id && { user_id: s.user_id }) });
  const decide = (s, what, body) => change(`/timesheets/${s.id}/${what}`, body);

  /** Rejects or reopens after asking for the reason. */
  async function ask(s, what) {
    const label = t(what === "reject" ? "ui.absence.reject" : "ui.approval.reopen");
    const reason = h("input", { type: "text", required: true, minlength: "3", maxlength: "500" });
    formDialog(
      t,
      { title: `${label}: ${s.name}, ${monthName(app, s.month)}`, label, danger: true },
      () => decide(s, what, { reason: reason.value }),
      h("p", {}, t("ui.approval.reopen_hint")),
      field(t("ui.entries.reason"), reason),
    );
  }

  await load();
  return h(
    "div.stack",
    {},
    h(
      "div.head",
      {},
      h("h1", {}, t("ui.approval.title")),
      team &&
        select([[null, t("ui.reports.all")], ...members.map((m) => [m.user_id, m.name])], person, {
          "aria-label": t("ui.entries.person"),
          onchange: (e) => {
            person = e.target.value || null;
            load().catch(fail);
          },
        }),
    ),
    box,
  );
}
