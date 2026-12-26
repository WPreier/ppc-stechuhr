// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Entry point of the web interface: sign-in, navigation and shared state. */

import { Api } from "./api.js";
import { I18n, negotiate } from "./i18n.js";
import { h, icon, select, toast } from "./ui.js";
import { absencesView } from "./views/absences.js";
import { accountsView } from "./views/accounts.js";
import { approvalView } from "./views/approval.js";
import { budgetsView } from "./views/budgets.js";
import { calendarView } from "./views/calendar.js";
import { catalogView } from "./views/catalog.js";
import { inviteView } from "./views/invite.js";
import { loginView } from "./views/login.js";
import { membersView } from "./views/members.js";
import { organizationView } from "./views/organization.js";
import { overviewView } from "./views/overview.js";
import { ratesView } from "./views/rates.js";
import { recordView } from "./views/record.js";
import { reportsView } from "./views/reports.js";
import { resetView } from "./views/reset.js";
import { rulesView } from "./views/rules.js";
import { settingsView } from "./views/settings.js";
import { timeView } from "./views/time.js";
import { timesheetView } from "./views/timesheet.js";
import { warningsView } from "./views/warnings.js";

const ORG_KEY = "ppc-time.org";

/** Rights of the own membership as the server names them in /me; they only hide things, the server does the checking. */
const CAN = {
  track: "track_own",
  viewTeam: "view_team",
  correctTeam: "correct_team",
  decideTeam: "decide_team",
  decideOwn: "decide_own",
  manageProjects: "manage_projects",
  manageHours: "manage_hours",
  manageMembers: "manage_members",
  manageOrg: "manage_org",
  viewBudgets: "view_budgets",
  viewPresence: "view_presence",
  viewAmounts: "view_amounts",
  manageRates: "manage_rates",
};

const ROUTES = [
  { hash: "#/", icon: "clock", label: "ui.nav.time", view: timeView, can: "track" },
  { hash: "#/timesheet", parent: "#/", label: "ui.timesheet.title", view: timesheetView, can: "track" },
  { hash: "#/calendar", parent: "#/", label: "ui.calendar.title", view: calendarView, can: "track" },
  { hash: "#/account", parent: "#/", label: "ui.account.title", view: accountsView, can: "track" },
  { hash: "#/absences", parent: "#/", label: "ui.absence.title", view: absencesView, can: "track" },
  { hash: "#/warnings", parent: "#/", label: "ui.warnings.title", view: warningsView, can: "track" },
  { hash: "#/approval", parent: "#/", label: "ui.approval.title", view: approvalView, can: "track" },
  { hash: "#/overview", icon: "board", label: "ui.overview.title", view: overviewView, can: "viewPresence" },
  { hash: "#/reports", icon: "chart", label: "ui.reports.title", view: reportsView, can: "track" },
  { hash: "#/record", parent: "#/reports", label: "ui.record.title", view: recordView, can: "track" },
  { hash: "#/budgets", parent: "#/reports", label: "ui.budget.title", view: budgetsView, can: "viewBudgets" },
  { hash: "#/rates", parent: "#/reports", label: "ui.rates.title", view: ratesView, can: "viewAmounts" },
  { hash: "#/projects", icon: "folder", label: "ui.projects.title", view: catalogView("projects"), can: "manageProjects" },
  { hash: "#/clients", parent: "#/projects", label: "ui.clients.title", view: catalogView("clients"), can: "manageProjects" },
  { hash: "#/tags", parent: "#/projects", label: "ui.tags.title", view: catalogView("tags"), can: "manageProjects" },
  { hash: "#/members", icon: "people", label: "ui.members.title", view: membersView, can: "viewTeam" },
  { hash: "#/settings", icon: "gear", label: "ui.nav.settings", view: settingsView },
  { hash: "#/organization", parent: "#/settings", label: "ui.org.title", view: organizationView, can: "manageOrg" },
  { hash: "#/rules", parent: "#/settings", label: "ui.rules.title", view: rulesView, can: "manageOrg" },
];

class App {
  me = null;
  org = null;
  /** `{person, month}` for the working-time record when another page leads there. */
  recordOf = null;
  /** Notice for the sign-in page, e.g. "Session expired". */
  notice = "";
  #root = document.getElementById("app");
  #leave = new AbortController();
  #languageChosen = false;

  constructor(i18n) {
    this.i18n = i18n;
    this.t = i18n.t.bind(i18n);
    this.api = new Api(() => this.t("ui.common.offline"));
    this.api.language = i18n.locale;
    this.api.addEventListener("signed-out", ({ detail }) => {
      this.me = null;
      this.notice = detail.message;
      this.render();
    });
    i18n.addEventListener("change", () => {
      this.api.language = i18n.locale;
      this.render();
    });
    addEventListener("hashchange", () => this.render());
  }

  get zone() {
    return this.me.time_zone;
  }

  can(what) {
    return Boolean(this.org) && this.org.rights.includes(CAN[what]);
  }

  /** Path within the chosen organisation. */
  path(rest) {
    return `/orgs/${this.org.id}${rest}`;
  }

  time(value) {
    return this.i18n.time(new Date(value), { timeStyle: "short", timeZone: this.zone });
  }

  date(value, options = { dateStyle: "medium" }) {
    return this.i18n.date(new Date(value), { ...options, timeZone: this.zone });
  }

  /** Day `YYYY-MM-DD` without conversion to a time zone. */
  day(key, options) {
    return this.i18n.date(new Date(`${key}T00:00:00Z`), { ...options, timeZone: "UTC" });
  }

  async start() {
    if (this.api.csrf) {
      try {
        await this.enter();
        return;
      } catch (e) {
        if (e.status !== 401) {
          this.#fail(e, () => this.start());
          return;
        }
      }
    }
    this.render();
  }

  /** Loads the profile after sign-in and shows the interface. */
  async enter() {
    let me = await this.api.get("/me");
    if (this.#languageChosen) {
      // Deliberately chosen before sign-in: from now on it applies to the account too.
      me = await this.api.patch("/me", { locale: this.#locale() });
      this.#languageChosen = false;
    }
    this.notice = "";
    this.#setMe(me);
    const wanted = [me.locale, ...navigator.languages];
    await this.i18n.use(negotiate(this.i18n.registry, wanted), wanted); // draws through "change"
  }

  async reloadMe() {
    this.#setMe(await this.api.get("/me"));
  }

  #setMe(me) {
    this.me = me;
    let stored = null;
    try {
      stored = localStorage.getItem(ORG_KEY);
    } catch {
      // without storage the first organisation applies
    }
    this.org = me.organizations.find((o) => o.id === (this.org?.id ?? stored)) ?? me.organizations[0] ?? null;
  }

  selectOrg(id) {
    this.org = this.me.organizations.find((o) => o.id === id) ?? this.org;
    try {
      localStorage.setItem(ORG_KEY, this.org.id);
    } catch {
      // only valid until the page is reloaded
    }
    this.render();
  }

  async signOut() {
    try {
      await this.api.post("/auth/logout");
    } catch (e) {
      if (e.status !== 401) {
        toast(e.message, { error: true });
        return;
      }
    }
    this.api.csrf = null;
    this.me = null;
    this.org = null;
    this.notice = "";
    location.hash = "#/";
    this.render();
  }

  #locale() {
    return /^[a-z]{2}(-[A-Z]{2})?$/.test(this.i18n.locale) ? this.i18n.locale : this.i18n.language;
  }

  /** Takes the language of this page over into a newly created account. */
  keepLanguage() {
    this.#languageChosen = true;
  }

  /** Language selection list; when signed in, the choice is stored in the account. */
  languageSelect({ compact = false } = {}) {
    const el = h("ppc-time-language", { compact });
    el.i18n = this.i18n;
    el.addEventListener("chosen", async () => {
      // The page was drawn again: keyboard users continue at the same place.
      if (compact) document.querySelector("ppc-time-language[compact] select")?.focus();
      if (!this.me) {
        this.#languageChosen = true;
        return;
      }
      try {
        this.me = await this.api.patch("/me", { locale: this.#locale() });
        toast(this.t("ui.common.saved"));
      } catch (e) {
        toast(e.message, { error: true });
      }
    });
    if (compact) el.prepend(icon("globe"));
    return el;
  }

  #fail(error, retry) {
    this.#root.replaceChildren(
      h(
        "main.center",
        {},
        h("p", { role: "alert" }, error.message),
        h("button.primary", { type: "button", onclick: retry }, this.t("ui.common.reload")),
      ),
    );
  }

  /**
   * Draws the view for the address. Views are `async (app, signal) => Element`;
   * `signal` ends as soon as the view is left.
   */
  async render() {
    this.#leave.abort();
    this.#leave = new AbortController();
    const { signal } = this.#leave;
    for (const d of document.querySelectorAll("dialog")) d.close();
    document.documentElement.lang = this.i18n.language;

    const invite = location.hash.match(/^#\/invite\/([0-9a-f]{64})$/);
    if (invite) {
      this.#root.replaceChildren(inviteView(this, invite[1]));
      return;
    }
    // As with the invitation, the token in the fragment reaches neither server logs nor referrers.
    const reset = location.hash.match(/^#\/reset(?:\/([0-9a-f]{64}))?$/);
    if (reset) {
      this.#root.replaceChildren(resetView(this, reset[1]));
      return;
    }
    if (!this.me) {
      this.#root.replaceChildren(loginView(this));
      return;
    }
    const allowed = ROUTES.filter((r) => !r.can || this.can(r.can));
    const route = allowed.find((r) => r.hash === location.hash) ?? allowed[0];
    const main = h("main", { id: "main", tabindex: "-1" }, h("p.loading", {}, this.t("ui.common.loading")));
    this.#root.replaceChildren(this.#shell(allowed, route, main));
    document.title = `${this.t(route.label)} · PPC-Time`;
    try {
      const content = await route.view(this, signal);
      if (signal.aborted) return;
      const family = allowed.filter((r) => (r.parent ?? r.hash) === (route.parent ?? route.hash));
      main.replaceChildren(
        ...(this.org ? [] : [h("p.note", {}, this.t("ui.org.none"))]),
        ...(family.length > 1 ? [this.#links(family, route, "tabs", this.t(family[0].label))] : []),
        content,
      );
    } catch (e) {
      if (signal.aborted) return;
      main.replaceChildren(
        h("p", { role: "alert" }, e.message),
        h("button", { type: "button", onclick: () => this.render() }, this.t("ui.common.reload")),
      );
    }
  }

  #links(routes, current, className, label) {
    const active = (r) => r === current || (className === "nav" && r.hash === current.parent);
    return h(
      `nav.${className}`,
      { "aria-label": label },
      routes.map((r) =>
        h("a", { href: r.hash, "aria-current": active(r) ? "page" : null }, className === "nav" && icon(r.icon), h("span", {}, this.t(r.label))),
      ),
    );
  }

  #shell(allowed, route, main) {
    const orgs = this.me.organizations;
    return h(
      "div.shell",
      {},
      h("a.skip", { href: "#main", onclick: (e) => (e.preventDefault(), main.focus()) }, this.t("ui.nav.skip")),
      h(
        "header.bar",
        {},
        h("span.brand", {}, "PPC-Time"),
        orgs.length > 1
          ? select(orgs.map((o) => [o.id, o.name]), this.org.id, {
              "aria-label": this.t("ui.org.title"),
              onchange: (e) => this.selectOrg(e.target.value),
            })
          : h("span.org", {}, this.org?.name ?? ""),
        h("span.who", {}, this.me.name),
        this.languageSelect({ compact: true }),
        h("button.quiet", { type: "button", onclick: () => this.signOut() }, this.t("ui.logout")),
      ),
      this.#links(allowed.filter((r) => !r.parent), route, "nav", this.t("ui.nav.main")),
      main,
    );
  }
}

/** Activate a new version only on request, so that nobody gets a reload in the middle of typing. */
async function registerWorker(app) {
  if (!navigator.serviceWorker) return;
  let reloading = false;
  const hadWorker = Boolean(navigator.serviceWorker.controller);
  navigator.serviceWorker.addEventListener("controllerchange", () => {
    if (hadWorker && !reloading) {
      reloading = true;
      location.reload();
    }
  });
  const offer = (worker) =>
    toast(app.t("ui.common.update"), {
      action: { label: app.t("ui.common.reload"), run: () => worker.postMessage("activate") },
    });
  try {
    const registration = await navigator.serviceWorker.register("/sw.js");
    if (registration.waiting && hadWorker) offer(registration.waiting);
    registration.addEventListener("updatefound", () => {
      const worker = registration.installing;
      worker.addEventListener("statechange", () => {
        if (worker.state === "installed" && navigator.serviceWorker.controller) offer(worker);
      });
    });
  } catch {
    // without a service worker only the start without a network is missing
  }
}

try {
  const app = new App(await I18n.load());
  await app.start();
  registerWorker(app);
} catch (e) {
  console.error(e);
  document.getElementById("boot-error").hidden = false;
}
