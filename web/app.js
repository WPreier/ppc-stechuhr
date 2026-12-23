// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

/** Einstieg der Web-Oberfläche: Anmeldung, Navigation und gemeinsamer Zustand. */

import { Api } from "./api.js";
import { I18n, negotiate } from "./i18n.js";
import { h, icon, select, toast } from "./ui.js";
import { catalogView } from "./views/catalog.js";
import { inviteView } from "./views/invite.js";
import { loginView } from "./views/login.js";
import { membersView } from "./views/members.js";
import { settingsView } from "./views/settings.js";
import { timeView } from "./views/time.js";

const ORG_KEY = "stechuhr.org";

/** Rechte je Rolle wie in crates/server/src/rbac.rs; sie blenden nur aus, prüfen tut der Server. */
const CAN = {
  track: ["owner", "admin", "manager", "member", "accountant"],
  viewTeam: ["owner", "admin", "manager", "accountant"],
  correctTeam: ["owner", "admin", "manager"],
  manageProjects: ["owner", "admin", "manager"],
  manageMembers: ["owner", "admin"],
};

const ROUTES = [
  { hash: "#/", icon: "clock", label: "ui.nav.time", view: timeView, can: "track" },
  { hash: "#/projects", icon: "folder", label: "ui.projects.title", view: catalogView("projects"), can: "manageProjects" },
  { hash: "#/clients", parent: "#/projects", label: "ui.clients.title", view: catalogView("clients"), can: "manageProjects" },
  { hash: "#/tags", parent: "#/projects", label: "ui.tags.title", view: catalogView("tags"), can: "manageProjects" },
  { hash: "#/members", icon: "people", label: "ui.members.title", view: membersView, can: "viewTeam" },
  { hash: "#/settings", icon: "gear", label: "ui.nav.settings", view: settingsView },
];

class App {
  me = null;
  org = null;
  /** Hinweis für die Anmeldeseite, z. B. "Sitzung abgelaufen". */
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
    return Boolean(this.org) && CAN[what].includes(this.org.role);
  }

  /** Pfad innerhalb der gewählten Organisation. */
  path(rest) {
    return `/orgs/${this.org.id}${rest}`;
  }

  time(value) {
    return this.i18n.time(new Date(value), { timeStyle: "short", timeZone: this.zone });
  }

  date(value, options = { dateStyle: "medium" }) {
    return this.i18n.date(new Date(value), { ...options, timeZone: this.zone });
  }

  /** Tag `JJJJ-MM-TT` ohne Umrechnung in eine Zeitzone. */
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

  /** Lädt das Profil nach der Anmeldung und zeigt die Oberfläche. */
  async enter() {
    let me = await this.api.get("/me");
    if (this.#languageChosen) {
      // Vor der Anmeldung bewusst gewählt: gilt ab jetzt auch für das Konto.
      me = await this.api.patch("/me", { locale: this.#locale() });
      this.#languageChosen = false;
    }
    this.notice = "";
    this.#setMe(me);
    const wanted = [me.locale, ...navigator.languages];
    await this.i18n.use(negotiate(this.i18n.registry, wanted), wanted); // zeichnet über "change"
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
      // ohne Speicher gilt die erste Organisation
    }
    this.org = me.organizations.find((o) => o.id === (this.org?.id ?? stored)) ?? me.organizations[0] ?? null;
  }

  selectOrg(id) {
    this.org = this.me.organizations.find((o) => o.id === id) ?? this.org;
    try {
      localStorage.setItem(ORG_KEY, this.org.id);
    } catch {
      // gilt nur bis zum Neuladen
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

  /** Übernimmt die Sprache dieser Seite in ein neu angelegtes Konto. */
  keepLanguage() {
    this.#languageChosen = true;
  }

  /** Auswahlliste der Sprachen; angemeldet wird die Wahl im Konto gespeichert. */
  languageSelect() {
    const el = document.createElement("stechuhr-language");
    el.i18n = this.i18n;
    el.addEventListener("change", () => {
      const saved = async () => {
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
      };
      this.i18n.addEventListener("change", saved, { once: true });
    });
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
   * Zeichnet die Ansicht zur Adresse. Ansichten sind `async (app, signal) => Element`;
   * `signal` endet, sobald die Ansicht verlassen wird.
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
    if (!this.me) {
      this.#root.replaceChildren(loginView(this));
      return;
    }
    const allowed = ROUTES.filter((r) => !r.can || this.can(r.can));
    const route = allowed.find((r) => r.hash === location.hash) ?? allowed[0];
    const main = h("main", { id: "main", tabindex: "-1" }, h("p.loading", {}, this.t("ui.common.loading")));
    this.#root.replaceChildren(this.#shell(allowed, route, main));
    document.title = `${this.t(route.label)} · PPC-Stechuhr`;
    try {
      const content = await route.view(this, signal);
      if (signal.aborted) return;
      const family = allowed.filter((r) => (r.parent ?? r.hash) === (route.parent ?? route.hash));
      main.replaceChildren(
        ...(this.org ? [] : [h("p.note", {}, this.t("ui.org.none"))]),
        ...(family.length > 1 ? [this.#links(family, route, "tabs", this.t("ui.projects.title"))] : []),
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
        h("span.brand", {}, "PPC-Stechuhr"),
        orgs.length > 1
          ? select(orgs.map((o) => [o.id, o.name]), this.org.id, {
              "aria-label": this.t("ui.org.title"),
              onchange: (e) => this.selectOrg(e.target.value),
            })
          : h("span.org", {}, this.org?.name ?? ""),
        h("span.who", {}, this.me.name),
        h("button.quiet", { type: "button", onclick: () => this.signOut() }, this.t("ui.logout")),
      ),
      this.#links(allowed.filter((r) => !r.parent), route, "nav", this.t("ui.nav.main")),
      main,
    );
  }
}

/** Neue Fassung erst auf Wunsch aktivieren, damit niemand mitten in einer Eingabe neu lädt. */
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
    // ohne Service Worker fehlt nur der Start ohne Netz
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
